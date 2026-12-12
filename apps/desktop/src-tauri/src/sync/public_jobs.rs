//! Работа России: a sample of recently modified public vacancies, not a full
//! snapshot. https://trudvsem.ru/opendata/api and /opendata/datasets.
//! The shared scheduler enforces the six-hour cooldown; HttpFetcher paces
//! requests on this host and does not retry them automatically.

use std::{
    collections::HashSet,
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
};

use regex::Regex;
use reqwest::Url;
use serde_json::Value;

use super::{
    http::{FetchError, Fetcher},
    SourceResult, SourceRow,
};
use crate::{
    library::ingest::{infer_seniority, IncomingJob, IncomingSalary},
    search::dto::RemoteMode,
    textutil::{html_to_text, tidy_text},
    timeutil::{normalize_iso, now_unix, parse_iso8601, unix_to_rfc3339, DAY_SECONDS},
};

const API: &str = "https://opendata.trudvsem.ru/api/v1/vacancies";
const PAGE_LIMIT: usize = 100;
const HOUR: i64 = 3600;

fn windows(until: i64, cursor: Option<&str>) -> [(i64, i64); 3] {
    // Newest changes first. Use explicit time windows: the service does
    // not promise a consistent sort across offset pages. Overlap the
    // preceding run by 15 minutes, but never walk back more than 72 hours.
    let oldest = until - 3 * DAY_SECONDS;
    let start = cursor
        .and_then(parse_iso8601)
        .filter(|since| *since < until)
        .map(|since| (since - 900).clamp(oldest, until - 6 * HOUR))
        .unwrap_or(oldest);
    [
        (until - 2 * HOUR, until),
        (until - 4 * HOUR, until - 2 * HOUR),
        (start, until - 4 * HOUR),
    ]
}

fn uint(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

fn rows(page: &Value) -> Result<&[Value], FetchError> {
    let total = uint(&page["meta"]["total"]).ok_or(FetchError::Decode)?;
    // An empty window comes back as `"results":{}` without a vacancies key.
    let items = match page.pointer("/results/vacancies") {
        Some(list) => list.as_array().ok_or(FetchError::Decode)?.as_slice(),
        None if total == 0 && page["results"].is_object() => &[],
        None => return Err(FetchError::Decode),
    };
    if uint(&page["status"]) != Some(200)
        || items.len() > PAGE_LIMIT
        || items.len() as u64 > total
        || (items.is_empty() && total != 0)
    {
        return Err(FetchError::Decode);
    }
    if let Some(limit) = page.pointer("/meta/limit") {
        let limit = uint(limit).ok_or(FetchError::Decode)?;
        if limit > PAGE_LIMIT as u64 || limit < items.len() as u64 {
            return Err(FetchError::Decode);
        }
    }
    Ok(items)
}

pub(super) async fn fetch(
    fetcher: &dyn Fetcher,
    source: &SourceRow,
    cancel: &AtomicBool,
) -> Result<SourceResult, FetchError> {
    let mut result = SourceResult::default();
    let mut seen = HashSet::new();
    let now = now_unix();
    for (from, to) in windows(now, source.cursor.as_deref()) {
        if cancel.load(Ordering::Relaxed) {
            return Ok(result);
        }
        let mut url = Url::parse(API).map_err(|_| FetchError::Decode)?;
        url.query_pairs_mut()
            .append_pair("offset", "0")
            .append_pair("limit", &PAGE_LIMIT.to_string())
            .append_pair("modifiedFrom", &unix_to_rfc3339(from))
            .append_pair("modifiedTo", &unix_to_rfc3339(to));
        let response = fetcher.get_json(url.as_str()).await?;
        let items = rows(&response)?;
        *result.fetched.get_or_insert(0) += items.len();
        let mut valid = false;
        for wrapper in items {
            if let Some(job) = parse(&wrapper["vacancy"]) {
                valid = true;
                if seen.insert(job.source_job_id.clone()) {
                    result.jobs.push(job);
                }
            }
        }
        if !items.is_empty() && !valid {
            return Err(FetchError::Decode);
        }
    }
    // The three windows may be truncated, even when all HTTP calls succeed.
    // Never close a job just because it is absent from this result.
    if !cancel.load(Ordering::Relaxed) {
        result.cursor = Some(Some(unix_to_rfc3339(now)));
    }
    Ok(result)
}

fn public_text(field: &Value) -> Option<String> {
    // Never collect contact_person, contact_list, address, INN or OGRN.
    // Only a public company code is used for deduplication. Also mask common contacts inside free text.
    static CONTACT: OnceLock<Regex> = OnceLock::new();
    let contact = CONTACT.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)(?:https?://|www\.|t\.me/|mailto:|tel:)\S+|[\w.+-]+@[\w.-]+|@[\w-]{3,}",
            r"|(?:\+?\d[ \t().-]*){9,14}\d",
            r"|\b(?:контактное лицо|контакты|телефон|тел|почта|telegram|whatsapp|телеграм)[.:][^\n]*"
        ))
        .expect("contact patterns")
    });
    let body = html_to_text(field.as_str()?);
    let value = tidy_text(&contact.replace_all(&body, ""));
    (!value.is_empty()).then_some(value)
}

fn identifier(field: &Value) -> Option<&str> {
    let id = field.as_str()?.trim();
    (!id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')))
    .then_some(id)
}

fn original_link(field: &Value, id: &str) -> Option<String> {
    let raw = field.as_str()?.trim();
    if raw.len() > 1024
        || raw.contains(['\\', '?', '#', '@', '%'])
        || raw.chars().any(char::is_control)
    {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "https" | "http")
        || url.host_str() != Some("trudvsem.ru")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || !url.path().starts_with("/vacancy/card/")
        || url.path().trim_end_matches('/').rsplit('/').next()? != id
    {
        return None;
    }
    Some(format!("https://trudvsem.ru{}", url.path()))
}

// Missing periods are not annual salaries. Keep the original salary line
// visible in the description but do not let it enter exchange-rate analytics.
fn pay(job: &Value) -> Option<IncomingSalary> {
    let text = job["salary"].as_str()?.to_lowercase();
    let period = if text.contains("в месяц") || text.contains("/мес") {
        "month"
    } else if text.contains("в год") || text.contains("/год") {
        "year"
    } else if text.contains("в час") || text.contains("/час") {
        "hour"
    } else {
        return None;
    };
    let currency = job["currency"].as_str()?.trim().to_ascii_uppercase();
    if currency.len() != 3 || !currency.bytes().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let positive = |n: &Value| n.as_f64().filter(|v| v.is_finite() && *v > 0.0);
    let min = positive(&job["salary_min"]);
    let max = positive(&job["salary_max"]);
    if (min.is_none() && max.is_none()) || min.zip(max).is_some_and(|(lo, hi)| lo > hi) {
        return None;
    }
    Some(IncomingSalary {
        min,
        max,
        currency: Some(if currency == "RUR" {
            "RUB".into()
        } else {
            currency
        }),
        period: Some(period.to_owned()),
    })
}

fn salary_line(job: &Value) -> Option<String> {
    // Keep a range such as “80 000 - 100 000” from being read as one phone number.
    let raw = job["salary"].as_str()?.replace(" - ", " – ");
    public_text(&Value::String(raw))
}

fn parse(job: &Value) -> Option<IncomingJob> {
    let id = identifier(&job["id"])?;
    let company = &job["company"];
    let employer_id = identifier(&company["companycode"])?;
    let source_url = original_link(&job["vac_url"], id)?;
    let title = public_text(&job["job-name"])?;
    let company = public_text(&company["name"])?;
    let region = public_text(&job["region"]["name"]).unwrap_or_default();
    let schedule = public_text(&job["schedule"]);
    let remote_mode = match schedule
        .as_deref()
        .unwrap_or_default()
        .to_lowercase()
        .as_str()
    {
        "удаленная работа" | "удалённая работа" | "дистанционная работа" => {
            Some(RemoteMode::Remote)
        }
        "гибридный формат" => Some(RemoteMode::Hybrid),
        _ => None,
    };
    let description = [
        public_text(&job["duty"]),
        public_text(&job["requirement"]["qualification"]),
        public_text(&job["requirement"]["education"]).map(|s| format!("Образование: {s}")),
        schedule.map(|s| format!("График: {s}")),
        salary_line(job).map(|s| format!("Зарплата: {s}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("\n\n");
    Some(IncomingJob {
        source: "trudvsem",
        source_job_id: format!("{employer_id}:{id}"),
        seniority: infer_seniority(&title),
        title,
        company,
        description,
        location_text: region,
        country: Some("RU".into()),
        city: None,
        remote_mode,
        employment_type: None,
        salary: pay(job),
        // date_modify is *not* when the job was posted.
        posted_at: job["creation-date"].as_str().and_then(normalize_iso),
        expires_at: None,
        apply_url: None,
        source_url,
        attribution: "Работа России".to_owned(),
        tags: public_text(&job["category"]["specialisation"])
            .into_iter()
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use serde_json::json;

    use super::*;
    use crate::sync::{http::FetchFuture, sources::SourceKind};

    fn sample() -> Value {
        json!({
            "id":"abc-123",
            "company":{"companycode":"77", "name":"Пример", "inn":"discarded"},
            "job-name":"Инженер", "region":{"name":"Москва"},
            "creation-date":"2026-02-04", "date_modify":"2026-12-10T15:00:00Z",
            "vac_url":"https://trudvsem.ru/vacancy/card/77/abc-123",
            "duty":"<p>Анализ данных. test@example.test +7 (900) 000-00-00</p>",
            "requirement":{"qualification":"SQL"},
            "schedule":"Полный рабочий день",
            "salary":"80 000 - 100 000 руб.", "salary_min":80000, "salary_max":100000,
            "currency":"RUB", "contact_person":"discarded", "contact_list":["discarded"],
            "addresses":{"address":"discarded"}
        })
    }

    #[test]
    fn source_dates_contacts_and_missing_pay_period_are_not_misrepresented() {
        let mut input = sample();
        let job = parse(&input).unwrap();
        assert_eq!(job.source_job_id, "77:abc-123");
        assert_eq!(job.posted_at.as_deref(), Some("2026-02-04T00:00:00Z"));
        assert_eq!(job.remote_mode, None);
        assert!(job.description.contains("Анализ данных") && job.description.contains("SQL"));
        assert!(job.description.contains("80 000") && job.description.contains("100 000"));
        assert!(job.salary.is_none());
        assert!(job.apply_url.is_none());
        for forbidden in ["discarded", "example.test", "900", "<p>"] {
            assert!(!format!("{job:?}").contains(forbidden));
        }
        input["creation-date"] = Value::Null;
        input["salary"] = json!("от 80 000 до 100 000 рублей в месяц");
        input["schedule"] = Value::Null;
        let other = parse(&input).unwrap();
        assert_eq!(other.posted_at, None);
        assert_eq!(other.salary.unwrap().period.as_deref(), Some("month"));
    }

    #[test]
    fn only_original_public_job_links_are_accepted() {
        for link in [
            "https://not-trudvsem.ru/vacancy/card/77/abc-123",
            "https://trudvsem.ru:8080/vacancy/card/77/abc-123",
            "https://trudvsem.ru/other/abc-123",
            "https://trudvsem.ru/vacancy/card/77/different",
            "https://trudvsem.ru/vacancy/card/77/abc-123?redirect=elsewhere",
        ] {
            assert!(original_link(&json!(link), "abc-123").is_none());
        }
    }

    #[test]
    fn reject_malformed_envelopes_instead_of_reporting_an_empty_source() {
        for bad in [
            json!({"status":"400","meta":{"total":0},"results":{"vacancies":[]}}),
            json!({"status":200,"results":{"vacancies":[]}}),
            json!({"status":"200","meta":{"total":1},"results":{"vacancies":[]}}),
            json!({"status":200,"meta":{"total":0},"results":{"vacancies":[{}]}}),
            json!({"status":200,"meta":{"total":101},"results":{"vacancies":vec![json!({});101]}}),
        ] {
            assert_eq!(rows(&bad), Err(FetchError::Decode));
        }
        assert!(
            rows(&json!({"status":"200","meta":{"total":0},"results":{"vacancies":[]}}))
                .unwrap()
                .is_empty()
        );
        assert!(
            rows(&json!({"status":"200","meta":{"total":0,"limit":100},"results":{}}))
                .unwrap()
                .is_empty()
        );
        for bad in [
            json!({"status":"200","meta":{"total":3},"results":{}}),
            json!({"status":"200","meta":{"total":0}}),
            json!({"status":"200","meta":{"total":0},"results":{"vacancies":{}}}),
        ] {
            assert_eq!(rows(&bad), Err(FetchError::Decode));
        }
    }

    #[derive(Default)]
    struct Mock(AtomicUsize);

    impl Fetcher for Mock {
        fn get_json<'a>(&'a self, url: &'a str) -> FetchFuture<'a> {
            assert!(url.starts_with(
                "https://opendata.trudvsem.ru/api/v1/vacancies?offset=0&limit=100&modifiedFrom="
            ));
            assert!(url.contains("&modifiedTo="));
            self.0.fetch_add(1, Ordering::Relaxed);
            Box::pin(async {
                Ok(
                    json!({"status":200,"meta":{"total":52000,"limit":100},"results":{"vacancies":[{"vacancy":sample()}]}}),
                )
            })
        }
    }

    #[tokio::test]
    async fn bounded_window_is_deduplicated_cancellable_and_never_complete() {
        let source = SourceRow {
            id: "trudvsem".into(),
            kind: SourceKind::Trudvsem,
            label: "Работа России".into(),
            board: None,
            cursor: None,
        };
        let mock = Mock::default();
        let cancel = AtomicBool::new(false);
        let run = fetch(&mock, &source, &cancel).await.unwrap();
        assert_eq!(mock.0.load(Ordering::Relaxed), 3);
        assert_eq!(run.fetched, Some(3));
        assert_eq!(run.jobs.len(), 1);
        assert!(!run.complete && run.cursor.flatten().is_some());
        cancel.store(true, Ordering::Relaxed);
        let cancelled = fetch(&mock, &source, &cancel).await.unwrap();
        assert_eq!(mock.0.load(Ordering::Relaxed), 3);
        assert!(!cancelled.complete && cancelled.cursor.is_none());
    }

    struct LaggingFeed(AtomicUsize);

    impl Fetcher for LaggingFeed {
        fn get_json<'a>(&'a self, _url: &'a str) -> FetchFuture<'a> {
            // The service lags by a few hours: the two newest windows are empty.
            let call = self.0.fetch_add(1, Ordering::Relaxed);
            Box::pin(async move {
                Ok(if call < 2 {
                    json!({"status":"200","request":{"api":"v1"},"meta":{"total":0,"limit":100},"results":{}})
                } else {
                    json!({"status":"200","meta":{"total":50640,"limit":100},"results":{"vacancies":[{"vacancy":sample()}]}})
                })
            })
        }
    }

    #[tokio::test]
    async fn empty_recent_windows_do_not_fail_the_source() {
        let source = SourceRow {
            id: "trudvsem".into(),
            kind: SourceKind::Trudvsem,
            label: "Работа России".into(),
            board: None,
            cursor: None,
        };
        let feed = LaggingFeed(AtomicUsize::new(0));
        let run = fetch(&feed, &source, &AtomicBool::new(false))
            .await
            .unwrap();
        assert_eq!(feed.0.load(Ordering::Relaxed), 3);
        assert_eq!(run.fetched, Some(1));
        assert_eq!(run.jobs.len(), 1);
    }

    #[tokio::test]
    #[ignore = "explicit opt-in: three bounded GETs to the public Работа России API"]
    async fn public_trudvsem_smoke() {
        assert_eq!(
            std::env::var("GMJ_TEST_TRUDVSEM_PUBLIC_GET").as_deref(),
            Ok("yes")
        );
        let source = SourceRow {
            id: "trudvsem".into(),
            kind: SourceKind::Trudvsem,
            label: "Работа России".into(),
            board: None,
            cursor: None,
        };
        let fetcher = crate::sync::http::HttpFetcher::new().expect("HTTP");
        let run = fetch(&fetcher, &source, &AtomicBool::new(false))
            .await
            .expect("live windows");
        eprintln!("fetched={:?} parsed={}", run.fetched, run.jobs.len());
        assert!(!run.jobs.is_empty());
    }

    #[test]
    fn windows_use_utc_and_reject_out_of_range_checkpoints() {
        let now = parse_iso8601("2026-12-12T00:00:00Z").unwrap();
        let first = windows(now, None);
        assert_eq!(first[0].1, now);
        assert_eq!(first[0].0, first[1].1);
        assert_eq!(first[1].0, first[2].1);
        assert_eq!(first[2].0, now - 3 * DAY_SECONDS);
        assert_eq!(windows(now, Some("bad")), first);
        assert_eq!(windows(now, Some("2030-01-01")), first);
        assert_eq!(
            windows(now, Some("2026-12-11T18:00:00Z"))[2].0,
            now - 6 * HOUR - 900
        );
    }
}
