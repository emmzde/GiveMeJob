//! The sync engine keeps the live library current from public job APIs.
//!
//! A run fetches every enabled source, upserts vacancies, closes postings that
//! disappeared from fully listed boards, applies freshness rules and records a
//! run summary. Network work is async; database writes happen on blocking threads
//! behind a single writer lock so readers (search) are never blocked for long.

pub(crate) mod http;
mod jobicy;
mod public_jobs;
#[cfg(test)]
mod release_checks;
pub(crate) mod sources;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Semaphore;

use self::{
    http::{FetchError, Fetcher},
    sources::{
        arbeitnow_page_url, ashby_url, greenhouse_list_url, lever_url, parse_arbeitnow,
        parse_ashby, parse_greenhouse_job, parse_himalayas, parse_lever, parse_remoteok,
        SourceKind, HIMALAYAS_API, REMOTEOK_API,
    },
};
use crate::{
    library::{
        self, apply_lifecycle, bump_revision,
        fx::store_rates_per_usd,
        ingest::{close_missing, upsert_job, IncomingJob, IngestContext, UpsertOutcome},
        open_writable, visible_job_count,
    },
    timeutil::{now_rfc3339, now_unix, parse_iso8601, DAY_SECONDS},
};

// Keep the anonymous shared quota in mind. Refresh the head, then resume
// the next bounded portion using the provider's opaque continuation.
const HIMALAYAS_HEAD_PAGES: usize = 20;
const HIMALAYAS_BACKFILL_PAGES: usize = 40;
const ARBEITNOW_MAX_PAGES: u32 = 25;
const BOARD_CONCURRENCY: usize = 4;
const FX_API: &str = "https://api.frankfurter.dev/v1/latest?base=USD";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SyncCounts {
    pub(crate) added: u64,
    pub(crate) updated: u64,
    pub(crate) closed: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SyncProgress {
    pub(crate) current: Option<String>,
    pub(crate) done: u32,
    pub(crate) total: u32,
    pub(crate) counts: SyncCounts,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SyncRunReport {
    pub(crate) run_id: i64,
    pub(crate) status: String,
    pub(crate) started_at: String,
    pub(crate) finished_at: String,
    pub(crate) counts: SyncCounts,
    pub(crate) sources_ok: u32,
    pub(crate) sources_failed: u32,
    pub(crate) visible_jobs: u64,
}

#[derive(Debug, Clone)]
struct SourceRow {
    id: String,
    kind: SourceKind,
    board: Option<String>,
    label: String,
    cursor: Option<String>,
}

#[derive(Debug, Default)]
struct SourceResult {
    jobs: Vec<IncomingJob>,
    fetched: Option<usize>,
    jobicy_status: Vec<(String, jobicy::Availability)>,
    complete: bool,
    cursor: Option<Option<String>>,
}

struct SyncShared {
    library: PathBuf,
    write_lock: Mutex<()>,
    counts: Mutex<SyncCounts>,
    done: Mutex<u32>,
}

fn still_enabled(connection: &Connection, id: &str) -> rusqlite::Result<bool> {
    connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sync_sources WHERE id=?1 AND enabled=1)",
        [id],
        |r| r.get(0),
    )
}

/// Sources can be switched off while waiting in the queue or between pages.
/// Never keep a read transaction open across a network await.
struct SelectedFetcher<'a> {
    inner: &'a dyn Fetcher,
    library: &'a Path,
    id: &'a str,
    cancel: &'a AtomicBool,
}

impl Fetcher for SelectedFetcher<'_> {
    fn get_json<'a>(&'a self, url: &'a str) -> http::FetchFuture<'a> {
        Box::pin(async move {
            let path = self.library.to_owned();
            let id = self.id.to_owned();
            let enabled = tokio::task::spawn_blocking(move || {
                let db =
                    crate::catalog::readonly_connection(&path).map_err(|_| FetchError::Disabled)?;
                still_enabled(&db, &id).map_err(|_| FetchError::Disabled)
            })
            .await
            .map_err(|_| FetchError::Disabled)??;
            if !enabled || self.cancel.load(Ordering::Acquire) {
                return Err(FetchError::Disabled);
            }
            self.inner.get_json(url).await
        })
    }
}

fn load_sources(library: &Path) -> rusqlite::Result<Vec<SourceRow>> {
    let connection = open_writable(library).map_err(|_| rusqlite::Error::InvalidQuery)?;
    let mut statement = connection.prepare(
        "SELECT id, kind, board, label, cursor FROM sync_sources WHERE enabled = 1
         ORDER BY CASE kind WHEN 'himalayas' THEN 0 WHEN 'jobicy' THEN 1 WHEN 'remoteok' THEN 2 WHEN 'arbeitnow' THEN 3 ELSE 4 END, id",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, kind, board, label, cursor)| {
            Some(SourceRow {
                kind: SourceKind::parse(&kind)?,
                id,
                board,
                label,
                cursor,
            })
        })
        .collect())
}

/// Keep eligibility in the local catalog. The same limits apply to manual,
/// scheduled, source-specific, failed and interrupted passes.
pub(crate) fn eligible_at(
    kind: &str,
    last_attempt: Option<&str>,
    retry_after: Option<&str>,
) -> i64 {
    let cooldown = SourceKind::parse(kind).map_or(3600, SourceKind::cooldown);
    last_attempt
        .and_then(parse_iso8601)
        .map_or(0, |at| at + cooldown)
        .max(retry_after.and_then(parse_iso8601).unwrap_or(0))
}

pub(crate) fn earliest_source(connection: &Connection) -> rusqlite::Result<Option<i64>> {
    let mut statement = connection.prepare(
        "SELECT s.kind, s.last_attempt_at, m.retry_after_at FROM sync_sources AS s
         LEFT JOIN source_metrics AS m ON m.source_id = s.id WHERE s.enabled = 1",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(eligible_at(
            &row.get::<_, String>(0)?,
            row.get::<_, Option<String>>(1)?.as_deref(),
            row.get::<_, Option<String>>(2)?.as_deref(),
        ))
    })?;
    Ok(rows
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .min())
}

fn ready_sources(library: &Path, ids: Option<&[String]>) -> Result<Vec<SourceRow>, String> {
    let mut sources = load_sources(library).map_err(|_| "library".to_owned())?;
    if let Some(ids) = ids {
        sources.retain(|source| ids.contains(&source.id));
        if sources.len() != ids.len() {
            return Err("sync_no_sources".to_owned());
        }
    }
    if sources.is_empty() {
        return Err("sync_no_sources".to_owned());
    }
    let jobicy_only = sources.len() == 1 && sources[0].kind == SourceKind::Jobicy;
    let mut connection = open_writable(library).map_err(|_| "library".to_owned())?;
    let tx = connection.transaction().map_err(|_| "library".to_owned())?;
    let mut ready = Vec::new();
    let now = now_unix();
    for source in sources {
        let claimed = tx.execute(
            "UPDATE sync_sources SET last_attempt_at = ?1
             WHERE id = ?2 AND enabled = 1
               AND (last_attempt_at IS NULL OR last_attempt_at <= ?3)
               AND NOT EXISTS (SELECT 1 FROM source_metrics WHERE source_id = ?2 AND retry_after_at > ?1)",
            params![crate::timeutil::unix_to_rfc3339(now), source.id,
                crate::timeutil::unix_to_rfc3339(now - source.kind.cooldown())],
        ).map_err(|_| "library".to_owned())?;
        if claimed == 1 {
            ready.push(source);
        }
    }
    tx.commit().map_err(|_| "library".to_owned())?;
    if ready.is_empty() {
        return Err(if jobicy_only {
            "jobicy_cooldown"
        } else {
            "sources_cooldown"
        }
        .to_owned());
    }
    Ok(ready)
}

fn known_ids(library: &Path, source: &str, prefix: Option<&str>) -> HashSet<String> {
    let Ok(connection) = open_writable(library) else {
        return HashSet::new();
    };
    let result = (|| -> rusqlite::Result<HashSet<String>> {
        let mut statement = connection.prepare(
            "SELECT job.source_job_id FROM jobs AS job JOIN job_meta AS meta ON meta.job_id = job.id
             WHERE job.source = ?1 AND (?2 IS NULL OR job.source_job_id LIKE ?2 || '%')",
        )?;
        let rows = statement
            .query_map(params![source, prefix], |row| row.get::<_, String>(0))?
            .collect::<Result<HashSet<_>, _>>()?;
        Ok(rows)
    })();
    result.unwrap_or_default()
}

async fn himalayas_page(
    fetcher: &dyn Fetcher,
    cursor: Option<&str>,
) -> Result<(Vec<IncomingJob>, Option<String>), FetchError> {
    let mut url = reqwest::Url::parse(HIMALAYAS_API).map_err(|_| FetchError::Decode)?;
    url.query_pairs_mut().append_pair("limit", "20");
    if let Some(value) = cursor {
        url.query_pairs_mut().append_pair("cursor", value);
    }
    let raw = fetcher.get_json(url.as_str()).await?;
    let items = raw
        .get("jobs")
        .and_then(Value::as_array)
        .ok_or(FetchError::Decode)?;
    let (jobs, next) = parse_himalayas(&raw);
    let bad_cursor = raw.get("nextCursor").is_some_and(|v| {
        !v.is_null()
            && v.as_str()
                .is_none_or(|s| s.trim().is_empty() || s.len() > 4096)
    });
    if bad_cursor
        || items.len() > 20
        || (items.is_empty() && next.is_some())
        || jobs.len() != items.len()
        || (cursor.is_some() && next.as_deref() == cursor)
    {
        return Err(FetchError::Decode);
    }
    Ok((jobs, next))
}

async fn fetch_source(
    fetcher: &dyn Fetcher,
    library: &Path,
    source: &SourceRow,
    cancel: &AtomicBool,
) -> Result<SourceResult, FetchError> {
    match source.kind {
        SourceKind::Himalayas => {
            let known = {
                let library = library.to_path_buf();
                tokio::task::spawn_blocking(move || known_ids(&library, "himalayas", None))
                    .await
                    .unwrap_or_default()
            };
            let mut result = SourceResult::default();
            let mut cursor: Option<String> = None;
            for page in 0..HIMALAYAS_HEAD_PAGES {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let (jobs, next) = himalayas_page(fetcher, cursor.as_deref()).await?;
                let unknown = jobs
                    .iter()
                    .filter(|job| !known.contains(&job.source_job_id))
                    .count();
                result.jobs.extend(jobs);
                cursor = next;
                if cursor.is_none() || (unknown == 0 && page > 0) {
                    break;
                }
            }
            // Continue a previous backfill, or start one from where the head pass ended.
            let mut backfill = cursor.as_ref().and(source.cursor.clone()).or(cursor);
            for _ in 0..HIMALAYAS_BACKFILL_PAGES {
                let Some(value) = backfill.clone() else { break };
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let (jobs, next) = himalayas_page(fetcher, Some(&value)).await?;
                result.jobs.extend(jobs);
                backfill = next;
            }
            result.cursor = Some(backfill);
            Ok(result)
        }
        SourceKind::Greenhouse | SourceKind::Lever | SourceKind::Ashby => {
            let board = source.board.as_deref().ok_or(FetchError::NotFound)?;
            // Request content in the listing itself. A known ID is not proof
            // that the title, location, deadline or description is unchanged.
            let url = match source.kind {
                SourceKind::Greenhouse => greenhouse_list_url(board, true),
                SourceKind::Lever => lever_url(board),
                _ => ashby_url(board),
            };
            // An unavailable board or malformed envelope is not an empty one.
            let listing = fetcher.get_json(&url).await?;
            let items = if source.kind == SourceKind::Lever {
                listing.as_array()
            } else {
                listing.get("jobs").and_then(Value::as_array)
            }
            .ok_or(FetchError::Decode)?;
            let mut expected = items.len();
            let jobs = match source.kind {
                SourceKind::Greenhouse => {
                    if listing
                        .pointer("/meta/total")
                        .is_some_and(|total| total.as_u64() != Some(items.len() as u64))
                    {
                        return Err(FetchError::Decode);
                    }
                    items
                        .iter()
                        .filter_map(|item| parse_greenhouse_job(board, &source.label, item))
                        .collect()
                }
                SourceKind::Lever => parse_lever(board, &source.label, &listing),
                _ => {
                    expected = items
                        .iter()
                        .filter(|item| item.get("isListed").and_then(Value::as_bool) != Some(false))
                        .count();
                    parse_ashby(board, &source.label, &listing)
                }
            };
            if jobs.len() != expected || advertises_more(&listing) {
                return Err(FetchError::Decode);
            }
            Ok(SourceResult {
                jobs,
                complete: true,
                ..SourceResult::default()
            })
        }
        SourceKind::Arbeitnow => {
            let mut result = SourceResult::default();
            for page in 1..=ARBEITNOW_MAX_PAGES {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let raw = fetcher.get_json(&arbeitnow_page_url(page)).await?;
                let expected = raw
                    .get("data")
                    .and_then(Value::as_array)
                    .ok_or(FetchError::Decode)?;
                let (jobs, has_next) = parse_arbeitnow(&raw);
                if jobs.len() != expected.len() || raw.pointer("/links/next").is_none() {
                    return Err(FetchError::Decode);
                }
                result.jobs.extend(jobs);
                if !has_next {
                    break;
                }
            }
            // A feed is not an authoritative, complete employer board.
            Ok(result)
        }
        SourceKind::RemoteOk => {
            let listing = fetcher.get_json(REMOTEOK_API).await?;
            let items = listing.as_array().ok_or(FetchError::Decode)?;
            let jobs = parse_remoteok(&listing);
            // The first element is a legal notice. Keep the raw count of
            // actual postings even if individual incomplete entries cannot
            // be displayed with a valid canonical link and company.
            let received = items.iter().filter(|item| item.get("id").is_some()).count();
            if jobs.is_empty() {
                return Err(FetchError::Decode);
            }
            Ok(SourceResult {
                jobs,
                fetched: Some(received),
                ..SourceResult::default()
            })
        }
        SourceKind::Jobicy => jobicy::fetch(fetcher, library, cancel).await,
        SourceKind::JobTech => jobtech(fetcher, source, cancel).await,
        SourceKind::Trudvsem => public_jobs::fetch(fetcher, source, cancel).await,
        SourceKind::Remotive => {
            let raw = fetcher.get_json(sources::REMOTIVE_API).await?;
            let items = raw
                .get("jobs")
                .and_then(Value::as_array)
                .ok_or(FetchError::Decode)?;
            let jobs = items
                .iter()
                .filter_map(sources::parse_remotive)
                .collect::<Vec<_>>();
            // A full, unfiltered response is authoritative only if its count
            // and every parsed listing agree. Never mass-close on an empty page.
            if jobs.is_empty()
                || jobs.len() != items.len()
                || advertises_more(&raw)
                || raw.get("job-count").and_then(Value::as_u64) != Some(items.len() as u64)
            {
                return Err(FetchError::Decode);
            }
            Ok(SourceResult {
                jobs,
                complete: true,
                ..SourceResult::default()
            })
        }
    }
}

/// JobSearch caps offset at 2,000 and limit at 100. Always refresh the
/// newest 500, then walk older records using the documented published-before
/// filter. Never claim completeness from this moving window.
async fn jobtech(
    fetcher: &dyn Fetcher,
    source: &SourceRow,
    cancel: &AtomicBool,
) -> Result<SourceResult, FetchError> {
    let mut result = SourceResult::default();
    let mut seen = HashSet::new();
    let mut before: Option<String> = None;
    let mut oldest: Option<String> = None;
    for page in 0..20 {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if page == 5 {
            before = source.cursor.clone().filter(|v| parse_iso8601(v).is_some());
        }
        let offset = if before.is_some() {
            (page - 5) * 100
        } else {
            page * 100
        };
        let mut url = reqwest::Url::parse(sources::JOBTECH_API).map_err(|_| FetchError::Decode)?;
        url.query_pairs_mut()
            .append_pair("limit", "100")
            .append_pair("offset", &offset.to_string())
            .append_pair("sort", "pubdate-desc");
        if let Some(time) = &before {
            url.query_pairs_mut().append_pair("published-before", time);
        }
        let response = fetcher.get_json(url.as_str()).await?;
        let items = response
            .get("hits")
            .and_then(Value::as_array)
            .ok_or(FetchError::Decode)?;
        if items.len() > 100 {
            return Err(FetchError::Decode);
        }
        *result.fetched.get_or_insert(0) += items.len();
        let mut valid = 0;
        for item in items {
            if let Some(job) = sources::parse_jobtech(item) {
                if seen.insert(job.source_job_id.clone()) {
                    result.jobs.push(job);
                }
                valid += 1;
            }
        }
        if !items.is_empty() && valid == 0 {
            return Err(FetchError::Decode);
        }
        if items.len() < 100 {
            oldest = None;
            break;
        }
        oldest = items
            .last()
            .and_then(|v| v.get("publication_date"))
            .and_then(Value::as_str)
            .and_then(|v| v.get(..19))
            .filter(|v| parse_iso8601(v).is_some())
            .map(str::to_owned);
    }
    result.cursor = Some(oldest);
    Ok(result)
}

/// A continuation makes a supposedly complete board unsafe for close_missing.
fn advertises_more(value: &Value) -> bool {
    value
        .get("hasMore")
        .is_some_and(|flag| flag.as_bool() != Some(false))
        || ["/nextCursor", "/links/next", "/meta/next"]
            .iter()
            .any(|path| value.pointer(path).is_some_and(|v| !v.is_null()))
}

fn board_key(source: &SourceRow) -> String {
    if source.kind.is_board() {
        source.id.clone()
    } else {
        source.kind.as_str().to_owned()
    }
}

#[cfg(test)]
fn write_result(
    connection: &mut Connection,
    source: &SourceRow,
    result: &SourceResult,
    now: &str,
) -> rusqlite::Result<SyncCounts> {
    write_selected(connection, source, result, now, &AtomicBool::new(false))?
        .ok_or(rusqlite::Error::InvalidQuery)
}

fn write_selected(
    connection: &mut Connection,
    source: &SourceRow,
    result: &SourceResult,
    now: &str,
    cancel: &AtomicBool,
) -> rusqlite::Result<Option<SyncCounts>> {
    let transaction = connection.transaction()?;
    if cancel.load(Ordering::Acquire) || !still_enabled(&transaction, &source.id)? {
        return Ok(None);
    }
    let context = IngestContext::new(&transaction, now.to_owned())?;
    let mut counts = SyncCounts::default();
    let mut seen = HashSet::new();
    for job in &result.jobs {
        if cancel.load(Ordering::Acquire) {
            return Ok(None);
        }
        let outcome = upsert_job(&transaction, &context, job)?;
        match outcome {
            UpsertOutcome::Added(_) => counts.added += 1,
            UpsertOutcome::Updated(_) => counts.updated += 1,
            UpsertOutcome::Skipped if result.complete || source.kind == SourceKind::Jobicy => {
                // A skipped row invalidates a complete board. Roll back the
                // entire source rather than falsely closing a valid posting.
                return Err(rusqlite::Error::InvalidQuery);
            }
            UpsertOutcome::Unchanged(_) | UpsertOutcome::Skipped => {}
        }
        if let Some(id) = outcome.job_id() {
            seen.insert(id);
        }
    }
    if !result.jobicy_status.is_empty() {
        counts.closed += jobicy::apply_statuses(&transaction, &result.jobicy_status, now)?;
    }
    if result.complete {
        // Two items can map to one row via either the stable ID or the
        // original URL. A matching raw count then conceals a missing job.
        if seen.len() != result.jobs.len() {
            return Err(rusqlite::Error::InvalidQuery);
        }
        counts.closed += close_missing(&transaction, &board_key(source), &seen, now)?;
    }
    transaction.execute(
        "UPDATE sync_sources SET last_attempt_at = ?1, last_success_at = ?1, last_error = NULL,
           last_added = ?2, last_updated = ?3, last_closed = ?4,
           cursor = CASE WHEN ?5 THEN ?6 ELSE cursor END
         WHERE id = ?7",
        params![
            now,
            counts.added as i64,
            counts.updated as i64,
            counts.closed as i64,
            result.cursor.is_some(),
            result.cursor.clone().flatten(),
            source.id
        ],
    )?;
    transaction.execute(
        "INSERT INTO source_metrics(source_id, last_fetched, coverage, retry_after_at)
         VALUES (?1, ?2, ?3, NULL)
         ON CONFLICT(source_id) DO UPDATE SET last_fetched = excluded.last_fetched,
         coverage = excluded.coverage, retry_after_at = NULL",
        params![
            source.id,
            result.fetched.unwrap_or(result.jobs.len()) as i64,
            source.kind.coverage()
        ],
    )?;
    if cancel.load(Ordering::Acquire) {
        return Ok(None);
    }
    transaction.commit()?;
    Ok(Some(counts))
}

fn record_failure(
    shared: &SyncShared,
    source: &SourceRow,
    error: &FetchError,
) -> rusqlite::Result<()> {
    let _guard = shared
        .write_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut connection =
        open_writable(&shared.library).map_err(|_| rusqlite::Error::InvalidQuery)?;
    let tx = connection.transaction()?;
    // Last success and counters describe the most recent committed import.
    // Keep them intact and store the error and cooldown atomically.
    let changed = tx.execute(
        "UPDATE sync_sources SET last_attempt_at = ?1, last_error = ?2 WHERE id = ?3",
        params![now_rfc3339(), error.code(), source.id],
    )?;
    if let FetchError::RetryLater(_, seconds) = error {
        if changed != 0 {
            let until = now_unix()
                .saturating_add(i64::try_from(*seconds).unwrap_or(i64::MAX))
                .min(253402300799);
            tx.execute(
                "INSERT INTO source_metrics(source_id, retry_after_at) VALUES (?1, ?2)
                 ON CONFLICT(source_id) DO UPDATE SET retry_after_at = excluded.retry_after_at",
                params![source.id, crate::timeutil::unix_to_rfc3339(until)],
            )?;
        }
    }
    tx.commit()
}

async fn refresh_fx(fetcher: &dyn Fetcher, library: &Path) {
    // A jobs-only public install must not accidentally contact a currency
    // provider. Only the older, explicitly seeded build supports its FX feed.
    let stale = {
        let library = library.to_path_buf();
        tokio::task::spawn_blocking(move || {
            let Ok(connection) = open_writable(&library) else { return false; };
            connection.query_row(
                "SELECT EXISTS (SELECT 1 FROM library_meta WHERE key = 'library_origin' AND value = 'seed'),
                        max(as_of) FROM fx_rates WHERE provider = 'frankfurter'",
                [], |row| Ok((row.get::<_, bool>(0)?, row.get::<_, Option<String>>(1)?)),
            ).is_ok_and(|(enabled, latest)| {
                enabled && latest.as_deref().and_then(parse_iso8601)
                    .is_none_or(|as_of| now_unix() - as_of > DAY_SECONDS)
            })
        }).await.unwrap_or(false)
    };
    if !stale {
        return;
    }
    let Ok(response) = fetcher.get_json(FX_API).await else {
        return;
    };
    let as_of = response
        .get("date")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let mut rates = response
        .get("rates")
        .and_then(Value::as_object)
        .map(|object| {
            object
                .iter()
                .filter_map(|(currency, value)| value.as_f64().map(|rate| (currency.clone(), rate)))
                .collect::<HashMap<_, _>>()
        })
        .unwrap_or_default();
    if rates.is_empty() || parse_iso8601(&as_of).is_none() {
        return;
    }
    rates.insert("USD".to_owned(), 1.0);
    let library = library.to_path_buf();
    let _ = tokio::task::spawn_blocking(move || {
        open_writable(&library)
            .ok()
            .map(|connection| store_rates_per_usd(&connection, &rates, &as_of, "frankfurter"))
    })
    .await;
}

#[cfg(test)]
pub(crate) async fn run_sync(
    library: PathBuf,
    fetcher: Arc<dyn Fetcher>,
    trigger: &str,
    cancel: Arc<AtomicBool>,
    progress: Arc<dyn Fn(SyncProgress) + Send + Sync>,
) -> Result<SyncRunReport, String> {
    run_selected(library, fetcher, trigger, cancel, progress, None).await
}

/// A selected sync can only narrow the user's current opt-in set.
pub(crate) async fn run_selected(
    library: PathBuf,
    fetcher: Arc<dyn Fetcher>,
    trigger: &str,
    cancel: Arc<AtomicBool>,
    progress: Arc<dyn Fn(SyncProgress) + Send + Sync>,
    source_ids: Option<Vec<String>>,
) -> Result<SyncRunReport, String> {
    let selective = source_ids.is_some();
    let started_at = now_rfc3339();
    let sources = if cancel.load(Ordering::Relaxed) {
        Vec::new()
    } else {
        let library = library.clone();
        tokio::task::spawn_blocking(move || ready_sources(&library, source_ids.as_deref()))
            .await
            .map_err(|_| "worker".to_owned())??
    };
    let run_id = {
        let library = library.clone();
        let trigger = trigger.to_owned();
        let started = started_at.clone();
        tokio::task::spawn_blocking(move || -> rusqlite::Result<i64> {
            let connection = open_writable(&library).map_err(|_| rusqlite::Error::InvalidQuery)?;
            connection.execute(
                "INSERT INTO sync_runs(trigger, started_at, status) VALUES (?1, ?2, 'running')",
                params![trigger, started],
            )?;
            Ok(connection.last_insert_rowid())
        })
        .await
        .map_err(|_| "worker".to_owned())?
        .map_err(|_| "library".to_owned())?
    };

    if !selective && !sources.is_empty() && !cancel.load(Ordering::Relaxed) {
        refresh_fx(fetcher.as_ref(), &library).await;
    }
    let total = u32::try_from(sources.len()).unwrap_or(u32::MAX);
    let shared = Arc::new(SyncShared {
        library: library.clone(),
        write_lock: Mutex::new(()),
        counts: Mutex::new(SyncCounts::default()),
        done: Mutex::new(0),
    });
    progress(SyncProgress {
        current: None,
        done: 0,
        total,
        counts: SyncCounts::default(),
    });

    let semaphore = Arc::new(Semaphore::new(BOARD_CONCURRENCY));
    let mut tasks = tokio::task::JoinSet::new();
    for source in sources {
        let shared = shared.clone();
        let fetcher = fetcher.clone();
        let cancel = cancel.clone();
        let progress = progress.clone();
        let semaphore = semaphore.clone();
        tasks.spawn(async move {
            let _permit = semaphore.acquire_owned().await.ok();
            if cancel.load(Ordering::Relaxed) {
                return (source.kind, false);
            }
            #[cfg(test)]
            let fetching = std::time::Instant::now();
            let selected = SelectedFetcher {
                inner: fetcher.as_ref(),
                library: &shared.library,
                id: &source.id,
                cancel: &cancel,
            };
            let outcome = fetch_source(&selected, &shared.library, &source, &cancel).await;
            #[cfg(test)]
            if std::env::var("GMJ_TEST_PUBLIC_CYCLE").as_deref() == Ok(source.kind.as_str()) {
                eprintln!("fetch_map_us={}", fetching.elapsed().as_micros());
            }
            // A cancellation may race the response. Discard the listings
            // but retain a server-specified retry deadline, even on cancel.
            if cancel.load(Ordering::Acquire) && outcome.is_ok() {
                return (source.kind, false);
            }
            let ok = match outcome {
                Ok(result) => {
                    let shared_write = shared.clone();
                    let source_write = source.clone();
                    let cancel_write = cancel.clone();
                    let written = tokio::task::spawn_blocking(move || {
                        let _guard = shared_write
                            .write_lock
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        let mut connection = open_writable(&shared_write.library)
                            .map_err(|_| rusqlite::Error::InvalidQuery)?;
                        #[cfg(test)]
                        let writing = std::time::Instant::now();
                        let counts = write_selected(
                            &mut connection,
                            &source_write,
                            &result,
                            &now_rfc3339(),
                            &cancel_write,
                        );
                        #[cfg(test)]
                        if std::env::var("GMJ_TEST_PUBLIC_CYCLE").as_deref()
                            == Ok(source_write.kind.as_str())
                        {
                            eprintln!("transaction_us={}", writing.elapsed().as_micros());
                        }
                        counts
                    })
                    .await;
                    match written {
                        Ok(Ok(None)) => false,
                        Ok(Ok(Some(counts))) => {
                            let mut total_counts = shared
                                .counts
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            total_counts.added += counts.added;
                            total_counts.updated += counts.updated;
                            total_counts.closed += counts.closed;
                            true
                        }
                        _ => {
                            let failed = source.clone();
                            let writer = shared.clone();
                            let _ = tokio::task::spawn_blocking(move || {
                                record_failure(&writer, &failed, &FetchError::Decode)
                            })
                            .await;
                            false
                        }
                    }
                }
                Err(FetchError::Disabled) => false,
                Err(error) => {
                    let writer = shared.clone();
                    let failed = source.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        record_failure(&writer, &failed, &error)
                    })
                    .await;
                    false
                }
            };
            let done = {
                let mut done = shared
                    .done
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *done += 1;
                *done
            };
            let counts = shared
                .counts
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            progress(SyncProgress {
                current: Some(source.label.clone()),
                done,
                total,
                counts,
            });
            (source.kind, ok)
        });
    }
    let mut sources_ok = 0;
    let mut sources_failed = 0;
    let mut confirmed_feeds = Vec::new();
    while let Some(joined) = tasks.join_next().await {
        match joined {
            Ok((kind, true)) => {
                sources_ok += 1;
                if !kind.is_board() {
                    confirmed_feeds.push(kind.as_str());
                }
            }
            _ => sources_failed += 1,
        }
    }

    let cancelled = cancel.load(Ordering::Relaxed);
    let counts = shared
        .counts
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let status = if cancelled {
        "cancelled"
    } else if sources_ok == 0 {
        "failed"
    } else if sources_failed > 0 {
        "partial"
    } else {
        "completed"
    };
    let finished_at = now_rfc3339();
    let report = {
        let library = library.clone();
        let counts = counts.clone();
        let started_at = started_at.clone();
        let finished_at = finished_at.clone();
        tokio::task::spawn_blocking(move || -> rusqlite::Result<SyncRunReport> {
            let _guard = shared.write_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut database = open_writable(&library).map_err(|_| rusqlite::Error::InvalidQuery)?;
            let connection = database.transaction()?;
            let lifecycle_closed = apply_lifecycle(&connection, now_unix(), &confirmed_feeds)?;
            library::repair_closed_primaries(&connection)?;
            bump_revision(&connection)?;
            let counts = SyncCounts { closed: counts.closed + lifecycle_closed, ..counts };
            connection.execute(
                "UPDATE sync_runs SET finished_at = ?1, status = ?2, added = ?3, updated = ?4, closed = ?5,
                   sources_ok = ?6, sources_failed = ?7 WHERE id = ?8",
                params![
                    finished_at,
                    status,
                    counts.added as i64,
                    counts.updated as i64,
                    counts.closed as i64,
                    sources_ok,
                    sources_failed,
                    run_id
                ],
            )?;
            let visible_jobs = visible_job_count(&connection).map_err(|_| rusqlite::Error::InvalidQuery)?;
            connection.commit()?;
            Ok(SyncRunReport {
                run_id,
                status: status.to_owned(),
                started_at,
                finished_at,
                counts,
                sources_ok,
                sources_failed,
                visible_jobs,
            })
        })
        .await
        .map_err(|_| "worker".to_owned())?
        .map_err(|_| "library".to_owned())?
    };
    Ok(report)
}

#[cfg(test)]
mod tests {
    use std::sync::{atomic::AtomicBool, Arc, Mutex};

    use rusqlite::Connection;
    use serde_json::json;

    use super::{http::tests_support::FakeFetcher, run_sync, SyncProgress};
    use crate::library::{build_from_seed, tests_support::write_seed};

    fn library() -> (tempfile::TempDir, std::path::PathBuf) {
        let directory = tempfile::tempdir().expect("temp dir");
        let seed = directory.path().join("seed.sqlite");
        write_seed(&seed);
        let path = directory.path().join("library.sqlite");
        build_from_seed(&seed, &path, "1", "2026-07-29T20:30:03Z", &|_| {}).expect("build");
        let connection = Connection::open(&path).expect("open");
        // Keep the test focused on a few sources.
        connection
            .execute("UPDATE sync_sources SET enabled = id IN ('greenhouse:acme', 'himalayas', 'lever:beta')", [])
            .expect("disable");
        (directory, path)
    }

    #[tokio::test]
    async fn full_sync_adds_confirms_closes_and_records_a_run() {
        let (_directory, path) = library();
        let fetcher = FakeFetcher::default()
            .route(
                "https://boards-api.greenhouse.io/v1/boards/acme/jobs?content=true",
                Ok(json!({"jobs": [
                    {"id": 1, "title": "Senior Python Engineer", "absolute_url": "https://job-boards.greenhouse.io/acme/jobs/1", "location": {"name": "US"}, "content": "Updated Python description"},
                    {"id": 7, "title": "Rust Engineer", "absolute_url": "https://job-boards.greenhouse.io/acme/jobs/7", "location": {"name": "Berlin, Germany"}, "content": "&lt;p&gt;Rust and Kafka&lt;/p&gt;", "first_published": "2026-12-09T10:00:00Z"}
                ]})),
            )
            .route(
                "https://himalayas.app/jobs/api?limit=20",
                Ok(json!({"nextCursor": null, "jobs": [{
                    "title": "Data Analyst", "companyName": "Gamma", "guid": "https://himalayas.app/companies/gamma/jobs/data-analyst",
                    "description": "<p>SQL and Tableau</p>", "pubDate": 1797010219, "expiryDate": 1802194219,
                    "locationRestrictions": ["Germany"], "seniority": ["Mid-level"], "employmentType": "Full Time"
                }]})),
            )
            .route("https://api.lever.co/v0/postings/beta?mode=json", Ok(json!([])));
        let fetcher = Arc::new(fetcher);
        let events = Arc::new(Mutex::new(Vec::<SyncProgress>::new()));
        let recorder = events.clone();
        let report = run_sync(
            path.clone(),
            fetcher.clone(),
            "manual",
            Arc::new(AtomicBool::new(false)),
            Arc::new(move |event| recorder.lock().expect("events").push(event)),
        )
        .await
        .expect("sync should succeed");

        // FX refresh is best-effort and never fails a run.
        assert_eq!(report.status, "completed", "{report:?}");
        assert_eq!(report.counts.added, 2);
        // Only a complete board can prove absence; the July feed row stays stale.
        assert_eq!(report.counts.closed, 1);
        assert_eq!(report.counts.updated, 1);
        assert_eq!(report.sources_ok, 3);
        assert!(
            !fetcher
                .requested()
                .iter()
                .any(|url| url.ends_with("/jobs/1")),
            "known jobs update via the full listing, not per-job requests"
        );

        let connection = Connection::open(&path).expect("open");
        let status: String = connection
            .query_row("SELECT status FROM job_meta WHERE job_id = 1", [], |row| {
                row.get(0)
            })
            .expect("status");
        assert_eq!(status, "active", "a listed seed job is confirmed");
        let lever: String = connection
            .query_row("SELECT status FROM job_meta WHERE job_id = 3", [], |row| {
                row.get(0)
            })
            .expect("lever");
        assert_eq!(lever, "closed");
        let runs: i64 = connection
            .query_row(
                "SELECT count(*) FROM sync_runs WHERE status <> 'running'",
                [],
                |row| row.get(0),
            )
            .expect("runs");
        assert_eq!(runs, 1);
        assert_eq!(
            events
                .lock()
                .expect("events")
                .last()
                .map(|event| event.done),
            Some(3)
        );
    }
}
