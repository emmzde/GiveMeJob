//! The sync engine keeps the live library current from public job APIs.
//!
//! A run fetches every enabled source, upserts vacancies, closes postings that
//! disappeared from fully listed boards, applies freshness rules and records a
//! run summary. Network work is async; database writes happen on blocking threads
//! behind a single writer lock so readers (search) are never blocked for long.

pub(crate) mod http;
pub(crate) mod sources;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Semaphore;

use self::{
    http::{FetchError, Fetcher},
    sources::{
        arbeitnow_page_url, ashby_url, greenhouse_job_url, greenhouse_list_url, lever_url,
        parse_arbeitnow, parse_ashby, parse_greenhouse_job, parse_greenhouse_stubs,
        parse_himalayas, parse_jobicy, parse_lever, parse_remoteok, SourceKind, HIMALAYAS_API,
        JOBICY_API, REMOTEOK_API,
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

const HIMALAYAS_HEAD_PAGES: usize = 100;
const HIMALAYAS_BACKFILL_PAGES: usize = 120;
const ARBEITNOW_MAX_PAGES: u32 = 25;
const GREENHOUSE_CONTENT_LISTING_THRESHOLD: usize = 15;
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
    confirmed: Vec<String>,
    complete: bool,
    cursor: Option<Option<String>>,
}

struct SyncShared {
    library: PathBuf,
    write_lock: Mutex<()>,
    counts: Mutex<SyncCounts>,
    done: Mutex<u32>,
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
                let url = match &cursor {
                    Some(value) => format!("{HIMALAYAS_API}?limit=20&cursor={value}"),
                    None => format!("{HIMALAYAS_API}?limit=20"),
                };
                let (jobs, next) = parse_himalayas(&fetcher.get_json(&url).await?);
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
            let mut backfill = source.cursor.clone().or(cursor);
            for _ in 0..HIMALAYAS_BACKFILL_PAGES {
                let Some(value) = backfill.clone() else { break };
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let url = format!("{HIMALAYAS_API}?limit=20&cursor={value}");
                match fetcher.get_json(&url).await {
                    Ok(page) => {
                        let (jobs, next) = parse_himalayas(&page);
                        result.jobs.extend(jobs);
                        backfill = next;
                    }
                    Err(_) => break,
                }
            }
            result.cursor = Some(backfill);
            Ok(result)
        }
        SourceKind::Greenhouse => {
            let board = source.board.as_deref().ok_or(FetchError::NotFound)?;
            let listing = match fetcher.get_json(&greenhouse_list_url(board, false)).await {
                Ok(value) => value,
                Err(FetchError::NotFound) => {
                    return Ok(SourceResult {
                        complete: true,
                        ..SourceResult::default()
                    })
                }
                Err(error) => return Err(error),
            };
            let stubs = parse_greenhouse_stubs(&listing);
            let prefix = format!("{}:", board.to_lowercase());
            let known = {
                let library = library.to_path_buf();
                let prefix = prefix.clone();
                tokio::task::spawn_blocking(move || {
                    known_ids(&library, "greenhouse", Some(&prefix))
                })
                .await
                .unwrap_or_default()
            };
            let mut result = SourceResult {
                complete: true,
                ..SourceResult::default()
            };
            let mut new_ids = Vec::new();
            for stub in &stubs {
                let key = format!("{prefix}{}", stub.id);
                if known.contains(&key) {
                    result.confirmed.push(key);
                } else {
                    new_ids.push(stub.id.clone());
                }
            }
            if new_ids.len() > GREENHOUSE_CONTENT_LISTING_THRESHOLD {
                let full = fetcher.get_json(&greenhouse_list_url(board, true)).await?;
                let wanted = new_ids.iter().collect::<HashSet<_>>();
                for item in full
                    .get("jobs")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let id = item
                        .get("id")
                        .map(|value| value.to_string().trim_matches('"').to_owned());
                    if id.as_ref().is_some_and(|id| wanted.contains(id)) {
                        if let Some(job) = parse_greenhouse_job(board, &source.label, item) {
                            result.jobs.push(job);
                        }
                    }
                }
            } else {
                for id in new_ids {
                    if cancel.load(Ordering::Relaxed) {
                        result.complete = false;
                        break;
                    }
                    match fetcher.get_json(&greenhouse_job_url(board, &id)).await {
                        Ok(item) => {
                            if let Some(job) = parse_greenhouse_job(board, &source.label, &item) {
                                result.jobs.push(job);
                            }
                        }
                        Err(FetchError::NotFound) => {}
                        Err(error) => return Err(error),
                    }
                }
            }
            Ok(result)
        }
        SourceKind::Lever | SourceKind::Ashby => {
            let board = source.board.as_deref().ok_or(FetchError::NotFound)?;
            let url = if source.kind == SourceKind::Lever {
                lever_url(board)
            } else {
                ashby_url(board)
            };
            let listing = match fetcher.get_json(&url).await {
                Ok(value) => value,
                Err(FetchError::NotFound) => {
                    return Ok(SourceResult {
                        complete: true,
                        ..SourceResult::default()
                    })
                }
                Err(error) => return Err(error),
            };
            let jobs = if source.kind == SourceKind::Lever {
                parse_lever(board, &source.label, &listing)
            } else {
                parse_ashby(board, &source.label, &listing)
            };
            Ok(SourceResult {
                jobs,
                complete: true,
                ..SourceResult::default()
            })
        }
        SourceKind::Arbeitnow => {
            let mut result = SourceResult::default();
            let mut reached_end = false;
            for page in 1..=ARBEITNOW_MAX_PAGES {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let (jobs, has_next) =
                    parse_arbeitnow(&fetcher.get_json(&arbeitnow_page_url(page)).await?);
                result.jobs.extend(jobs);
                if !has_next {
                    reached_end = true;
                    break;
                }
            }
            result.complete = reached_end;
            Ok(result)
        }
        SourceKind::RemoteOk => Ok(SourceResult {
            jobs: parse_remoteok(&fetcher.get_json(REMOTEOK_API).await?),
            ..SourceResult::default()
        }),
        SourceKind::Jobicy => Ok(SourceResult {
            jobs: parse_jobicy(&fetcher.get_json(JOBICY_API).await?),
            ..SourceResult::default()
        }),
    }
}

fn board_key(source: &SourceRow) -> String {
    if source.kind.is_board() {
        source.id.clone()
    } else {
        source.kind.as_str().to_owned()
    }
}

fn write_result(
    connection: &mut Connection,
    source: &SourceRow,
    result: &SourceResult,
    now: &str,
) -> rusqlite::Result<SyncCounts> {
    let transaction = connection.transaction()?;
    let context = IngestContext::new(&transaction, now.to_owned())?;
    let mut counts = SyncCounts::default();
    let mut seen = HashSet::new();
    for job in &result.jobs {
        let outcome = upsert_job(&transaction, &context, job)?;
        match outcome {
            UpsertOutcome::Added(_) => counts.added += 1,
            UpsertOutcome::Updated(_) => counts.updated += 1,
            UpsertOutcome::Unchanged(_) | UpsertOutcome::Skipped => {}
        }
        if let Some(id) = outcome.job_id() {
            seen.insert(id);
        }
    }
    if !result.confirmed.is_empty() {
        let mut lookup = transaction
            .prepare_cached("SELECT id FROM jobs WHERE source = ?1 AND source_job_id = ?2")?;
        let mut confirm = transaction.prepare_cached(
            "UPDATE job_meta SET status = 'active', closed_at = NULL, last_seen_at = ?1 WHERE job_id = ?2",
        )?;
        for source_job_id in &result.confirmed {
            if let Some(id) = lookup
                .query_row(params![source.kind.as_str(), source_job_id], |row| {
                    row.get::<_, i64>(0)
                })
                .optional()?
            {
                confirm.execute(params![now, id])?;
                seen.insert(id);
            }
        }
    }
    if result.complete {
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
    transaction.commit()?;
    Ok(counts)
}

fn record_failure(library: &Path, source: &SourceRow, error: &FetchError) {
    if let Ok(connection) = open_writable(library) {
        let _ = connection.execute(
            "UPDATE sync_sources SET last_attempt_at = ?1, last_error = ?2 WHERE id = ?3",
            params![now_rfc3339(), error.code(), source.id],
        );
    }
}

async fn refresh_fx(fetcher: &dyn Fetcher, library: &Path) {
    let stale = {
        let library = library.to_path_buf();
        tokio::task::spawn_blocking(move || {
            open_writable(&library)
                .ok()
                .and_then(|connection| {
                    connection
                        .query_row(
                            "SELECT max(as_of) FROM fx_rates WHERE provider = 'frankfurter'",
                            [],
                            |row| row.get::<_, Option<String>>(0),
                        )
                        .ok()
                        .flatten()
                })
                .and_then(|as_of| parse_iso8601(&as_of))
                .is_none_or(|as_of| now_unix() - as_of > DAY_SECONDS)
        })
        .await
        .unwrap_or(true)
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

/// Runs one complete sync against `library`. `progress` is called after every source.
pub(crate) async fn run_sync(
    library: PathBuf,
    fetcher: Arc<dyn Fetcher>,
    trigger: &str,
    cancel: Arc<AtomicBool>,
    progress: Arc<dyn Fn(SyncProgress) + Send + Sync>,
) -> Result<SyncRunReport, String> {
    let started_at = now_rfc3339();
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

    refresh_fx(fetcher.as_ref(), &library).await;
    let sources = {
        let library = library.clone();
        tokio::task::spawn_blocking(move || load_sources(&library))
            .await
            .map_err(|_| "worker".to_owned())?
            .map_err(|_| "library".to_owned())?
    };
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
            let outcome = fetch_source(fetcher.as_ref(), &shared.library, &source, &cancel).await;
            let ok = match outcome {
                Ok(result) => {
                    let shared_write = shared.clone();
                    let source_write = source.clone();
                    let written = tokio::task::spawn_blocking(move || {
                        let _guard = shared_write
                            .write_lock
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        let mut connection = open_writable(&shared_write.library)
                            .map_err(|_| rusqlite::Error::InvalidQuery)?;
                        write_result(&mut connection, &source_write, &result, &now_rfc3339())
                    })
                    .await;
                    match written {
                        Ok(Ok(counts)) => {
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
                            record_failure(&shared.library, &source, &FetchError::Decode);
                            false
                        }
                    }
                }
                Err(error) => {
                    let library = shared.library.clone();
                    let failed = source.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        record_failure(&library, &failed, &error)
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
    } else if sources_ok == 0 && sources_failed > 0 {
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
            let connection = open_writable(&library).map_err(|_| rusqlite::Error::InvalidQuery)?;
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
            .execute("UPDATE sync_sources SET enabled = 0 WHERE id NOT IN ('greenhouse:acme', 'himalayas', 'lever:beta')", [])
            .expect("disable");
        (directory, path)
    }

    #[tokio::test]
    async fn full_sync_adds_confirms_closes_and_records_a_run() {
        let (_directory, path) = library();
        let fetcher = FakeFetcher::default()
            .route(
                "https://boards-api.greenhouse.io/v1/boards/acme/jobs",
                Ok(json!({"jobs": [
                    {"id": 1, "title": "Senior Python Engineer", "absolute_url": "https://job-boards.greenhouse.io/acme/jobs/1", "location": {"name": "US"}},
                    {"id": 7, "title": "Rust Engineer", "absolute_url": "https://job-boards.greenhouse.io/acme/jobs/7", "location": {"name": "Berlin, Germany"}}
                ]})),
            )
            .route(
                "https://boards-api.greenhouse.io/v1/boards/acme/jobs/7",
                Ok(json!({"id": 7, "title": "Rust Engineer", "absolute_url": "https://job-boards.greenhouse.io/acme/jobs/7",
                          "location": {"name": "Berlin, Germany"}, "company_name": "Acme", "content": "&lt;p&gt;Rust and Kafka&lt;/p&gt;",
                          "first_published": "2026-12-09T10:00:00Z"})),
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
        // The Lever posting disappeared and the July Himalayas posting outlived its 60 days.
        assert_eq!(report.counts.closed, 2);
        assert_eq!(report.sources_ok, 3);
        assert!(
            !fetcher
                .requested()
                .iter()
                .any(|url| url.ends_with("/jobs/1")),
            "known jobs are not refetched"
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
