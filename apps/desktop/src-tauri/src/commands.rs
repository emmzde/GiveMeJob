//! IPC commands added in v2: workspace, sync, resume, insights, Emmy Studio,
//! backups and updates. Every request is parsed into a typed struct with
//! `deny_unknown_fields`, and database work runs on blocking threads.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;

use crate::{
    backup::{self, BackupFile, BackupManifest},
    catalog::{readonly_connection, CatalogManager},
    documents::{self, DocumentKind, DocumentSummary, EmmyDocument, ResumeSummary},
    emmy::{
        contracts::LlmError,
        studio::{
            self, analyze_resume, AnswerFeedback, CareerOutlook, CoverLetter, InterviewQuestion,
            Language, LetterTone, Provenance, ResumeAnalysis, ResumeReview, TailoredResume,
        },
    },
    insights::{self, CareerReport, MarketFilter, MarketOverview, Recommendation, SkillGapReport},
    ipc::IpcError,
    match_score::{compute_match, MatchBreakdown},
    resume::{extract_text, parse_resume, StoredResume, MAX_RESUME_BYTES},
    search::{
        dto::{JobDetail, JobId, JobSummary},
        get_job_detail,
    },
    services::{read_settings, save_settings, AppSettings, Services, SourceInfo, SyncStatus},
    timeutil::{now_rfc3339, now_unix},
    updates::UpdateInfo,
    user::{UserProfile, UserStore},
    workspace::{
        self, Application, ApplicationDetail, ApplicationStats, CreateApplicationInput, Interview,
        InterviewInput, JobSnapshot, Note, Reminder, ReminderInput, SavedSearch, SavedSearchInput,
        Stage, UpdateApplicationInput,
    },
    EmmyRouterState,
};

fn parse<T: DeserializeOwned>(value: Value) -> Result<T, IpcError> {
    serde_json::from_value(value).map_err(|_| IpcError::InvalidQuery)
}

fn parse_llm<T: DeserializeOwned>(value: Value) -> Result<T, LlmError> {
    serde_json::from_value(value).map_err(|_| LlmError::InvalidRequest)
}

async fn blocking<T, F>(operation: F) -> Result<T, IpcError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, IpcError> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(operation)
        .await
        .map_err(|_| IpcError::Internal)?
}

/// Runs `operation` with a user database connection on a blocking thread.
async fn with_user<T, F>(store: &UserStore, operation: F) -> Result<T, IpcError>
where
    T: Send + 'static,
    F: FnOnce(&rusqlite::Connection) -> Result<T, IpcError> + Send + 'static,
{
    let store = store.clone();
    blocking(move || {
        let connection = store.connection()?;
        operation(&connection)
    })
    .await
}

fn library_connection(catalog: &CatalogManager) -> Result<rusqlite::Connection, IpcError> {
    readonly_connection(&catalog.available_catalog()?.path)
}

fn job_id_i64(id: &JobId) -> Result<i64, IpcError> {
    id.as_i64()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IdRequest {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct JobRequest {
    job_id: JobId,
}

// ---------------------------------------------------------------- settings

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppInfo {
    version: &'static str,
    data_dir: Option<String>,
    user_db_bytes: u64,
    library_bytes: u64,
    backups_dir: Option<String>,
}

fn file_size(path: &Path) -> u64 {
    let wal = PathBuf::from(format!("{}-wal", path.display()));
    std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
        + std::fs::metadata(wal).map(|meta| meta.len()).unwrap_or(0)
}

#[tauri::command]
pub(crate) async fn app_settings(user: State<'_, UserStore>) -> Result<AppSettings, IpcError> {
    let store = user.inner().clone();
    blocking(move || read_settings(&store)).await
}

#[tauri::command]
pub(crate) async fn save_app_settings(
    request: Value,
    user: State<'_, UserStore>,
    services: State<'_, Services>,
    catalog: State<'_, CatalogManager>,
) -> Result<AppSettings, IpcError> {
    let settings: AppSettings = parse(request)?;
    let store = user.inner().clone();
    let (saved, first_sync) = blocking(move || {
        let old = read_settings(&store)?;
        let first_sync =
            !old.onboarding_completed && settings.onboarding_completed && settings.sync_auto;
        save_settings(&store, &settings).map(|saved| (saved, first_sync))
    })
    .await?;
    // Trigger only after consent has been saved. A still-building catalog is
    // picked up by the normal scheduler when it becomes available.
    if first_sync && catalog.available_catalog().is_ok() {
        services.start_sync("auto");
    }
    Ok(saved)
}

#[tauri::command]
pub(crate) fn app_info(
    user: State<'_, UserStore>,
    catalog: State<'_, CatalogManager>,
    services: State<'_, Services>,
) -> AppInfo {
    let user_db = user.path().map(Path::to_path_buf);
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        data_dir: user_db
            .as_deref()
            .and_then(Path::parent)
            .map(|path| path.display().to_string()),
        user_db_bytes: user_db.as_deref().map(file_size).unwrap_or(0),
        library_bytes: catalog
            .available_catalog()
            .map(|handle| file_size(&handle.path))
            .unwrap_or(0),
        backups_dir: services
            .backups_dir()
            .map(|path| path.display().to_string()),
    }
}

#[tauri::command]
pub(crate) fn open_data_folder(user: State<'_, UserStore>) -> Result<(), IpcError> {
    let directory = user
        .path()
        .and_then(Path::parent)
        .ok_or(IpcError::UserDataUnavailable)?;
    tauri_plugin_opener::open_path(directory, None::<&str>).map_err(|_| IpcError::OpenFailed)
}

// ---------------------------------------------------------------- sync

#[tauri::command]
pub(crate) fn sync_status(services: State<'_, Services>) -> SyncStatus {
    services.status()
}

#[tauri::command]
pub(crate) fn sync_start(
    services: State<'_, Services>,
    source_ids: Option<Vec<String>>,
) -> Result<SyncStatus, IpcError> {
    if let Some(ids) = source_ids {
        services.start_selected_sync(ids)?;
    } else {
        services.start_sync("manual");
    }
    Ok(services.status())
}

#[tauri::command]
pub(crate) fn sync_cancel(services: State<'_, Services>) {
    services.cancel_sync();
}

#[tauri::command]
pub(crate) async fn list_sources(
    services: State<'_, Services>,
) -> Result<Vec<SourceInfo>, IpcError> {
    let services = services.inner().clone();
    blocking(move || services.sources()).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SourcesEnabledRequest {
    ids: Vec<String>,
    enabled: bool,
}

#[tauri::command]
pub(crate) async fn set_sources_enabled(
    request: Value,
    services: State<'_, Services>,
) -> Result<Vec<SourceInfo>, IpcError> {
    let request: SourcesEnabledRequest = parse(request)?;
    if request.ids.is_empty() || request.ids.len() > 500 {
        return Err(IpcError::InvalidQuery);
    }
    let services = services.inner().clone();
    blocking(move || {
        services.set_source_enabled(&request.ids, request.enabled)?;
        services.sources()
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AddSourceRequest {
    url: String,
}

#[tauri::command]
pub(crate) async fn add_source(
    request: Value,
    services: State<'_, Services>,
) -> Result<SourceInfo, IpcError> {
    let request: AddSourceRequest = parse(request)?;
    if request.url.len() > 500 {
        return Err(IpcError::InvalidQuery);
    }
    services.inner().clone().add_board(request.url.trim()).await
}

#[tauri::command]
pub(crate) async fn remove_source(
    request: Value,
    services: State<'_, Services>,
) -> Result<(), IpcError> {
    let request: IdRequest = parse(request)?;
    let services = services.inner().clone();
    blocking(move || services.remove_user_source(&request.id)).await
}

// ---------------------------------------------------------------- applications

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ListApplicationsRequest {
    #[serde(default)]
    include_archived: bool,
}

#[tauri::command]
pub(crate) async fn list_applications(
    request: Option<Value>,
    user: State<'_, UserStore>,
) -> Result<Vec<Application>, IpcError> {
    let request: ListApplicationsRequest = request.map(parse).transpose()?.unwrap_or_default();
    with_user(user.inner(), move |connection| {
        workspace::list_applications(connection, request.include_archived)
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TrackJobRequest {
    job_id: JobId,
    #[serde(default)]
    stage: Option<Stage>,
}

/// Adds a vacancy to the board (or moves its existing card to `stage`).
#[tauri::command]
pub(crate) async fn track_job(
    request: Value,
    catalog: State<'_, CatalogManager>,
    user: State<'_, UserStore>,
) -> Result<Application, IpcError> {
    let request: TrackJobRequest = parse(request)?;
    let catalog = catalog.inner().clone();
    let store = user.inner().clone();
    blocking(move || {
        let job_id = job_id_i64(&request.job_id)?;
        let connection = store.connection()?;
        if let Some(existing) = workspace::application_for_job(&connection, job_id)? {
            return match request.stage {
                Some(stage) if stage != existing.stage => workspace::update_application(
                    &connection,
                    &UpdateApplicationInput {
                        id: existing.id,
                        stage: Some(stage),
                        ..UpdateApplicationInput::default()
                    },
                ),
                _ => Ok(existing),
            };
        }
        let library = library_connection(&catalog)?;
        let detail = get_job_detail(&library, &request.job_id)?;
        workspace::create_application(
            &connection,
            Some(job_id),
            &JobSnapshot::from(&detail),
            request.stage.unwrap_or(Stage::Saved),
        )
    })
    .await
}

#[tauri::command]
pub(crate) async fn create_application(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<Application, IpcError> {
    let input: CreateApplicationInput = parse(request)?;
    with_user(user.inner(), move |connection| {
        workspace::create_manual_application(connection, &input)
    })
    .await
}

#[tauri::command]
pub(crate) async fn update_application(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<Application, IpcError> {
    let input: UpdateApplicationInput = parse(request)?;
    with_user(user.inner(), move |connection| {
        workspace::update_application(connection, &input)
    })
    .await
}

#[tauri::command]
pub(crate) async fn delete_application(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<(), IpcError> {
    let request: IdRequest = parse(request)?;
    with_user(user.inner(), move |connection| {
        workspace::delete_application(connection, &request.id)
    })
    .await
}

#[tauri::command]
pub(crate) async fn application_detail(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<ApplicationDetail, IpcError> {
    let request: IdRequest = parse(request)?;
    with_user(user.inner(), move |connection| {
        workspace::application_detail(connection, &request.id)
    })
    .await
}

#[tauri::command]
pub(crate) async fn application_for_job(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<Option<Application>, IpcError> {
    let request: JobRequest = parse(request)?;
    let job_id = job_id_i64(&request.job_id)?;
    with_user(user.inner(), move |connection| {
        workspace::application_for_job(connection, job_id)
    })
    .await
}

#[tauri::command]
pub(crate) async fn application_stats(
    user: State<'_, UserStore>,
) -> Result<ApplicationStats, IpcError> {
    with_user(user.inner(), |connection| {
        workspace::application_stats(connection, now_unix())
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NoteRequest {
    application_id: String,
    body: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NoteUpdateRequest {
    id: String,
    body: String,
}

#[tauri::command]
pub(crate) async fn add_note(request: Value, user: State<'_, UserStore>) -> Result<Note, IpcError> {
    let request: NoteRequest = parse(request)?;
    with_user(user.inner(), move |connection| {
        workspace::add_note(connection, &request.application_id, &request.body)
    })
    .await
}

#[tauri::command]
pub(crate) async fn update_note(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<(), IpcError> {
    let request: NoteUpdateRequest = parse(request)?;
    with_user(user.inner(), move |connection| {
        workspace::update_note(connection, &request.id, &request.body)
    })
    .await
}

#[tauri::command]
pub(crate) async fn delete_note(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<(), IpcError> {
    let request: IdRequest = parse(request)?;
    with_user(user.inner(), move |connection| {
        workspace::delete_note(connection, &request.id)
    })
    .await
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ListRemindersRequest {
    #[serde(default)]
    include_done: bool,
}

#[tauri::command]
pub(crate) async fn list_reminders(
    request: Option<Value>,
    user: State<'_, UserStore>,
) -> Result<Vec<Reminder>, IpcError> {
    let request: ListRemindersRequest = request.map(parse).transpose()?.unwrap_or_default();
    with_user(user.inner(), move |connection| {
        workspace::list_reminders(connection, None, request.include_done)
    })
    .await
}

#[tauri::command]
pub(crate) async fn add_reminder(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<Reminder, IpcError> {
    let input: ReminderInput = parse(request)?;
    with_user(user.inner(), move |connection| {
        workspace::add_reminder(connection, &input)
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReminderDoneRequest {
    id: String,
    done: bool,
}

#[tauri::command]
pub(crate) async fn set_reminder_done(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<(), IpcError> {
    let request: ReminderDoneRequest = parse(request)?;
    with_user(user.inner(), move |connection| {
        workspace::set_reminder_done(connection, &request.id, request.done)
    })
    .await
}

#[tauri::command]
pub(crate) async fn delete_reminder(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<(), IpcError> {
    let request: IdRequest = parse(request)?;
    with_user(user.inner(), move |connection| {
        workspace::delete_reminder(connection, &request.id)
    })
    .await
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ListInterviewsRequest {
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
}

#[tauri::command]
pub(crate) async fn list_interviews(
    request: Option<Value>,
    user: State<'_, UserStore>,
) -> Result<Vec<Interview>, IpcError> {
    let request: ListInterviewsRequest = request.map(parse).transpose()?.unwrap_or_default();
    with_user(user.inner(), move |connection| {
        workspace::list_interviews(
            connection,
            request.from.as_deref(),
            request.to.as_deref(),
            None,
        )
    })
    .await
}

#[tauri::command]
pub(crate) async fn save_interview(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<Interview, IpcError> {
    let input: InterviewInput = parse(request)?;
    with_user(user.inner(), move |connection| {
        workspace::save_interview(connection, &input)
    })
    .await
}

#[tauri::command]
pub(crate) async fn delete_interview(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<(), IpcError> {
    let request: IdRequest = parse(request)?;
    with_user(user.inner(), move |connection| {
        workspace::delete_interview(connection, &request.id)
    })
    .await
}

async fn pick_save_path(
    app: &AppHandle,
    file_name: String,
    filter: &str,
    extension: &'static str,
) -> Option<PathBuf> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let mut builder = app
        .dialog()
        .file()
        .add_filter(filter, &[extension])
        .set_file_name(file_name);
    if let Some(window) = app.get_webview_window("main") {
        builder = builder.set_parent(&window);
    }
    builder.save_file(move |path| {
        let _ = sender.send(path);
    });
    let path = receiver.await.ok().flatten()?.into_path().ok()?;
    Some(if path.extension().is_some() {
        path
    } else {
        path.with_extension(extension)
    })
}

async fn pick_open_path(
    app: &AppHandle,
    filter: &str,
    extensions: &'static [&'static str],
) -> Option<PathBuf> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let mut builder = app.dialog().file().add_filter(filter, extensions);
    if let Some(window) = app.get_webview_window("main") {
        builder = builder.set_parent(&window);
    }
    builder.pick_file(move |path| {
        let _ = sender.send(path);
    });
    receiver.await.ok().flatten()?.into_path().ok()
}

fn today() -> String {
    now_rfc3339()[..10].to_owned()
}

/// Exports all interviews as an iCalendar file chosen by the user.
#[tauri::command]
pub(crate) async fn export_interviews_ics(
    app: AppHandle,
    user: State<'_, UserStore>,
) -> Result<Option<String>, IpcError> {
    let interviews = with_user(user.inner(), |connection| {
        workspace::list_interviews(connection, None, None, None)
    })
    .await?;
    let Some(path) = pick_save_path(
        &app,
        format!("givemejob-interviews-{}.ics", today()),
        "iCalendar",
        "ics",
    )
    .await
    else {
        return Ok(None);
    };
    let content = workspace::interviews_ics(&interviews);
    let target = path.clone();
    blocking(move || backup::write_export(&target, &content, "ics")).await?;
    Ok(Some(path.display().to_string()))
}

// ---------------------------------------------------------------- saved searches

#[tauri::command]
pub(crate) async fn list_saved_searches(
    user: State<'_, UserStore>,
) -> Result<Vec<SavedSearch>, IpcError> {
    with_user(user.inner(), workspace::list_saved_searches).await
}

#[tauri::command]
pub(crate) async fn save_saved_search(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<SavedSearch, IpcError> {
    let input: SavedSearchInput = parse(request)?;
    input.query.validate()?;
    with_user(user.inner(), move |connection| {
        workspace::save_saved_search(connection, &input)
    })
    .await
}

#[tauri::command]
pub(crate) async fn delete_saved_search(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<(), IpcError> {
    let request: IdRequest = parse(request)?;
    with_user(user.inner(), move |connection| {
        workspace::delete_saved_search(connection, &request.id)
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AlertsRequest {
    saved_search_id: String,
    #[serde(default)]
    unread_only: bool,
}

/// New vacancies recorded for a saved search, newest first.
#[tauri::command]
pub(crate) async fn saved_search_alerts(
    request: Value,
    catalog: State<'_, CatalogManager>,
    user: State<'_, UserStore>,
) -> Result<Vec<JobSummary>, IpcError> {
    let request: AlertsRequest = parse(request)?;
    let catalog = catalog.inner().clone();
    let store = user.inner().clone();
    blocking(move || {
        let ids = workspace::alert_job_ids(
            &store.connection()?,
            &request.saved_search_id,
            request.unread_only,
        )?;
        let library = library_connection(&catalog)?;
        Ok(ids
            .iter()
            .filter_map(|id| JobId::parse(id).ok())
            .filter_map(|id| get_job_detail(&library, &id).ok())
            .map(|detail| JobSummary::from(&detail))
            .collect())
    })
    .await
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MarkAlertsRequest {
    #[serde(default)]
    saved_search_id: Option<String>,
}

#[tauri::command]
pub(crate) async fn mark_alerts_read(
    request: Option<Value>,
    user: State<'_, UserStore>,
) -> Result<u32, IpcError> {
    let request: MarkAlertsRequest = request.map(parse).transpose()?.unwrap_or_default();
    with_user(user.inner(), move |connection| {
        workspace::mark_alerts_read(connection, request.saved_search_id.as_deref())?;
        workspace::unread_alert_count(connection)
    })
    .await
}

#[tauri::command]
pub(crate) async fn unread_alert_count(user: State<'_, UserStore>) -> Result<u32, IpcError> {
    with_user(user.inner(), workspace::unread_alert_count).await
}

#[tauri::command]
pub(crate) async fn check_saved_searches(services: State<'_, Services>) -> Result<u32, IpcError> {
    let services = services.inner().clone();
    blocking(move || {
        let found = services.evaluate_alerts()?;
        Ok(u32::try_from(found.iter().map(|(_, count)| *count).sum::<usize>()).unwrap_or(u32::MAX))
    })
    .await
}

// ---------------------------------------------------------------- resume

fn import_resume_at(store: &UserStore, path: &Path) -> Result<StoredResume, IpcError> {
    let (format, text) = extract_text(path)?;
    if text.trim().chars().count() < 40 {
        // Image-only PDFs and empty documents have no extractable text.
        return Err(IpcError::InvalidQuery);
    }
    let parsed = parse_resume(&text);
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("resume");
    documents::save_resume(&store.connection()?, file_name, format, &text, &parsed)
}

#[tauri::command]
pub(crate) async fn pick_resume(
    app: AppHandle,
    user: State<'_, UserStore>,
) -> Result<Option<StoredResume>, IpcError> {
    let Some(path) = pick_open_path(&app, "Resume", &["pdf", "docx", "txt", "md"]).await else {
        return Ok(None);
    };
    let store = user.inner().clone();
    blocking(move || import_resume_at(&store, &path).map(Some)).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ImportResumeRequest {
    path: String,
}

/// Imports a file dropped onto the window.
#[tauri::command]
pub(crate) async fn import_resume_file(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<StoredResume, IpcError> {
    let request: ImportResumeRequest = parse(request)?;
    let path = PathBuf::from(request.path);
    if !path.is_absolute()
        || std::fs::metadata(&path)
            .map(|meta| meta.len() > MAX_RESUME_BYTES)
            .unwrap_or(true)
    {
        return Err(IpcError::InvalidQuery);
    }
    let store = user.inner().clone();
    blocking(move || import_resume_at(&store, &path)).await
}

#[tauri::command]
pub(crate) async fn get_resume(
    user: State<'_, UserStore>,
) -> Result<Option<StoredResume>, IpcError> {
    with_user(user.inner(), documents::primary_resume).await
}

#[tauri::command]
pub(crate) async fn list_resumes(
    user: State<'_, UserStore>,
) -> Result<Vec<ResumeSummary>, IpcError> {
    with_user(user.inner(), documents::list_resumes).await
}

#[tauri::command]
pub(crate) async fn set_primary_resume(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<(), IpcError> {
    let request: IdRequest = parse(request)?;
    with_user(user.inner(), move |connection| {
        documents::set_primary_resume(connection, &request.id)
    })
    .await
}

#[tauri::command]
pub(crate) async fn delete_resume(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<(), IpcError> {
    let request: IdRequest = parse(request)?;
    with_user(user.inner(), move |connection| {
        documents::delete_resume(connection, &request.id)
    })
    .await
}

/// Offline quality checks for the primary resume; no AI provider required.
#[tauri::command]
pub(crate) async fn resume_analysis(
    user: State<'_, UserStore>,
) -> Result<Option<ResumeAnalysis>, IpcError> {
    with_user(user.inner(), |connection| {
        Ok(documents::primary_resume(connection)?
            .map(|resume| analyze_resume(&resume.text, &resume.parsed)))
    })
    .await
}

// ---------------------------------------------------------------- insights

#[tauri::command]
pub(crate) async fn market_overview(
    request: Value,
    catalog: State<'_, CatalogManager>,
) -> Result<MarketOverview, IpcError> {
    let filter: MarketFilter = parse(request)?;
    if filter.role.chars().count() > 120 || filter.skills.len() > 20 || filter.locations.len() > 20
    {
        return Err(IpcError::InvalidQuery);
    }
    let catalog = catalog.inner().clone();
    blocking(move || insights::market_overview(&library_connection(&catalog)?, &filter)).await
}

fn profile_or_none(store: &UserStore) -> Result<Option<UserProfile>, IpcError> {
    store.get_profile()
}

#[tauri::command]
pub(crate) async fn skill_gap(
    catalog: State<'_, CatalogManager>,
    user: State<'_, UserStore>,
) -> Result<Option<SkillGapReport>, IpcError> {
    let catalog = catalog.inner().clone();
    let store = user.inner().clone();
    blocking(move || {
        let Some(profile) = profile_or_none(&store)? else {
            return Ok(None);
        };
        insights::skill_gap(&library_connection(&catalog)?, &profile).map(Some)
    })
    .await
}

#[tauri::command]
pub(crate) async fn career_report(
    catalog: State<'_, CatalogManager>,
    user: State<'_, UserStore>,
) -> Result<Option<CareerReport>, IpcError> {
    let catalog = catalog.inner().clone();
    let store = user.inner().clone();
    blocking(move || {
        let Some(profile) = profile_or_none(&store)? else {
            return Ok(None);
        };
        insights::career_report(&library_connection(&catalog)?, &profile).map(Some)
    })
    .await
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RecommendationsRequest {
    #[serde(default)]
    limit: Option<u32>,
}

/// Best-matching open vacancies that are not on the board yet.
#[tauri::command]
pub(crate) async fn recommendations(
    request: Option<Value>,
    catalog: State<'_, CatalogManager>,
    user: State<'_, UserStore>,
) -> Result<Vec<Recommendation>, IpcError> {
    let request: RecommendationsRequest = request.map(parse).transpose()?.unwrap_or_default();
    let limit = usize::try_from(request.limit.unwrap_or(20).clamp(1, 50)).unwrap_or(20);
    let catalog = catalog.inner().clone();
    let store = user.inner().clone();
    blocking(move || {
        let Some(profile) = profile_or_none(&store)? else {
            return Ok(Vec::new());
        };
        let exclude = workspace::list_applications(&store.connection()?, true)?
            .into_iter()
            .filter_map(|application| application.job_id.and_then(|id| id.parse::<i64>().ok()))
            .collect::<HashSet<_>>();
        insights::recommendations(&library_connection(&catalog)?, &profile, limit, &exclude)
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CompareRequest {
    job_ids: Vec<JobId>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ComparedJob {
    job: JobDetail,
    breakdown: Option<MatchBreakdown>,
    application: Option<Application>,
}

/// Side-by-side data for two to four vacancies.
#[tauri::command]
pub(crate) async fn compare_jobs(
    request: Value,
    catalog: State<'_, CatalogManager>,
    user: State<'_, UserStore>,
) -> Result<Vec<ComparedJob>, IpcError> {
    let request: CompareRequest = parse(request)?;
    if !(2..=4).contains(&request.job_ids.len()) {
        return Err(IpcError::InvalidQuery);
    }
    let catalog = catalog.inner().clone();
    let store = user.inner().clone();
    blocking(move || {
        let library = library_connection(&catalog)?;
        let profile = store.get_profile()?;
        let connection = store.connection()?;
        request
            .job_ids
            .iter()
            .map(|id| {
                let job = get_job_detail(&library, id)?;
                let breakdown = profile
                    .as_ref()
                    .map(|profile| compute_match(profile, &job))
                    .transpose()?;
                let application = workspace::application_for_job(&connection, id.as_i64()?)?;
                Ok(ComparedJob {
                    job,
                    breakdown,
                    application,
                })
            })
            .collect()
    })
    .await
}

// ---------------------------------------------------------------- Emmy Studio

fn local(_: IpcError) -> LlmError {
    LlmError::Local
}

async fn studio_inputs(
    catalog: &CatalogManager,
    store: &UserStore,
    job_id: Option<JobId>,
) -> Result<
    (
        StoredResume,
        Option<UserProfile>,
        Option<JobDetail>,
        Option<MatchBreakdown>,
    ),
    LlmError,
> {
    let catalog = catalog.clone();
    let store = store.clone();
    blocking(move || {
        let resume = documents::primary_resume(&store.connection()?)?.ok_or(IpcError::NotFound)?;
        let profile = store.get_profile()?;
        let job = job_id
            .map(|id| get_job_detail(&library_connection(&catalog)?, &id))
            .transpose()?;
        let breakdown = match (&profile, &job) {
            (Some(profile), Some(job)) => Some(compute_match(profile, job)?),
            _ => None,
        };
        Ok((resume, profile, job, breakdown))
    })
    .await
    .map_err(|error| {
        if error == IpcError::NotFound {
            LlmError::InvalidRequest
        } else {
            LlmError::Local
        }
    })
}

async fn store_document(
    store: &UserStore,
    kind: DocumentKind,
    job_id: Option<&JobId>,
    title: String,
    content: Value,
) -> Result<DocumentSummary, LlmError> {
    let job_id = job_id.map(JobId::as_i64).transpose().map_err(local)?;
    with_user(store, move |connection| {
        documents::save_document(connection, kind, job_id, &title, &content)
    })
    .await
    .map_err(local)
}

fn router(state: &EmmyRouterState) -> Result<&crate::emmy::router::LlmRouter, LlmError> {
    state.router.as_ref().ok_or(LlmError::Unavailable)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StudioResult<T> {
    document: DocumentSummary,
    result: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LanguageRequest {
    language: Language,
}

#[tauri::command]
pub(crate) async fn studio_review_resume(
    request: Value,
    catalog: State<'_, CatalogManager>,
    user: State<'_, UserStore>,
    emmy: State<'_, EmmyRouterState>,
) -> Result<StudioResult<ResumeReview>, LlmError> {
    let request: LanguageRequest = parse_llm(request)?;
    let (resume, profile, _, _) = studio_inputs(catalog.inner(), user.inner(), None).await?;
    let roles = profile
        .map(|profile| profile.preferred_roles)
        .unwrap_or_default();
    let review = studio::review_resume(
        router(emmy.inner())?,
        request.language,
        &resume.text,
        &resume.parsed,
        &roles,
    )
    .await?;
    let title = format!("{} · {}", resume.file_name, today());
    let document = store_document(
        user.inner(),
        DocumentKind::ResumeReview,
        None,
        title,
        serde_json::to_value(&review).map_err(|_| LlmError::Local)?,
    )
    .await?;
    Ok(StudioResult {
        document,
        result: review,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct JobLanguageRequest {
    job_id: JobId,
    language: Language,
}

fn job_title(job: &JobDetail) -> String {
    format!("{} — {}", job.title, job.company)
}

#[tauri::command]
pub(crate) async fn studio_tailor_resume(
    request: Value,
    catalog: State<'_, CatalogManager>,
    user: State<'_, UserStore>,
    emmy: State<'_, EmmyRouterState>,
) -> Result<StudioResult<TailoredResume>, LlmError> {
    let request: JobLanguageRequest = parse_llm(request)?;
    let (resume, _, job, breakdown) =
        studio_inputs(catalog.inner(), user.inner(), Some(request.job_id.clone())).await?;
    let job = job.ok_or(LlmError::Local)?;
    let tailored = studio::tailor_resume(
        router(emmy.inner())?,
        request.language,
        &resume.text,
        &job,
        breakdown.as_ref(),
    )
    .await?;
    let document = store_document(
        user.inner(),
        DocumentKind::TailoredResume,
        Some(&request.job_id),
        job_title(&job),
        serde_json::to_value(&tailored).map_err(|_| LlmError::Local)?,
    )
    .await?;
    Ok(StudioResult {
        document,
        result: tailored,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CoverLetterRequest {
    job_id: JobId,
    language: Language,
    tone: LetterTone,
    #[serde(default)]
    note: String,
}

#[tauri::command]
pub(crate) async fn studio_cover_letter(
    request: Value,
    catalog: State<'_, CatalogManager>,
    user: State<'_, UserStore>,
    emmy: State<'_, EmmyRouterState>,
) -> Result<StudioResult<CoverLetter>, LlmError> {
    let request: CoverLetterRequest = parse_llm(request)?;
    if request.note.chars().count() > 1_000 {
        return Err(LlmError::InvalidRequest);
    }
    let (resume, profile, job, _) =
        studio_inputs(catalog.inner(), user.inner(), Some(request.job_id.clone())).await?;
    let job = job.ok_or(LlmError::Local)?;
    let letter = studio::cover_letter(
        router(emmy.inner())?,
        request.language,
        &resume.text,
        profile.as_ref(),
        &job,
        request.tone,
        &request.note,
    )
    .await?;
    let document = store_document(
        user.inner(),
        DocumentKind::CoverLetter,
        Some(&request.job_id),
        job_title(&job),
        serde_json::to_value(&letter).map_err(|_| LlmError::Local)?,
    )
    .await?;
    Ok(StudioResult {
        document,
        result: letter,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct InterviewStartRequest {
    job_id: JobId,
    language: Language,
    #[serde(default)]
    count: Option<u8>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct InterviewSessionContent {
    job_id: String,
    // Older sessions are still readable. Their local ID alone is not proof
    // of provenance: a restored library can reuse the same numeric ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_url: Option<String>,
    language: Language,
    questions: Vec<Value>,
    answers: Vec<Value>,
    provenance: Value,
}

impl InterviewSessionContent {
    fn check_origin(
        &self,
        document_job_id: Option<&str>,
        current_id: &str,
        source: &str,
        source_url: &str,
    ) -> Result<(), LlmError> {
        if document_job_id != Some(current_id)
            || self.job_id != current_id
            || self.source.as_deref() != Some(source)
            || source_url.trim().is_empty()
            || self.source_url.as_deref() != Some(source_url)
        {
            return Err(LlmError::SourceRestricted);
        }
        Ok(())
    }
}

#[test]
fn interview_origin_archives_legacy_sessions_and_rejects_reused_ids() {
    let legacy = json!({
        "jobId":"7", "language":"en", "questions":[],
        "answers":[{"answer":"my notes"}], "provenance":{}
    });
    let mut data: InterviewSessionContent = serde_json::from_value(legacy.clone()).unwrap();
    let url = "https://example.test/original";
    let denied = Err(LlmError::SourceRestricted);
    assert_eq!(data.check_origin(Some("7"), "7", "jobicy", url), denied);
    assert_eq!(serde_json::to_value(&data).unwrap(), legacy);
    data.source = Some("jobicy".into());
    data.source_url = Some(url.into());
    assert_eq!(data.check_origin(Some("7"), "7", "jobicy", url), Ok(()));
    assert_eq!(data.check_origin(Some("8"), "7", "jobicy", url), denied);
    assert_eq!(data.check_origin(Some("7"), "8", "jobicy", url), denied);
    assert_eq!(data.check_origin(Some("7"), "7", "jobtech", url), denied);
    assert_eq!(
        data.check_origin(Some("7"), "7", "jobicy", "https://example.test/another"),
        denied
    );
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InterviewSession {
    document: DocumentSummary,
    questions: Vec<InterviewQuestion>,
    provenance: Provenance,
}

#[tauri::command]
pub(crate) async fn studio_start_interview(
    request: Value,
    catalog: State<'_, CatalogManager>,
    user: State<'_, UserStore>,
    emmy: State<'_, EmmyRouterState>,
) -> Result<InterviewSession, LlmError> {
    let request: InterviewStartRequest = parse_llm(request)?;
    let (resume, _, job, _) =
        studio_inputs(catalog.inner(), user.inner(), Some(request.job_id.clone())).await?;
    let job = job.ok_or(LlmError::Local)?;
    let (questions, provenance) = studio::interview_questions(
        router(emmy.inner())?,
        request.language,
        &resume.text,
        &job,
        request.count.unwrap_or(6),
    )
    .await?;
    let content = InterviewSessionContent {
        job_id: request.job_id.as_str().to_owned(),
        source: Some(job.source.clone()),
        source_url: Some(job.source_url.clone()),
        language: request.language,
        questions: questions
            .iter()
            .filter_map(|question| serde_json::to_value(question).ok())
            .collect(),
        answers: Vec::new(),
        provenance: serde_json::to_value(&provenance).map_err(|_| LlmError::Local)?,
    };
    let document = store_document(
        user.inner(),
        DocumentKind::InterviewSession,
        Some(&request.job_id),
        job_title(&job),
        serde_json::to_value(&content).map_err(|_| LlmError::Local)?,
    )
    .await?;
    Ok(InterviewSession {
        document,
        questions,
        provenance,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AnswerRequest {
    document_id: String,
    question_id: String,
    answer: String,
}

/// Scores an answer in an interview session and appends it to the session.
#[tauri::command]
pub(crate) async fn studio_answer_question(
    request: Value,
    catalog: State<'_, CatalogManager>,
    user: State<'_, UserStore>,
    emmy: State<'_, EmmyRouterState>,
) -> Result<AnswerFeedback, LlmError> {
    let request: AnswerRequest = parse_llm(request)?;
    let answer = request.answer.trim().to_owned();
    if answer.chars().count() < 2 || answer.chars().count() > 6_000 {
        return Err(LlmError::InvalidRequest);
    }
    let document_id = request.document_id.clone();
    let document = with_user(user.inner(), move |connection| {
        documents::get_document(connection, &document_id)
    })
    .await
    .map_err(|_| LlmError::InvalidRequest)?;
    if document.summary.kind != DocumentKind::InterviewSession {
        return Err(LlmError::InvalidRequest);
    }
    let mut content: InterviewSessionContent =
        serde_json::from_value(document.content.clone()).map_err(|_| LlmError::Local)?;
    let question = content
        .questions
        .iter()
        .find(|question| {
            question.get("id").and_then(Value::as_str) == Some(request.question_id.as_str())
        })
        .and_then(|question| question.get("question").and_then(Value::as_str))
        .map(str::to_owned)
        .ok_or(LlmError::InvalidRequest)?;
    let job_id = JobId::parse(&content.job_id).map_err(|_| LlmError::Local)?;
    let catalog = catalog.inner().clone();
    let job = blocking(move || get_job_detail(&library_connection(&catalog)?, &job_id))
        .await
        .map_err(local)?;
    content.check_origin(
        document.summary.job_id.as_deref(),
        job.id.as_str(),
        &job.source,
        &job.source_url,
    )?;
    let feedback = studio::evaluate_answer(
        router(emmy.inner())?,
        content.language,
        &job,
        &question,
        &answer,
    )
    .await?;
    content.answers.retain(|entry| {
        entry.get("questionId").and_then(Value::as_str) != Some(request.question_id.as_str())
    });
    content.answers.push(json!({
        "questionId": request.question_id,
        "answer": answer,
        "feedback": feedback,
        "answeredAt": now_rfc3339(),
    }));
    let value = serde_json::to_value(&content).map_err(|_| LlmError::Local)?;
    with_user(user.inner(), move |connection| {
        documents::update_document_content(connection, &request.document_id, &value)
    })
    .await
    .map_err(local)?;
    Ok(feedback)
}

#[tauri::command]
pub(crate) async fn studio_career_outlook(
    request: Value,
    catalog: State<'_, CatalogManager>,
    user: State<'_, UserStore>,
    emmy: State<'_, EmmyRouterState>,
) -> Result<StudioResult<CareerOutlook>, LlmError> {
    let request: LanguageRequest = parse_llm(request)?;
    let catalog = catalog.inner().clone();
    let store = user.inner().clone();
    let (profile, report) = blocking(move || {
        let profile = store.get_profile()?.ok_or(IpcError::NotFound)?;
        let report = insights::career_report(&library_connection(&catalog)?, &profile)?;
        Ok((profile, report))
    })
    .await
    .map_err(|error| {
        if error == IpcError::NotFound {
            LlmError::InvalidRequest
        } else {
            LlmError::Local
        }
    })?;
    let outlook =
        studio::career_outlook(router(emmy.inner())?, request.language, &profile, &report).await?;
    let title = format!(
        "{} · {}",
        profile
            .preferred_roles
            .first()
            .cloned()
            .unwrap_or_else(|| "Career".to_owned()),
        today()
    );
    let document = store_document(
        user.inner(),
        DocumentKind::CareerOutlook,
        None,
        title,
        json!({ "outlook": outlook, "report": report }),
    )
    .await?;
    Ok(StudioResult {
        document,
        result: outlook,
    })
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DocumentsRequest {
    #[serde(default)]
    kind: Option<DocumentKind>,
}

#[tauri::command]
pub(crate) async fn list_documents(
    request: Option<Value>,
    user: State<'_, UserStore>,
) -> Result<Vec<DocumentSummary>, IpcError> {
    let request: DocumentsRequest = request.map(parse).transpose()?.unwrap_or_default();
    with_user(user.inner(), move |connection| {
        documents::list_documents(connection, request.kind)
    })
    .await
}

#[tauri::command]
pub(crate) async fn get_document(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<EmmyDocument, IpcError> {
    let request: IdRequest = parse(request)?;
    with_user(user.inner(), move |connection| {
        documents::get_document(connection, &request.id)
    })
    .await
}

#[tauri::command]
pub(crate) async fn delete_document(
    request: Value,
    user: State<'_, UserStore>,
) -> Result<(), IpcError> {
    let request: IdRequest = parse(request)?;
    with_user(user.inner(), move |connection| {
        documents::delete_document(connection, &request.id)
    })
    .await
}

// ---------------------------------------------------------------- data

fn user_db(store: &UserStore) -> Result<PathBuf, IpcError> {
    store
        .path()
        .map(Path::to_path_buf)
        .ok_or(IpcError::UserDataUnavailable)
}

#[tauri::command]
pub(crate) async fn create_backup(
    app: AppHandle,
    user: State<'_, UserStore>,
) -> Result<Option<BackupFile>, IpcError> {
    let source = user_db(user.inner())?;
    let Some(target) = pick_save_path(
        &app,
        format!("givemejob-{}.gmjbackup", today()),
        "GiveMeJob! backup",
        "gmjbackup",
    )
    .await
    else {
        return Ok(None);
    };
    blocking(move || backup::create_backup(&source, &target).map(Some)).await
}

#[tauri::command]
pub(crate) async fn list_backups(
    services: State<'_, Services>,
) -> Result<Vec<BackupFile>, IpcError> {
    let directory = services
        .backups_dir()
        .ok_or(IpcError::UserDataUnavailable)?;
    blocking(move || Ok(backup::list_backups(&directory))).await
}

/// Lets the user choose a backup file and returns what it contains.
#[tauri::command]
pub(crate) async fn pick_backup(app: AppHandle) -> Result<Option<BackupFile>, IpcError> {
    let Some(path) = pick_open_path(&app, "GiveMeJob! backup", &["gmjbackup"]).await else {
        return Ok(None);
    };
    blocking(move || backup::inspect_backup(&path).map(Some)).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RestoreRequest {
    path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ApprovedBackup {
    path: String,
    expected_sha256: String,
}

#[tauri::command]
pub(crate) async fn restore_backup(
    request: Value,
    user: State<'_, UserStore>,
    services: State<'_, Services>,
) -> Result<BackupManifest, IpcError> {
    let request: ApprovedBackup = parse(request)?;
    let path = PathBuf::from(request.path);
    if services.status().running {
        return Err(IpcError::CatalogBusy);
    }
    if !path.is_absolute()
        || !path
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case(backup::BACKUP_EXTENSION))
    {
        return Err(IpcError::InvalidQuery);
    }
    let target = user_db(user.inner())?;
    blocking(move || backup::restore_backup(&path, &target, &request.expected_sha256)).await
}

#[tauri::command]
pub(crate) fn reveal_backup(request: Value, services: State<'_, Services>) -> Result<(), IpcError> {
    let request: RestoreRequest = parse(request)?;
    let path = PathBuf::from(request.path);
    let directory = services
        .backups_dir()
        .ok_or(IpcError::UserDataUnavailable)?;
    if !path.starts_with(&directory) {
        return Err(IpcError::InvalidQuery);
    }
    tauri_plugin_opener::reveal_item_in_dir(path).map_err(|_| IpcError::OpenFailed)
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum ExportFormat {
    Json,
    Csv,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExportRequest {
    format: ExportFormat,
}

#[tauri::command]
pub(crate) async fn export_data(
    request: Value,
    app: AppHandle,
    user: State<'_, UserStore>,
) -> Result<Option<String>, IpcError> {
    let request: ExportRequest = parse(request)?;
    let (name, filter, extension) = match request.format {
        ExportFormat::Json => (format!("givemejob-export-{}.json", today()), "JSON", "json"),
        ExportFormat::Csv => (
            format!("givemejob-applications-{}.csv", today()),
            "CSV",
            "csv",
        ),
    };
    let store = user.inner().clone();
    let content = blocking(move || {
        let connection = store.connection()?;
        match request.format {
            ExportFormat::Json => serde_json::to_string_pretty(&backup::export_json(&connection)?)
                .map_err(|_| IpcError::Internal),
            ExportFormat::Csv => backup::export_applications_csv(&connection),
        }
    })
    .await?;
    let Some(path) = pick_save_path(&app, name, filter, extension).await else {
        return Ok(None);
    };
    let target = path.clone();
    blocking(move || backup::write_export(&target, &content, extension)).await?;
    Ok(Some(path.display().to_string()))
}

// ---------------------------------------------------------------- updates

#[tauri::command]
pub(crate) async fn check_for_updates(
    services: State<'_, Services>,
) -> Result<UpdateInfo, IpcError> {
    services.inner().clone().check_updates().await
}

#[tauri::command]
pub(crate) fn last_update_info(services: State<'_, Services>) -> Option<UpdateInfo> {
    services.last_update()
}

/// Opens the project's release page; only URLs of this repository are accepted.
#[tauri::command]
pub(crate) fn open_release_page(request: Value) -> Result<(), IpcError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Request {
        url: String,
    }
    let request: Request = parse(request)?;
    if !crate::updates::is_project_url(&request.url) {
        return Err(IpcError::InvalidQuery);
    }
    tauri_plugin_opener::open_url(request.url, None::<&str>).map_err(|_| IpcError::OpenFailed)
}
