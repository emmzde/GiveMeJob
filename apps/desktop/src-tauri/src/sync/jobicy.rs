//! Public, anonymous Jobicy Jobs API. The feed is a rolling seven-day window,
//! not a list of all still-open vacancies. See https://jobicy.com/jobs-rss-feed.
use std::{
    collections::HashSet,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use rusqlite::{params, Connection};
use serde_json::Value;

use super::{
    http::{FetchError, Fetcher},
    sources::{parse_jobicy, JOBICY_API},
    SourceResult,
};
use crate::{
    library::open_writable,
    timeutil::{now_unix, unix_to_rfc3339, DAY_SECONDS},
};

const STATUS_API: &str = "https://jobicy.com/api/jobs/status?ids=";
const MAX_PAGES: usize = 100;
const MAX_STATUS_BATCHES: usize = 50;

#[derive(Debug, Clone, Copy)]
pub(super) enum Availability {
    Active,
    Closed,
    Unknown,
}

fn public_link(value: &str) -> bool {
    reqwest::Url::parse(value).ok().is_some_and(|url| {
        url.scheme() == "https"
            && matches!(url.host_str(), Some("jobicy.com" | "www.jobicy.com"))
            && url.path().starts_with("/jobs/")
    })
}

fn job_array(page: &Value) -> Result<&Vec<Value>, FetchError> {
    let items = page
        .get("jobs")
        .and_then(Value::as_array)
        .ok_or(FetchError::Decode)?;
    if items.len() > 100
        || page
            .get("success")
            .is_some_and(|v| v.as_bool() != Some(true))
        || page
            .get("jobCount")
            .is_some_and(|n| n.as_u64() != Some(items.len() as u64))
    {
        return Err(FetchError::Decode);
    }
    Ok(items)
}

fn previous_ids(path: &Path) -> rusqlite::Result<Vec<String>> {
    let connection = open_writable(path).map_err(|_| rusqlite::Error::InvalidQuery)?;
    let cutoff = unix_to_rfc3339(now_unix() - DAY_SECONDS);
    // No saved-search filters, shortlist membership or other user data ever
    // enter the request. IDs come only from previously cached public posts.
    let mut statement = connection.prepare(
        "SELECT job.source_job_id FROM jobs job JOIN job_meta m ON job.id = m.job_id
         WHERE job.source = 'jobicy' AND m.status <> 'closed'
           AND (m.last_seen_at IS NULL OR m.last_seen_at <= ?1)
         ORDER BY (m.status = 'active') DESC, m.last_seen_at, m.job_id",
    )?;
    let ids = statement
        .query_map([cutoff], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(ids)
}

pub(super) async fn fetch(
    fetcher: &dyn Fetcher,
    library: &Path,
    cancel: &AtomicBool,
) -> Result<SourceResult, FetchError> {
    let mut result = SourceResult::default();
    let mut seen = HashSet::new();
    let mut cursors = HashSet::new();
    let mut url = JOBICY_API.to_owned();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(result);
        }
        let page = fetcher.get_json(&url).await?;
        let items = job_array(&page)?;
        *result.fetched.get_or_insert(0) += items.len();
        let jobs = parse_jobicy(&page);
        if jobs.len() != items.len() {
            return Err(FetchError::Decode);
        }
        for job in jobs {
            if !public_link(&job.source_url) || !valid_id(&job.source_job_id) {
                return Err(FetchError::Decode);
            }
            if seen.insert(job.source_job_id.clone()) {
                result.jobs.push(job);
            }
        }
        let next = match page.get("nextCursor") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if !s.is_empty() && s.len() <= 4096 => Some(s),
            _ => return Err(FetchError::Decode),
        };
        if page
            .get("hasMore")
            .is_some_and(|more| more.as_bool() != Some(next.is_some()))
        {
            return Err(FetchError::Decode);
        }
        let Some(next) = next else { break };
        if items.is_empty() || cursors.len() + 1 >= MAX_PAGES || !cursors.insert(next.clone()) {
            return Err(FetchError::Decode);
        }
        let mut page_url = reqwest::Url::parse(JOBICY_API).map_err(|_| FetchError::Decode)?;
        page_url.query_pairs_mut().append_pair("cursor", next);
        url = page_url.to_string();
    }

    let path = library.to_owned();
    let ids = tokio::task::spawn_blocking(move || previous_ids(&path))
        .await
        .map_err(|_| FetchError::Decode)?
        .map_err(|_| FetchError::Decode)?
        .into_iter()
        .filter(|id| valid_id(id) && !seen.contains(id))
        .take(MAX_STATUS_BATCHES * 100)
        .collect::<Vec<_>>();
    for chunk in ids.chunks(100) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let response = fetcher
            .get_json(&format!("{STATUS_API}{}", chunk.join(",")))
            .await?;
        let mut expected = chunk.iter().map(String::as_str).collect::<HashSet<_>>();
        for item in job_array(&response)? {
            let id = item
                .get("id")
                .and_then(Value::as_u64)
                .ok_or(FetchError::Decode)?
                .to_string();
            if !expected.remove(id.as_str()) {
                return Err(FetchError::Decode);
            }
            let status = match item.get("status").and_then(Value::as_str) {
                Some("active") => Availability::Active,
                Some("closed") => Availability::Closed,
                Some("unknown") => Availability::Unknown,
                _ => return Err(FetchError::Decode),
            };
            result.jobicy_status.push((id, status));
        }
        if !expected.is_empty() {
            return Err(FetchError::Decode);
        }
    }
    Ok(result)
}

fn valid_id(id: &str) -> bool {
    !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit()) && id.parse::<u64>().is_ok()
}

pub(super) fn apply_statuses(
    connection: &Connection,
    results: &[(String, Availability)],
    now: &str,
) -> rusqlite::Result<u64> {
    let mut closed = 0;
    let mut update = connection.prepare_cached(
        "UPDATE job_meta SET status = ?1,
           last_seen_at = CASE WHEN ?1 = 'active' THEN ?2 ELSE last_seen_at END,
           closed_at = CASE WHEN ?1 = 'closed' THEN ?2 ELSE NULL END
         WHERE job_id = (SELECT id FROM jobs WHERE source = 'jobicy' AND source_job_id = ?3)
           AND status <> 'closed'",
    )?;
    for (id, state) in results {
        let status = match state {
            Availability::Active => "active",
            Availability::Closed => "closed",
            Availability::Unknown => "stale",
        };
        let affected = update.execute(params![status, now, id])?;
        if matches!(state, Availability::Closed) {
            closed += affected as u64;
        }
    }
    Ok(closed)
}
