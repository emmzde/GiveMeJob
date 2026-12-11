//! A polite HTTP client for public job APIs: identifies itself, paces requests per
//! host, honours `Retry-After`, retries transient failures and caps response size.

use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::Mutex,
    time::{Duration, Instant},
};

use reqwest::{header, StatusCode};
use serde_json::Value;

const MAX_RESPONSE_BYTES: usize = 40 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_ATTEMPTS: u32 = 3;
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FetchError {
    Network,
    NotFound,
    Status(u16),
    RateLimited,
    Decode,
    TooLarge,
}

impl FetchError {
    pub(crate) fn code(&self) -> String {
        match self {
            Self::Network => "network".to_owned(),
            Self::NotFound => "not_found".to_owned(),
            Self::Status(status) => format!("http_{status}"),
            Self::RateLimited => "rate_limited".to_owned(),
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

pub(crate) struct HttpFetcher {
    client: reqwest::Client,
    last_request: Mutex<HashMap<String, Instant>>,
}

fn pacing_for(host: &str) -> Duration {
    if host.ends_with("himalayas.app") {
        Duration::from_millis(400)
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

    async fn attempt(&self, url: &str) -> Result<Value, (FetchError, Option<Duration>)> {
        let parsed = reqwest::Url::parse(url).map_err(|_| (FetchError::Network, None))?;
        let host = parsed.host_str().unwrap_or_default().to_owned();
        self.pace(&host).await;
        let response = self
            .client
            .get(parsed)
            .header(header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|_| (FetchError::Network, None))?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND || status == StatusCode::GONE {
            return Err((FetchError::NotFound, None));
        }
        if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
            let retry_after = response
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.trim().parse::<u64>().ok())
                .map(Duration::from_secs);
            let error = if status == StatusCode::TOO_MANY_REQUESTS {
                FetchError::RateLimited
            } else {
                FetchError::Status(status.as_u16())
            };
            return Err((error, retry_after));
        }
        if !status.is_success() {
            return Err((FetchError::Status(status.as_u16()), None));
        }
        if response
            .content_length()
            .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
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
            if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
                return Err((FetchError::TooLarge, None));
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body).map_err(|_| (FetchError::Decode, None))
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
                        let retryable = matches!(
                            error,
                            FetchError::Network
                                | FetchError::RateLimited
                                | FetchError::Status(500..=599)
                        );
                        last_error = error;
                        if !retryable || attempt + 1 == MAX_ATTEMPTS {
                            break;
                        }
                        let backoff = retry_after
                            .unwrap_or_else(|| Duration::from_millis(800 * 2_u64.pow(attempt)))
                            .min(MAX_RETRY_AFTER);
                        tokio::time::sleep(backoff).await;
                    }
                }
            }
            Err(last_error)
        })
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
