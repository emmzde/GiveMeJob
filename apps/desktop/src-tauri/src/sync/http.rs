//! A polite HTTP client for public job APIs: identifies itself, paces requests per
//! host, honours `Retry-After`, retries transient failures and caps response size.

use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::Mutex,
    time::{Duration, Instant, SystemTime},
};

use reqwest::{header, StatusCode};
use serde_json::Value;

const MAX_RESPONSE_BYTES: usize = 40 * 1024 * 1024;
const PUBLIC_FEED_LIMIT: usize = 32 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_ATTEMPTS: u32 = 3;
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FetchError {
    Disabled,
    Network,
    NotFound,
    Status(u16),
    RateLimited,
    RetryLater(u16, u64),
    Decode,
    TooLarge,
}

impl FetchError {
    pub(crate) fn code(&self) -> String {
        match self {
            Self::Disabled => "source_disabled".to_owned(),
            Self::Network => "network".to_owned(),
            Self::NotFound => "not_found".to_owned(),
            Self::Status(status) => format!("http_{status}"),
            Self::RateLimited => "rate_limited".to_owned(),
            Self::RetryLater(429, _) => "rate_limited".to_owned(),
            Self::RetryLater(status, _) => format!("http_{status}"),
            Self::Decode => "invalid_response".to_owned(),
            Self::TooLarge => "too_large".to_owned(),
        }
    }
}

pub(crate) type FetchFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Value, FetchError>> + Send + 'a>>;

pub(crate) trait Fetcher: Send + Sync {
    fn get_json<'a>(&'a self, url: &'a str) -> FetchFuture<'a>;
}

fn retry_after_delay(raw: &str, now: SystemTime) -> Option<Duration> {
    let raw = raw.trim();
    if let Ok(seconds) = raw.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    let deadline = httpdate::parse_http_date(raw).ok()?;
    let delay = deadline.duration_since(now).unwrap_or_default();
    // Store whole seconds and never round a server deadline down.
    Some(Duration::from_secs(
        delay
            .as_secs()
            .saturating_add(u64::from(delay.subsec_nanos() != 0)),
    ))
}

fn response_error(status: StatusCode, delay: Option<Duration>) -> FetchError {
    if let Some(wait) =
        delay.filter(|d| status == StatusCode::TOO_MANY_REQUESTS || *d > MAX_RETRY_AFTER)
    {
        FetchError::RetryLater(status.as_u16(), wait.as_secs())
    } else if status == StatusCode::TOO_MANY_REQUESTS {
        FetchError::RateLimited
    } else {
        FetchError::Status(status.as_u16())
    }
}

fn retryable(error: &FetchError) -> bool {
    // A provider throttle always ends this connector's current pass. Even a
    // small Retry-After does not override the longer local cooldown.
    matches!(error, FetchError::Network | FetchError::Status(500..=599))
}

fn retry_wait(
    url: &str,
    error: &FetchError,
    retry_after: Option<Duration>,
    attempt: u32,
) -> Option<Duration> {
    if !retryable(error)
        || attempt + 1 >= MAX_ATTEMPTS
        || url.starts_with("https://remotive.com/")
        || url.starts_with("https://opendata.trudvsem.ru/")
        || url.starts_with("https://remoteok.com/")
        || retry_after.is_some_and(|delay| delay > MAX_RETRY_AFTER)
    {
        return None;
    }
    Some(retry_after.unwrap_or_else(|| Duration::from_millis(800 * 2_u64.pow(attempt))))
}

pub(crate) struct HttpFetcher {
    client: reqwest::Client,
    last_request: Mutex<HashMap<String, Instant>>,
}

fn pacing_for(host: &str) -> Duration {
    if host == "opendata.trudvsem.ru" {
        Duration::from_secs(2)
    } else if host.ends_with("himalayas.app") {
        Duration::from_millis(1100)
    } else if host.ends_with("greenhouse.io") {
        Duration::from_millis(120)
    } else if host.ends_with("lever.co") || host.ends_with("ashbyhq.com") {
        Duration::from_millis(250)
    } else if host.ends_with("arbeitnow.com") {
        // Arbeitnow allows 50 requests per minute.
        Duration::from_millis(1600)
    } else {
        Duration::from_millis(1000)
    }
}

impl HttpFetcher {
    pub(crate) fn new() -> Result<Self, FetchError> {
        let client = reqwest::Client::builder()
            .user_agent(concat!(
                "GiveMeJob/",
                env!("CARGO_PKG_VERSION"),
                " (desktop job search; +https://github.com/emmzde/GiveMeJob)"
            ))
            .timeout(REQUEST_TIMEOUT)
            .connect_timeout(Duration::from_secs(15))
            .https_only(true)
            // A selected connector may only read its documented endpoint.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| FetchError::Network)?;
        Ok(Self {
            client,
            last_request: Mutex::new(HashMap::new()),
        })
    }

    async fn pace(&self, host: &str) {
        let wait = {
            let mut map = self
                .last_request
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let now = Instant::now();
            let interval = pacing_for(host);
            let next = map
                .get(host)
                .map(|last| *last + interval)
                .filter(|next| *next > now);
            let slot = next.unwrap_or(now);
            map.insert(host.to_owned(), slot);
            slot.saturating_duration_since(now)
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }

    pub(super) async fn attempt(&self, url: &str) -> Result<Value, (FetchError, Option<Duration>)> {
        let (_, body) = self.download(url).await?;
        serde_json::from_slice(&body).map_err(|_| (FetchError::Decode, None))
    }

    pub(super) async fn download(
        &self,
        url: &str,
    ) -> Result<(u16, Vec<u8>), (FetchError, Option<Duration>)> {
        let parsed = reqwest::Url::parse(url).map_err(|_| (FetchError::Network, None))?;
        let host = parsed.host_str().unwrap_or_default().to_owned();
        let cap = match host.as_str() {
            "remoteok.com" | "remotive.com" | "opendata.trudvsem.ru" => PUBLIC_FEED_LIMIT,
            _ => MAX_RESPONSE_BYTES,
        };
        self.pace(&host).await;
        let response = self
            .client
            .get(parsed)
            .header(header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|_| (FetchError::Network, None))?;
        let status = response.status();
        #[cfg(test)]
        if url == "https://jobicy.com/api/jobs?count=10" {
            eprintln!(
                "public Jobicy sample {} HTTP {}",
                crate::timeutil::now_rfc3339(),
                status.as_u16()
            );
        }
        if status == StatusCode::NOT_FOUND || status == StatusCode::GONE {
            return Err((FetchError::NotFound, None));
        }
        if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
            let retry_after = response
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| retry_after_delay(value, SystemTime::now()));
            let error = response_error(status, retry_after);
            return Err((error, retry_after));
        }
        if !status.is_success() {
            return Err((FetchError::Status(status.as_u16()), None));
        }
        if response
            .content_length()
            .is_some_and(|length| length > cap as u64)
        {
            return Err((FetchError::TooLarge, None));
        }
        let mut body = Vec::new();
        let mut response = response;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| (FetchError::Network, None))?
        {
            if body.len() + chunk.len() > cap {
                return Err((FetchError::TooLarge, None));
            }
            body.extend_from_slice(&chunk);
        }
        Ok((status.as_u16(), body))
    }
}

impl Fetcher for HttpFetcher {
    fn get_json<'a>(&'a self, url: &'a str) -> FetchFuture<'a> {
        Box::pin(async move {
            let mut last_error = FetchError::Network;
            for attempt in 0..MAX_ATTEMPTS {
                match self.attempt(url).await {
                    Ok(value) => return Ok(value),
                    Err((error, retry_after)) => {
                        last_error = error;
                        let Some(backoff) = retry_wait(url, &last_error, retry_after, attempt)
                        else {
                            break;
                        };
                        tokio::time::sleep(backoff).await;
                    }
                }
            }
            Err(last_error)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_failures_back_off_and_stop_before_an_extra_request() {
        let url = crate::sync::sources::JOBICY_API;
        let unavailable = FetchError::Status(503);
        assert_eq!(
            retry_wait(url, &unavailable, None, 0),
            Some(Duration::from_millis(800))
        );
        assert_eq!(
            retry_wait(url, &FetchError::Network, None, 1),
            Some(Duration::from_millis(1600))
        );
        assert_eq!(retry_wait(url, &unavailable, None, 2), None);
        let short = Some(Duration::from_secs(12));
        assert_eq!(retry_wait(url, &unavailable, short, 0), short);
        let long = Some(Duration::from_secs(7200));
        let deferred = response_error(StatusCode::SERVICE_UNAVAILABLE, long);
        assert_eq!(deferred, FetchError::RetryLater(503, 7200));
        assert_eq!(retry_wait(url, &deferred, long, 0), None);
        for feed in [
            crate::sync::sources::REMOTEOK_API,
            crate::sync::sources::REMOTIVE_API,
            "https://opendata.trudvsem.ru/api/v1/vacancies",
        ] {
            assert_eq!(retry_wait(feed, &unavailable, None, 0), None);
            assert_eq!(retry_wait(feed, &FetchError::Network, None, 0), None);
        }
    }

    #[test]
    fn every_429_stops_the_pass_and_preserves_seconds_or_http_date() {
        let start = std::time::UNIX_EPOCH + Duration::from_millis(100);
        let date = httpdate::fmt_http_date(std::time::UNIX_EPOCH + Duration::from_secs(7200));
        for (raw, seconds) in [("2", 2), (" 9000 ", 9000), (date.as_str(), 7200)] {
            let delay = retry_after_delay(raw, start);
            let error = response_error(StatusCode::TOO_MANY_REQUESTS, delay);
            assert_eq!(error, FetchError::RetryLater(429, seconds));
            assert!(!retryable(&error));
        }
        let no_header = response_error(StatusCode::TOO_MANY_REQUESTS, None);
        assert_eq!(no_header, FetchError::RateLimited);
        assert!(!retryable(&no_header));
        assert_eq!(retry_after_delay("not a delay", start), None);
        assert!(!retryable(&FetchError::Decode));
        assert!(retryable(&FetchError::Status(503)));
    }
}

#[cfg(test)]
pub(crate) mod tests_support {
    use std::{collections::HashMap, sync::Mutex};

    use serde_json::Value;

    use super::{FetchError, FetchFuture, Fetcher};

    /// Serves canned JSON by URL prefix and records every request.
    #[derive(Default)]
    pub(crate) struct FakeFetcher {
        pub(crate) routes: HashMap<String, Result<Value, FetchError>>,
        pub(crate) requests: Mutex<Vec<String>>,
    }

    impl FakeFetcher {
        pub(crate) fn route(mut self, url: &str, response: Result<Value, FetchError>) -> Self {
            self.routes.insert(url.to_owned(), response);
            self
        }

        pub(crate) fn requested(&self) -> Vec<String> {
            self.requests.lock().expect("requests").clone()
        }
    }

    impl Fetcher for FakeFetcher {
        fn get_json<'a>(&'a self, url: &'a str) -> FetchFuture<'a> {
            Box::pin(async move {
                self.requests.lock().expect("requests").push(url.to_owned());
                self.routes
                    .get(url)
                    .cloned()
                    .unwrap_or(Err(FetchError::NotFound))
            })
        }
    }
}
