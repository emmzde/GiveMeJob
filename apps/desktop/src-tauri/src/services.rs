//! Long-running background services: scheduled job sync, saved-search alerts,
//! reminder notifications, daily backups and update checks.

use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;

use crate::{
    backup,
    catalog::{readonly_connection, CatalogManager},
    ipc::IpcError,
    library::{open_writable, visible_job_count},
    search::{
        dto::{JobId, SearchQuery},
        get_job_detail, search_catalog,
    },
    sync::{http::HttpFetcher, run_selected, SyncCounts, SyncProgress, SyncRunReport},
    timeutil::{now_rfc3339, now_unix, parse_iso8601},
    updates::{self, UpdateInfo},
    user::UserStore,
    workspace::{self, JobSnapshot},
};

const SETTINGS_KEY: &str = "app";
const TICK: Duration = Duration::from_secs(60);
const STARTUP_DELAY: Duration = Duration::from_secs(20);
const UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct AppSettings {
    pub(crate) onboarding_completed: bool,
    pub(crate) sync_auto: bool,
    pub(crate) sync_interval_hours: u32,
    // Older profiles use whole hours only. A selected short interval
    // overrides, rather than rounds or overwrites, the previous hour choice.
    pub(crate) sync_interval_minutes: Option<u32>,
    pub(crate) notify_new_matches: bool,
    pub(crate) notify_reminders: bool,
    pub(crate) check_updates: bool,
    pub(crate) auto_backup: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            onboarding_completed: false,
            sync_auto: false,
            sync_interval_hours: 6,
            sync_interval_minutes: None,
            notify_new_matches: true,
            notify_reminders: true,
            check_updates: false,
            auto_backup: true,
        }
    }
}

impl AppSettings {
    fn interval_minutes(&self) -> u32 {
        self.sync_interval_minutes
            .unwrap_or_else(|| self.sync_interval_hours.saturating_mul(60))
    }

    fn validate(&self) -> Result<(), IpcError> {
        if [1, 3, 6, 12, 24, 48].contains(&self.sync_interval_hours)
            && matches!(self.sync_interval_minutes, None | Some(15 | 30))
        {
            Ok(())
        } else {
            Err(IpcError::InvalidQuery)
        }
    }
}

pub(crate) fn read_settings(store: &UserStore) -> Result<AppSettings, IpcError> {
    let Some(value) = store.get_setting(SETTINGS_KEY)? else {
        return Ok(AppSettings::default());
    };
    let settings: AppSettings =
        serde_json::from_value(value).map_err(|_| IpcError::UserDataUnavailable)?;
    settings
        .validate()
        .map_err(|_| IpcError::UserDataUnavailable)?;
    Ok(settings)
}

pub(crate) fn load_settings(store: &UserStore) -> AppSettings {
    // A missing/locked profile must not opt anyone into network or maintenance.
    read_settings(store).unwrap_or_else(|_| AppSettings {
        auto_backup: false,
        notify_reminders: false,
        notify_new_matches: false,
        ..AppSettings::default()
    })
}

pub(crate) fn save_settings(
    store: &UserStore,
    settings: &AppSettings,
) -> Result<AppSettings, IpcError> {
    settings.validate()?;
    store.set_setting(
        SETTINGS_KEY,
        &serde_json::to_value(settings).map_err(|_| IpcError::Internal)?,
    )?;
    Ok(settings.clone())
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LastRun {
    pub(crate) status: String,
    pub(crate) trigger: String,
    pub(crate) started_at: String,
    pub(crate) finished_at: Option<String>,
    pub(crate) added: u64,
    pub(crate) updated: u64,
    pub(crate) closed: u64,
    pub(crate) sources_ok: u32,
    pub(crate) sources_failed: u32,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SyncStatus {
    pub(crate) running: bool,
    pub(crate) progress: Option<SyncProgress>,
    pub(crate) last_run: Option<LastRun>,
    pub(crate) last_success_at: Option<String>,
    pub(crate) next_auto_at: Option<String>,
    pub(crate) visible_jobs: u64,
    pub(crate) auto: bool,
    pub(crate) error: Option<String>,
}

struct ServicesInner {
    app: AppHandle,
    catalog: CatalogManager,
    user: UserStore,
    running: AtomicBool,
    cancel: Arc<AtomicBool>,
    progress: Mutex<Option<SyncProgress>>,
    update: Mutex<Option<UpdateInfo>>,
    last_update_check: Mutex<Option<Instant>>,
    notified_update: Mutex<Option<String>>,
    last_failure: Mutex<Option<String>>,
    last_age_check: Mutex<Option<Instant>>,
}

#[derive(Clone)]
pub(crate) struct Services {
    inner: Arc<ServicesInner>,
}

impl Services {
    pub(crate) fn new(app: AppHandle, catalog: CatalogManager, user: UserStore) -> Self {
        Self {
            inner: Arc::new(ServicesInner {
                app,
                catalog,
                user,
                running: AtomicBool::new(false),
                cancel: Arc::new(AtomicBool::new(false)),
                progress: Mutex::new(None),
                update: Mutex::new(None),
                last_update_check: Mutex::new(None),
                notified_update: Mutex::new(None),
                last_failure: Mutex::new(None),
                last_age_check: Mutex::new(None),
            }),
        }
    }

    fn library_path(&self) -> Result<PathBuf, IpcError> {
        Ok(self.inner.catalog.available_catalog()?.path)
    }

    pub(crate) fn backups_dir(&self) -> Option<PathBuf> {
        self.inner
            .user
            .path()?
            .parent()
            .map(|parent| parent.join("backups"))
    }

    pub(crate) fn notify(&self, title: &str, body: &str) {
        let _ = self
            .inner
            .app
            .notification()
            .builder()
            .title(title)
            .body(body)
            .show();
    }

    pub(crate) fn start(&self) {
        let services = self.clone();
        tauri::async_runtime::spawn(async move {
            // Wait for the job library to become available.
            while services.inner.catalog.available_catalog().is_err() {
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
            let startup = services.clone();
            let _ =
                tauri::async_runtime::spawn_blocking(move || startup.startup_maintenance()).await;
            tokio::time::sleep(STARTUP_DELAY).await;
            loop {
                services.tick().await;
                tokio::time::sleep(TICK).await;
            }
        });
    }

    fn startup_maintenance(&self) {
        let settings = load_settings(&self.inner.user);
        if settings.auto_backup {
            if let (Some(path), Some(directory)) = (self.inner.user.path(), self.backups_dir()) {
                let _ = backup::auto_backup(path, &directory);
            }
        }
        let _ = self.hydrate_snapshots();
    }

    /// Applications migrated from v1 only knew a job ID; copy the vacancy facts in.
    pub(crate) fn hydrate_snapshots(&self) -> Result<usize, IpcError> {
        let connection = self.inner.user.connection()?;
        let pending = workspace::pending_snapshots(&connection)?;
        if pending.is_empty() {
            return Ok(0);
        }
        let library = readonly_connection(&self.library_path()?)?;
        let mut filled = 0;
        for (application_id, job_id) in pending {
            let snapshot = JobId::from_i64(job_id)
                .and_then(|id| get_job_detail(&library, &id))
                .map(|detail| JobSnapshot::from(&detail))
                .unwrap_or(JobSnapshot {
                    title: format!("#{job_id}"),
                    company: "—".to_owned(),
                    location: String::new(),
                    source: None,
                    source_url: None,
                    salary_text: None,
                });
            workspace::fill_snapshot(&connection, &application_id, &snapshot)?;
            filled += 1;
        }
        Ok(filled)
    }

    async fn tick(&self) {
        let settings = load_settings(&self.inner.user);
        if settings.notify_reminders {
            let user = self.inner.user.clone();
            let due = tauri::async_runtime::spawn_blocking(move || {
                user.connection().and_then(|connection| {
                    workspace::take_due_reminders(&connection, &now_rfc3339())
                })
            })
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
            for reminder in due {
                let body = match &reminder.application_label {
                    Some(label) => format!("{}\n{label}", reminder.title),
                    None => reminder.title.clone(),
                };
                self.notify("GiveMeJob! — reminder", &body);
                let _ = self.inner.app.emit("reminders://due", &reminder);
            }
        }
        let age_due = self
            .inner
            .last_age_check
            .lock()
            .map(|last| last.is_none_or(|time| time.elapsed() >= Duration::from_secs(15 * 60)))
            .unwrap_or(false);
        if age_due && !self.inner.running.load(Ordering::Acquire) {
            if let Ok(path) = self.library_path() {
                if let Ok(Ok(changes)) =
                    tauri::async_runtime::spawn_blocking(move || crate::library::age_offline(&path))
                        .await
                {
                    if let Ok(mut last) = self.inner.last_age_check.lock() {
                        *last = Some(Instant::now());
                    }
                    if let Some(count) = changes {
                        self.inner.catalog.set_visible_jobs(count);
                        let _ = self.inner.app.emit("library://changed", ());
                    }
                }
            }
        }
        if settings.sync_auto
            && settings.onboarding_completed
            && !self.inner.running.load(Ordering::Acquire)
        {
            let status = self.status();
            let due = status
                .next_auto_at
                .as_deref()
                .and_then(parse_iso8601)
                .is_some_and(|next| now_unix() >= next);
            if due {
                let _ = self.sync_now("auto").await;
            }
        }
        if settings.check_updates {
            let stale = self
                .inner
                .last_update_check
                .lock()
                .map(|last| last.is_none_or(|time| time.elapsed() >= UPDATE_CHECK_INTERVAL))
                .unwrap_or(false);
            if stale {
                let _ = self.check_updates().await;
            }
        }
    }

    pub(crate) async fn check_updates(&self) -> Result<UpdateInfo, IpcError> {
        if let Ok(mut last) = self.inner.last_update_check.lock() {
            *last = Some(Instant::now());
        }
        let info = updates::check().await.map_err(|_| IpcError::OpenFailed)?;
        if let Ok(mut stored) = self.inner.update.lock() {
            *stored = Some(info.clone());
        }
        if info.available {
            let _ = self.inner.app.emit("app://update-available", &info);
            let should_notify = self
                .inner
                .notified_update
                .lock()
                .map(|mut notified| {
                    let fresh = notified.as_deref() != info.latest_version.as_deref();
                    *notified = info.latest_version.clone();
                    fresh
                })
                .unwrap_or(false);
            if should_notify {
                self.notify(
                    "GiveMeJob! update available",
                    &format!(
                        "Version {} is available.",
                        info.latest_version.clone().unwrap_or_default()
                    ),
                );
            }
        }
        Ok(info)
    }

    pub(crate) fn last_update(&self) -> Option<UpdateInfo> {
        self.inner.update.lock().ok().and_then(|info| info.clone())
    }

    pub(crate) fn status(&self) -> SyncStatus {
        let settings = load_settings(&self.inner.user);
        let progress = self
            .inner
            .progress
            .lock()
            .ok()
            .and_then(|value| value.clone());
        let running = self.inner.running.load(Ordering::Acquire);
        let mut status = SyncStatus {
            running,
            progress: if running { progress } else { None },
            last_run: None,
            last_success_at: None,
            next_auto_at: None,
            visible_jobs: 0,
            auto: settings.sync_auto,
            error: self
                .inner
                .last_failure
                .lock()
                .ok()
                .and_then(|value| value.clone()),
        };
        let Ok(path) = self.library_path() else {
            return status;
        };
        let Ok(connection) = readonly_connection(&path) else {
            return status;
        };
        status.last_run = connection
            .query_row(
                "SELECT status, trigger, started_at, finished_at, added, updated, closed, sources_ok, sources_failed
                 FROM sync_runs WHERE status <> 'running' ORDER BY id DESC LIMIT 1",
                [],
                |row| {
                    Ok(LastRun {
                        status: row.get(0)?,
                        trigger: row.get(1)?,
                        started_at: row.get(2)?,
                        finished_at: row.get(3)?,
                        added: u64::try_from(row.get::<_, i64>(4)?).unwrap_or(0),
                        updated: u64::try_from(row.get::<_, i64>(5)?).unwrap_or(0),
                        closed: u64::try_from(row.get::<_, i64>(6)?).unwrap_or(0),
                        sources_ok: u32::try_from(row.get::<_, i64>(7)?).unwrap_or(0),
                        sources_failed: u32::try_from(row.get::<_, i64>(8)?).unwrap_or(0),
                    })
                },
            )
            .optional()
            .ok()
            .flatten();
        status.last_success_at = connection
            .query_row(
                "SELECT max(finished_at) FROM sync_runs WHERE sources_ok > 0 AND status IN ('completed', 'partial')",
                [],
                |row| row.get::<_, Option<String>>(0),
            )
            .ok()
            .flatten();
        status.visible_jobs = visible_job_count(&connection).unwrap_or(0);
        if settings.sync_auto && settings.onboarding_completed {
            // Include failed and interrupted runs: a provider outage must not
            // turn a 6-hour schedule into a request every scheduler tick.
            let last = connection
                .query_row(
                    "SELECT max(coalesce(finished_at, started_at)) FROM sync_runs",
                    [],
                    |row| row.get::<_, Option<String>>(0),
                )
                .ok()
                .flatten();
            if let Ok(Some(earliest)) = crate::sync::earliest_source(&connection) {
                status.next_auto_at = Some(crate::timeutil::unix_to_rfc3339(next_auto_sync(
                    last.as_deref().and_then(parse_iso8601),
                    settings.interval_minutes(),
                    now_unix().max(earliest),
                )));
            }
        }
        status
    }

    pub(crate) fn cancel_sync(&self) {
        self.inner.cancel.store(true, Ordering::Release);
    }

    fn claim(&self) -> bool {
        if self
            .inner
            .running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return false;
        }
        self.inner.cancel.store(false, Ordering::Release);
        if let Ok(mut progress) = self.inner.progress.lock() {
            *progress = Some(SyncProgress {
                current: None,
                done: 0,
                total: 0,
                counts: SyncCounts::default(),
            });
        }
        if let Ok(mut failure) = self.inner.last_failure.lock() {
            *failure = None;
        }
        true
    }

    async fn run_claimed(
        &self,
        trigger: &str,
        source_ids: Option<Vec<String>>,
    ) -> Result<SyncRunReport, IpcError> {
        let result = self.run_sync_inner(trigger, source_ids).await;
        if let Err(error) = &result {
            if let Ok(mut failure) = self.inner.last_failure.lock() {
                failure.get_or_insert_with(|| format!("{error:?}"));
            }
        }
        self.inner.running.store(false, Ordering::Release);
        if let Ok(mut progress) = self.inner.progress.lock() {
            *progress = None;
        }
        let _ = self.inner.app.emit("sync://finished", &self.status());
        result
    }

    /// Runs a sync to completion (used by the scheduler).
    pub(crate) async fn sync_now(&self, trigger: &str) -> Result<SyncRunReport, IpcError> {
        if !self.claim() {
            return Err(IpcError::CatalogBusy);
        }
        self.run_claimed(trigger, None).await
    }

    /// Starts a sync in the background; returns false when one is already running.
    pub(crate) fn start_sync(&self, trigger: &'static str) -> bool {
        if !self.claim() {
            return false;
        }
        let services = self.clone();
        tauri::async_runtime::spawn(async move {
            let _ = services.run_claimed(trigger, None).await;
        });
        true
    }

    pub(crate) fn start_selected_sync(&self, source_ids: Vec<String>) -> Result<bool, IpcError> {
        if source_ids.is_empty()
            || source_ids.len() > 128
            || source_ids.iter().any(|id| id.is_empty() || id.len() > 128)
        {
            return Err(IpcError::InvalidQuery);
        }
        let connection = readonly_connection(&self.library_path()?)?;
        let mut unique = std::collections::HashSet::new();
        for id in &source_ids {
            if !unique.insert(id)
                || !connection
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM sync_sources WHERE id = ?1 AND enabled = 1)",
                        [id],
                        |row| row.get::<_, bool>(0),
                    )
                    .map_err(|_| IpcError::Internal)?
            {
                return Err(IpcError::InvalidQuery);
            }
        }
        if !self.claim() {
            return Ok(false);
        }
        let services = self.clone();
        tauri::async_runtime::spawn(async move {
            let _ = services.run_claimed("manual", Some(source_ids)).await;
        });
        Ok(true)
    }

    async fn run_sync_inner(
        &self,
        trigger: &str,
        source_ids: Option<Vec<String>>,
    ) -> Result<SyncRunReport, IpcError> {
        let library = self.library_path()?;
        let fetcher = Arc::new(HttpFetcher::new().map_err(|_| IpcError::Internal)?);
        let services = self.clone();
        let progress = Arc::new(move |event: SyncProgress| {
            if let Ok(mut stored) = services.inner.progress.lock() {
                *stored = Some(event.clone());
            }
            let _ = services.inner.app.emit("sync://progress", &event);
        });
        let report = run_selected(
            library.clone(),
            fetcher,
            trigger,
            self.inner.cancel.clone(),
            progress,
            source_ids,
        )
        .await
        .map_err(|reason| {
            if let Ok(mut failure) = self.inner.last_failure.lock() {
                *failure = Some(reason);
            }
            IpcError::Internal
        })?;
        self.inner.catalog.set_visible_jobs(report.visible_jobs);
        let services = self.clone();
        let alerts = tauri::async_runtime::spawn_blocking(move || services.evaluate_alerts())
            .await
            .map_err(|_| IpcError::Internal)?
            .unwrap_or_else(|_| {
                if let Ok(mut failure) = self.inner.last_failure.lock() {
                    *failure = Some("alerts_failed".to_owned());
                }
                Vec::new()
            });
        let settings = load_settings(&self.inner.user);
        if settings.notify_new_matches && !alerts.is_empty() {
            let total = alerts.iter().map(|(_, count)| *count).sum::<usize>();
            let names = alerts
                .iter()
                .map(|(name, _)| name.as_str())
                .take(3)
                .collect::<Vec<_>>()
                .join(", ");
            self.notify(
                "GiveMeJob! — new matching jobs",
                &format!("{total} new: {names}"),
            );
        }
        let _ = self.inner.app.emit("library://changed", &report);
        Ok(report)
    }

    /// Records alerts for vacancies first seen since each saved search was last checked.
    pub(crate) fn evaluate_alerts(&self) -> Result<Vec<(String, usize)>, IpcError> {
        let user = self.inner.user.connection()?;
        let library = readonly_connection(&self.library_path()?)?;
        let results = evaluate_saved_searches(&user, &library)?;
        if !results.is_empty() {
            let _ = self
                .inner
                .app
                .emit("alerts://changed", workspace::unread_alert_count(&user)?);
        }
        Ok(results)
    }

    pub(crate) fn library_writable(&self) -> Result<rusqlite::Connection, IpcError> {
        open_writable(&self.library_path()?).map_err(|_| IpcError::OpenFailed)
    }

    pub(crate) fn sources(&self) -> Result<Vec<SourceInfo>, IpcError> {
        let connection = readonly_connection(&self.library_path()?)?;
        Self::source_info(&connection)
    }

    pub(crate) fn source_info(
        connection: &rusqlite::Connection,
    ) -> Result<Vec<SourceInfo>, IpcError> {
        let mut statement = connection
            .prepare(
                "SELECT source.id, source.kind, source.board, source.label, source.enabled, source.origin,
                        source.last_success_at, source.last_error, source.last_added, source.last_closed,
                        COALESCE(listings.active_jobs, 0), source.last_attempt_at,
                        COALESCE(listings.stale_jobs, 0), source.last_updated, m.last_fetched,
                        m.coverage, m.retry_after_at
                 FROM sync_sources AS source
                 LEFT JOIN source_metrics AS m ON m.source_id = source.id
                 LEFT JOIN (
                     SELECT board_key, sum(status = 'active') AS active_jobs, sum(status = 'stale') AS stale_jobs
                     FROM job_meta WHERE status <> 'closed' AND duplicate_of IS NULL GROUP BY board_key
                 ) AS listings ON listings.board_key = source.id
                 ORDER BY CASE source.origin WHEN 'builtin' THEN 0 WHEN 'user' THEN 1 ELSE 2 END, source.kind, source.label COLLATE NOCASE",
            )
            .map_err(|_| IpcError::Internal)?;
        let rows = statement
            .query_map([], |row| {
                let kind: String = row.get(1)?;
                let last_attempt_at: Option<String> = row.get(11)?;
                let retry_after: Option<String> = row.get(16)?;
                let eligible = crate::sync::eligible_at(
                    &kind,
                    last_attempt_at.as_deref(),
                    retry_after.as_deref(),
                );
                let active_jobs = u64::try_from(row.get::<_, i64>(10)?).unwrap_or(0);
                Ok(SourceInfo {
                    id: row.get(0)?,
                    kind,
                    board: row.get(2)?,
                    label: row.get(3)?,
                    enabled: row.get::<_, i64>(4)? == 1,
                    origin: row.get(5)?,
                    last_success_at: row.get(6)?,
                    last_error: row.get(7)?,
                    last_added: u64::try_from(row.get::<_, i64>(8)?).unwrap_or(0),
                    last_closed: u64::try_from(row.get::<_, i64>(9)?).unwrap_or(0),
                    open_jobs: active_jobs,
                    active_jobs,
                    last_attempt_at,
                    stale_jobs: u64::try_from(row.get::<_, i64>(12)?).unwrap_or(0),
                    last_updated: u64::try_from(row.get::<_, i64>(13)?).unwrap_or(0),
                    last_fetched: row
                        .get::<_, Option<i64>>(14)?
                        .and_then(|n| u64::try_from(n).ok()),
                    coverage: row.get(15)?,
                    next_eligible_at: (eligible > now_unix())
                        .then(|| crate::timeutil::unix_to_rfc3339(eligible)),
                })
            })
            .map_err(|_| IpcError::Internal)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| IpcError::Internal)?;
        Ok(rows)
    }

    pub(crate) fn set_source_enabled(&self, ids: &[String], enabled: bool) -> Result<(), IpcError> {
        let mut connection = self.library_writable()?;
        let transaction = connection.transaction().map_err(|_| IpcError::Internal)?;
        for id in ids {
            transaction
                .execute(
                    "UPDATE sync_sources SET enabled = ?1 WHERE id = ?2",
                    params![i64::from(enabled), id],
                )
                .map_err(|_| IpcError::Internal)?;
        }
        transaction.commit().map_err(|_| IpcError::Internal)
    }

    pub(crate) fn remove_user_source(&self, id: &str) -> Result<(), IpcError> {
        let connection = self.library_writable()?;
        let removed = connection
            .execute(
                "DELETE FROM sync_sources WHERE id = ?1 AND origin = 'user'",
                [id],
            )
            .map_err(|_| IpcError::Internal)?;
        if removed == 0 {
            return Err(IpcError::NotFound);
        }
        connection
            .execute(
                "UPDATE job_meta SET status = 'closed', closed_at = ?1 WHERE board_key = ?2 AND status <> 'closed'",
                params![now_rfc3339(), id],
            )
            .map_err(|_| IpcError::Internal)?;
        Ok(())
    }

    /// Validates a careers URL against the live API and starts tracking the board.
    pub(crate) async fn add_board(&self, url: &str) -> Result<SourceInfo, IpcError> {
        use crate::sync::{
            http::Fetcher,
            sources::{ashby_url, detect_board, greenhouse_list_url, lever_url, SourceKind},
        };
        let (kind, board) = detect_board(url).ok_or(IpcError::InvalidQuery)?;
        let fetcher = HttpFetcher::new().map_err(|_| IpcError::Internal)?;
        let (probe, label) = match kind {
            SourceKind::Greenhouse => {
                let info = fetcher
                    .get_json(&format!(
                        "https://boards-api.greenhouse.io/v1/boards/{board}"
                    ))
                    .await
                    .map_err(|_| IpcError::NotFound)?;
                let label = info
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or(&board)
                    .to_owned();
                (greenhouse_list_url(&board, false), label)
            }
            SourceKind::Lever => (lever_url(&board), title_case(&board)),
            SourceKind::Ashby => (ashby_url(&board), title_case(&board)),
            _ => return Err(IpcError::InvalidQuery),
        };
        let listing = fetcher
            .get_json(&probe)
            .await
            .map_err(|_| IpcError::NotFound)?;
        let valid = match kind {
            SourceKind::Lever => listing.is_array(),
            _ => listing.get("jobs").is_some_and(|jobs| jobs.is_array()),
        };
        if !valid {
            return Err(IpcError::NotFound);
        }
        let id = format!("{}:{board}", kind.as_str());
        let connection = self.library_writable()?;
        connection
            .execute(
                "INSERT INTO sync_sources(id, kind, board, label, origin, added_at, enabled) VALUES (?1, ?2, ?3, ?4, 'user', ?5, 1)
                 ON CONFLICT(id) DO UPDATE SET enabled = 1",
                params![id, kind.as_str(), board, label, now_rfc3339()],
            )
            .map_err(|_| IpcError::Internal)?;
        drop(connection);
        self.sources()?
            .into_iter()
            .find(|source| source.id == id)
            .ok_or(IpcError::Internal)
    }
}

fn next_auto_sync(last_attempt: Option<i64>, minutes: u32, now: i64) -> i64 {
    let due = last_attempt
        .map(|at| at + i64::from(minutes.max(15)) * 60)
        .unwrap_or(now)
        .max(now);
    // Jobicy explicitly requests that automated passes avoid minute 00.
    if due.rem_euclid(3600) < 60 {
        due + 60
    } else {
        due
    }
}

pub(crate) fn evaluate_saved_searches(
    user: &rusqlite::Connection,
    library: &rusqlite::Connection,
) -> Result<Vec<(String, usize)>, IpcError> {
    let checked_at = now_rfc3339();
    let mut results = Vec::new();
    let snapshot = library
        .unchecked_transaction()
        .map_err(|_| IpcError::OpenFailed)?;
    for saved in workspace::list_saved_searches(user)?
        .into_iter()
        .filter(|s| s.notify)
    {
        // Timestamps have second precision. Overlap one second; a unique
        // (saved_search_id, job_id) key makes the overlap idempotent.
        let cutoff = parse_iso8601(&saved.last_checked_at)
            .map(|at| crate::timeutil::unix_to_rfc3339(at - 1))
            .ok_or(IpcError::UserDataUnavailable)?;
        let mut query = SearchQuery {
            first_seen_after: Some(cutoff),
            freshness: crate::search::dto::Freshness::Active,
            cursor: None,
            limit: 50,
            ..saved.query
        };
        let mut ids = Vec::new();
        loop {
            let page = search_catalog(&snapshot, &query, crate::library::LIBRARY_CATALOG_VERSION)?;
            for item in page.items {
                ids.push(item.id.as_i64()?);
            }
            let Some(next) = page.next_cursor else { break };
            if query.cursor.as_ref() == Some(&next) {
                return Err(IpcError::Internal);
            }
            query.cursor = Some(next);
        }
        // Advance the watermark only after every page is available.
        let tx = user
            .unchecked_transaction()
            .map_err(|_| IpcError::UserDataUnavailable)?;
        let inserted = workspace::record_alerts(&tx, &saved.id, &ids, &checked_at)?;
        tx.commit().map_err(|_| IpcError::UserDataUnavailable)?;
        if inserted > 0 {
            results.push((saved.name, inserted));
        }
    }
    Ok(results)
}

fn title_case(value: &str) -> String {
    value
        .split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SourceInfo {
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) board: Option<String>,
    pub(crate) label: String,
    pub(crate) enabled: bool,
    pub(crate) origin: String,
    pub(crate) last_attempt_at: Option<String>,
    pub(crate) last_success_at: Option<String>,
    pub(crate) last_error: Option<String>,
    pub(crate) last_added: u64,
    pub(crate) last_closed: u64,
    pub(crate) open_jobs: u64,
    pub(crate) active_jobs: u64,
    pub(crate) stale_jobs: u64,
    pub(crate) last_updated: u64,
    pub(crate) last_fetched: Option<u64>,
    pub(crate) next_eligible_at: Option<String>,
    pub(crate) coverage: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::{load_settings, save_settings, AppSettings};
    use crate::user::UserStore;

    #[test]
    fn schedule_respects_failed_attempt_and_avoids_minute_zero() {
        assert_eq!(super::next_auto_sync(Some(75), 6 * 60, 135), 75 + 21600);
        assert_eq!(super::next_auto_sync(None, 6 * 60, 3600), 3660);
        assert_eq!(super::next_auto_sync(Some(0), 3 * 60, 10800), 10860);
        assert_eq!(super::next_auto_sync(Some(0), 3 * 60, 11000), 11000);
    }

    #[test]
    fn short_intervals_are_opt_in_and_respect_each_feeds_later_eligibility() {
        let legacy: AppSettings =
            serde_json::from_value(serde_json::json!({"syncAuto":false, "syncIntervalHours":12}))
                .unwrap();
        assert_eq!(legacy.interval_minutes(), 720);
        assert!(!legacy.sync_auto);
        assert!(legacy.validate().is_ok());
        for minutes in [15, 30] {
            let fast = AppSettings {
                sync_interval_minutes: Some(minutes),
                ..legacy.clone()
            };
            assert_eq!(fast.interval_minutes(), minutes);
            assert!(fast.validate().is_ok());
            assert!(!fast.sync_auto);
            assert_eq!(
                super::next_auto_sync(Some(100), minutes, 200),
                100 + i64::from(minutes) * 60
            );
            // The provider next-eligible timestamp is never shortened.
            assert_eq!(super::next_auto_sync(Some(100), minutes, 3700), 3700);
        }
        let hourly = AppSettings {
            sync_interval_hours: 1,
            ..legacy.clone()
        };
        assert!(hourly.validate().is_ok());
        assert_eq!(hourly.interval_minutes(), 60);
        for invalid in [0, 1, 5, 29, 60, u32::MAX] {
            assert!(AppSettings {
                sync_interval_minutes: Some(invalid),
                ..legacy.clone()
            }
            .validate()
            .is_err());
        }
        let directory = tempfile::tempdir().unwrap();
        let store = UserStore::for_test(directory.path().join("user.sqlite"));
        let fast = AppSettings {
            sync_interval_minutes: Some(15),
            ..legacy
        };
        save_settings(&store, &fast).unwrap();
        assert_eq!(load_settings(&store), fast);
        save_settings(&store, &hourly).unwrap();
        assert_eq!(load_settings(&store).interval_minutes(), 60);
    }

    #[test]
    fn settings_default_to_privacy_preserving_values_and_round_trip() {
        let directory = tempfile::tempdir().expect("temp");
        let store = UserStore::for_test(directory.path().join("user.sqlite"));
        let defaults = load_settings(&store);
        assert!(!defaults.sync_auto, "no network until the user opts in");
        assert!(!defaults.check_updates);
        let mut settings = AppSettings {
            sync_auto: true,
            sync_interval_hours: 12,
            ..defaults
        };
        settings.onboarding_completed = true;
        save_settings(&store, &settings).expect("save");
        assert_eq!(load_settings(&store), settings);
        assert!(save_settings(
            &store,
            &AppSettings {
                sync_interval_hours: 5,
                ..settings
            }
        )
        .is_err());
    }
}
