//! Job-search workspace stored in `user.sqlite` (schema v2): applications on a
//! Kanban board, their history, notes, reminders and interviews, saved searches
//! with new-match alerts, imported resumes and Emmy documents.

use std::collections::BTreeMap;

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::{
    emmy::contracts::valid_local_id,
    ipc::IpcError,
    search::dto::{JobDetail, JobSummary, SearchQuery},
    timeutil::{now_rfc3339, parse_iso8601, unix_to_rfc3339, DAY_SECONDS},
};

pub(crate) const WORKSPACE_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS applications (
  id               TEXT PRIMARY KEY,
  job_id           INTEGER,
  title            TEXT NOT NULL,
  company          TEXT NOT NULL,
  location         TEXT NOT NULL DEFAULT '',
  source           TEXT,
  source_url       TEXT,
  salary_text      TEXT,
  stage            TEXT NOT NULL,
  position         REAL NOT NULL DEFAULT 0,
  archived         INTEGER NOT NULL DEFAULT 0,
  snapshot_pending INTEGER NOT NULL DEFAULT 0,
  created_at       TEXT NOT NULL,
  updated_at       TEXT NOT NULL,
  applied_at       TEXT,
  closed_reason    TEXT,
  CHECK (stage IN ('saved', 'applied', 'interview', 'offer', 'rejected')),
  CHECK (trim(title) <> ''),
  CHECK (trim(company) <> ''),
  CHECK (archived IN (0, 1))
) STRICT;
CREATE UNIQUE INDEX IF NOT EXISTS applications_job_idx ON applications (job_id) WHERE job_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS applications_stage_idx ON applications (archived, stage, position);

CREATE TABLE IF NOT EXISTS application_events (
  id             TEXT PRIMARY KEY,
  application_id TEXT NOT NULL REFERENCES applications(id) ON DELETE CASCADE,
  kind           TEXT NOT NULL,
  from_stage     TEXT,
  to_stage       TEXT,
  body           TEXT,
  at             TEXT NOT NULL,
  CHECK (kind IN ('created', 'stage', 'note', 'reminder', 'interview', 'edited'))
) STRICT;
CREATE INDEX IF NOT EXISTS application_events_idx ON application_events (application_id, at);

CREATE TABLE IF NOT EXISTS application_notes (
  id             TEXT PRIMARY KEY,
  application_id TEXT NOT NULL REFERENCES applications(id) ON DELETE CASCADE,
  body           TEXT NOT NULL,
  created_at     TEXT NOT NULL,
  updated_at     TEXT NOT NULL,
  CHECK (length(trim(body)) BETWEEN 1 AND 20000)
) STRICT;
CREATE INDEX IF NOT EXISTS application_notes_idx ON application_notes (application_id, created_at);

CREATE TABLE IF NOT EXISTS reminders (
  id             TEXT PRIMARY KEY,
  application_id TEXT REFERENCES applications(id) ON DELETE CASCADE,
  title          TEXT NOT NULL,
  due_at         TEXT NOT NULL,
  done_at        TEXT,
  notified_at    TEXT,
  created_at     TEXT NOT NULL,
  CHECK (length(trim(title)) BETWEEN 1 AND 300)
) STRICT;
CREATE INDEX IF NOT EXISTS reminders_due_idx ON reminders (done_at, due_at);

CREATE TABLE IF NOT EXISTS interviews (
  id               TEXT PRIMARY KEY,
  application_id   TEXT NOT NULL REFERENCES applications(id) ON DELETE CASCADE,
  kind             TEXT NOT NULL,
  starts_at        TEXT NOT NULL,
  duration_minutes INTEGER NOT NULL DEFAULT 60,
  location         TEXT,
  notes            TEXT,
  outcome          TEXT NOT NULL DEFAULT 'pending',
  created_at       TEXT NOT NULL,
  updated_at       TEXT NOT NULL,
  CHECK (kind IN ('screening', 'technical', 'onsite', 'final', 'other')),
  CHECK (outcome IN ('pending', 'passed', 'failed')),
  CHECK (duration_minutes BETWEEN 5 AND 600)
) STRICT;
CREATE INDEX IF NOT EXISTS interviews_start_idx ON interviews (starts_at);

CREATE TABLE IF NOT EXISTS saved_searches (
  id              TEXT PRIMARY KEY,
  name            TEXT NOT NULL,
  query_json      TEXT NOT NULL,
  notify          INTEGER NOT NULL DEFAULT 1,
  created_at      TEXT NOT NULL,
  last_checked_at TEXT NOT NULL,
  CHECK (json_valid(query_json)),
  CHECK (length(trim(name)) BETWEEN 1 AND 80)
) STRICT;

CREATE TABLE IF NOT EXISTS alerts (
  saved_search_id TEXT NOT NULL REFERENCES saved_searches(id) ON DELETE CASCADE,
  job_id          INTEGER NOT NULL,
  created_at      TEXT NOT NULL,
  read_at         TEXT,
  PRIMARY KEY (saved_search_id, job_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS alerts_unread_idx ON alerts (read_at, created_at);

CREATE TABLE IF NOT EXISTS resumes (
  id          TEXT PRIMARY KEY,
  file_name   TEXT NOT NULL,
  format      TEXT NOT NULL,
  imported_at TEXT NOT NULL,
  text        TEXT NOT NULL,
  parsed_json TEXT NOT NULL,
  is_primary  INTEGER NOT NULL DEFAULT 0,
  CHECK (json_valid(parsed_json)),
  CHECK (format IN ('pdf', 'docx', 'txt'))
) STRICT;

CREATE TABLE IF NOT EXISTS emmy_documents (
  id             TEXT PRIMARY KEY,
  kind           TEXT NOT NULL,
  job_id         INTEGER,
  title          TEXT NOT NULL,
  content_json   TEXT NOT NULL,
  created_at     TEXT NOT NULL,
  updated_at     TEXT NOT NULL,
  CHECK (json_valid(content_json)),
  CHECK (kind IN ('resume_review', 'tailored_resume', 'cover_letter', 'interview_session', 'career_outlook', 'learning_plan'))
) STRICT;
CREATE INDEX IF NOT EXISTS emmy_documents_idx ON emmy_documents (kind, updated_at DESC);
"#;

const MAX_TEXT: usize = 300;
const MAX_NOTE: usize = 20_000;

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stage {
    Saved,
    Applied,
    Interview,
    Offer,
    Rejected,
}

impl Stage {
    pub(crate) const ALL: [Self; 5] = [
        Self::Saved,
        Self::Applied,
        Self::Interview,
        Self::Offer,
        Self::Rejected,
    ];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Saved => "saved",
            Self::Applied => "applied",
            Self::Interview => "interview",
            Self::Offer => "offer",
            Self::Rejected => "rejected",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|stage| stage.as_str() == value)
    }

    fn rank(self) -> u8 {
        match self {
            Self::Saved => 0,
            Self::Applied => 1,
            Self::Interview => 2,
            Self::Offer => 3,
            Self::Rejected => 4,
        }
    }
}

/// Vacancy facts copied into an application so the board survives the vacancy
/// closing or the library being rebuilt.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct JobSnapshot {
    pub(crate) title: String,
    pub(crate) company: String,
    pub(crate) location: String,
    pub(crate) source: Option<String>,
    pub(crate) source_url: Option<String>,
    pub(crate) salary_text: Option<String>,
}

fn salary_text(
    min: Option<f64>,
    max: Option<f64>,
    currency: Option<&str>,
    period: Option<&str>,
) -> Option<String> {
    let format = |value: f64| {
        if value >= 1000.0 {
            format!("{:.0}k", value / 1000.0)
        } else {
            format!("{value:.0}")
        }
    };
    let range = match (min, max) {
        (Some(low), Some(high)) if (low - high).abs() > f64::EPSILON => {
            format!("{}–{}", format(low), format(high))
        }
        (Some(value), _) | (None, Some(value)) => format(value),
        (None, None) => return None,
    };
    Some(
        format!(
            "{range} {}{}",
            currency.unwrap_or(""),
            period.map(|value| format!("/{value}")).unwrap_or_default()
        )
        .trim()
        .to_owned(),
    )
}

impl From<&JobSummary> for JobSnapshot {
    fn from(job: &JobSummary) -> Self {
        Self {
            title: job.title.clone(),
            company: job.company.clone(),
            location: job.location_text.clone(),
            source: Some(job.attribution.clone()),
            source_url: None,
            salary_text: salary_text(
                job.salary_min,
                job.salary_max,
                job.salary_currency.as_deref(),
                job.salary_period.as_deref(),
            ),
        }
    }
}

impl From<&JobDetail> for JobSnapshot {
    fn from(job: &JobDetail) -> Self {
        Self {
            title: job.title.clone(),
            company: job.company.clone(),
            location: job.location_text.clone(),
            source: Some(job.attribution.clone()),
            source_url: Some(job.source_url.clone()),
            salary_text: salary_text(
                job.salary_min,
                job.salary_max,
                job.salary_currency.as_deref(),
                job.salary_period.as_deref(),
            ),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Application {
    pub(crate) id: String,
    pub(crate) job_id: Option<String>,
    pub(crate) title: String,
    pub(crate) company: String,
    pub(crate) location: String,
    pub(crate) source: Option<String>,
    pub(crate) source_url: Option<String>,
    pub(crate) salary_text: Option<String>,
    pub(crate) stage: Stage,
    pub(crate) position: f64,
    pub(crate) archived: bool,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
    pub(crate) applied_at: Option<String>,
    pub(crate) closed_reason: Option<String>,
    pub(crate) note_count: u32,
    pub(crate) next_reminder_at: Option<String>,
    pub(crate) next_interview_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ApplicationEvent {
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) from_stage: Option<Stage>,
    pub(crate) to_stage: Option<Stage>,
    pub(crate) body: Option<String>,
    pub(crate) at: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Note {
    pub(crate) id: String,
    pub(crate) body: String,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Reminder {
    pub(crate) id: String,
    pub(crate) application_id: Option<String>,
    pub(crate) application_label: Option<String>,
    pub(crate) title: String,
    pub(crate) due_at: String,
    pub(crate) done_at: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum InterviewKind {
    Screening,
    Technical,
    Onsite,
    Final,
    Other,
}

impl InterviewKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Screening => "screening",
            Self::Technical => "technical",
            Self::Onsite => "onsite",
            Self::Final => "final",
            Self::Other => "other",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        [
            Self::Screening,
            Self::Technical,
            Self::Onsite,
            Self::Final,
            Self::Other,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == value)
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum InterviewOutcome {
    Pending,
    Passed,
    Failed,
}

impl InterviewOutcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Passed => "passed",
            Self::Failed => "failed",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        [Self::Pending, Self::Passed, Self::Failed]
            .into_iter()
            .find(|outcome| outcome.as_str() == value)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Interview {
    pub(crate) id: String,
    pub(crate) application_id: String,
    pub(crate) application_label: String,
    pub(crate) kind: InterviewKind,
    pub(crate) starts_at: String,
    pub(crate) duration_minutes: u32,
    pub(crate) location: Option<String>,
    pub(crate) notes: Option<String>,
    pub(crate) outcome: InterviewOutcome,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApplicationDetail {
    pub(crate) application: Application,
    pub(crate) notes: Vec<Note>,
    pub(crate) events: Vec<ApplicationEvent>,
    pub(crate) reminders: Vec<Reminder>,
    pub(crate) interviews: Vec<Interview>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CreateApplicationInput {
    pub(crate) job_id: Option<String>,
    pub(crate) title: String,
    pub(crate) company: String,
    #[serde(default)]
    pub(crate) location: String,
    #[serde(default)]
    pub(crate) source_url: Option<String>,
    #[serde(default)]
    pub(crate) stage: Option<Stage>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct UpdateApplicationInput {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) stage: Option<Stage>,
    #[serde(default)]
    pub(crate) position: Option<f64>,
    #[serde(default)]
    pub(crate) archived: Option<bool>,
    #[serde(default)]
    pub(crate) title: Option<String>,
    #[serde(default)]
    pub(crate) company: Option<String>,
    #[serde(default)]
    pub(crate) location: Option<String>,
    #[serde(default)]
    pub(crate) salary_text: Option<String>,
    #[serde(default)]
    pub(crate) closed_reason: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct InterviewInput {
    #[serde(default)]
    pub(crate) id: Option<String>,
    pub(crate) application_id: String,
    pub(crate) kind: InterviewKind,
    pub(crate) starts_at: String,
    pub(crate) duration_minutes: u32,
    #[serde(default)]
    pub(crate) location: Option<String>,
    #[serde(default)]
    pub(crate) notes: Option<String>,
    #[serde(default)]
    pub(crate) outcome: Option<InterviewOutcome>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ReminderInput {
    #[serde(default)]
    pub(crate) application_id: Option<String>,
    pub(crate) title: String,
    pub(crate) due_at: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SavedSearch {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) query: SearchQuery,
    pub(crate) notify: bool,
    pub(crate) created_at: String,
    pub(crate) last_checked_at: String,
    pub(crate) unread: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SavedSearchInput {
    #[serde(default)]
    pub(crate) id: Option<String>,
    pub(crate) name: String,
    pub(crate) query: SearchQuery,
    pub(crate) notify: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WeeklyCount {
    pub(crate) week_start: String,
    pub(crate) applied: u32,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SourceEffectiveness {
    pub(crate) source: String,
    pub(crate) applied: u32,
    pub(crate) responded: u32,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApplicationStats {
    pub(crate) by_stage: BTreeMap<String, u32>,
    pub(crate) total: u32,
    pub(crate) applied: u32,
    pub(crate) responded: u32,
    pub(crate) reached_interview: u32,
    pub(crate) offers: u32,
    pub(crate) rejected: u32,
    pub(crate) response_rate: Option<f64>,
    pub(crate) interview_rate: Option<f64>,
    pub(crate) offer_rate: Option<f64>,
    pub(crate) median_days_to_response: Option<f64>,
    pub(crate) response_time_sample: u32,
    pub(crate) interviews_upcoming: u32,
    pub(crate) weekly: Vec<WeeklyCount>,
    pub(crate) by_source: Vec<SourceEffectiveness>,
}

fn db(_: rusqlite::Error) -> IpcError {
    IpcError::UserDataUnavailable
}

pub(crate) fn new_id(connection: &Connection) -> Result<String, IpcError> {
    let id: String = connection
        .query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))
        .map_err(db)?;
    Ok(id)
}

fn clean(value: &str, limit: usize) -> Result<String, IpcError> {
    let cleaned = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() || cleaned.chars().count() > limit {
        return Err(IpcError::InvalidQuery);
    }
    Ok(cleaned)
}

fn clean_optional(value: Option<&str>, limit: usize) -> Result<Option<String>, IpcError> {
    match value.map(str::trim).filter(|value| !value.is_empty()) {
        None => Ok(None),
        Some(text) if text.chars().count() <= limit => Ok(Some(text.to_owned())),
        Some(_) => Err(IpcError::InvalidQuery),
    }
}

fn require_id(value: &str) -> Result<(), IpcError> {
    valid_local_id(value)
        .then_some(())
        .ok_or(IpcError::InvalidQuery)
}

fn timestamp(value: &str) -> Result<String, IpcError> {
    let seconds = parse_iso8601(value).ok_or(IpcError::InvalidQuery)?;
    Ok(unix_to_rfc3339(seconds))
}

fn job_id_value(job_id: Option<&str>) -> Result<Option<i64>, IpcError> {
    job_id
        .map(|value| crate::search::dto::JobId::parse(value).and_then(|id| id.as_i64()))
        .transpose()
}

/// Data and the corresponding history entry must be durable together. Scheduling
/// a meeting can advance the stage inside the same transaction.
fn write_with_history<T>(
    connection: &Connection,
    write: impl FnOnce() -> Result<T, IpcError>,
) -> Result<T, IpcError> {
    if !connection.is_autocommit() {
        return write();
    }
    let transaction = connection.unchecked_transaction().map_err(db)?;
    let result = write()?;
    transaction.commit().map_err(db)?;
    Ok(result)
}

fn log_event(
    connection: &Connection,
    application_id: &str,
    kind: &str,
    from: Option<Stage>,
    to: Option<Stage>,
    body: Option<&str>,
) -> Result<(), IpcError> {
    connection
        .execute(
            "INSERT INTO application_events(id, application_id, kind, from_stage, to_stage, body, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                new_id(connection)?,
                application_id,
                kind,
                from.map(Stage::as_str),
                to.map(Stage::as_str),
                body,
                now_rfc3339()
            ],
        )
        .map_err(db)?;
    connection
        .execute(
            "UPDATE applications SET updated_at = ?1 WHERE id = ?2",
            params![now_rfc3339(), application_id],
        )
        .map_err(db)?;
    Ok(())
}

fn log_edit(connection: &Connection, application_id: &str, detail: &str) -> Result<(), IpcError> {
    log_event(
        connection,
        application_id,
        "edited",
        None,
        None,
        Some(detail),
    )
}

const APPLICATION_COLUMNS: &str = "a.id, a.job_id, a.title, a.company, a.location, a.source, a.source_url, a.salary_text,
  a.stage, a.position, a.archived, a.created_at, a.updated_at, a.applied_at, a.closed_reason,
  (SELECT count(*) FROM application_notes n WHERE n.application_id = a.id),
  (SELECT min(due_at) FROM reminders r WHERE r.application_id = a.id AND r.done_at IS NULL),
  (SELECT min(starts_at) FROM interviews i WHERE i.application_id = a.id AND i.outcome = 'pending' AND i.starts_at >= strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))";

fn map_application(row: &Row<'_>) -> rusqlite::Result<Application> {
    let stage: String = row.get(8)?;
    Ok(Application {
        id: row.get(0)?,
        job_id: row.get::<_, Option<i64>>(1)?.map(|id| id.to_string()),
        title: row.get(2)?,
        company: row.get(3)?,
        location: row.get(4)?,
        source: row.get(5)?,
        source_url: row.get(6)?,
        salary_text: row.get(7)?,
        stage: Stage::parse(&stage).unwrap_or(Stage::Saved),
        position: row.get(9)?,
        archived: row.get::<_, i64>(10)? == 1,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
        applied_at: row.get(13)?,
        closed_reason: row.get(14)?,
        note_count: u32::try_from(row.get::<_, i64>(15)?).unwrap_or(0),
        next_reminder_at: row.get(16)?,
        next_interview_at: row.get(17)?,
    })
}

pub(crate) fn list_applications(
    connection: &Connection,
    include_archived: bool,
) -> Result<Vec<Application>, IpcError> {
    let mut statement = connection
        .prepare(&format!(
            "SELECT {APPLICATION_COLUMNS} FROM applications a
             WHERE (?1 OR a.archived = 0)
             ORDER BY a.stage, a.position, a.created_at DESC"
        ))
        .map_err(db)?;
    let rows = statement
        .query_map([include_archived], map_application)
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?;
    Ok(rows)
}

pub(crate) fn get_application(connection: &Connection, id: &str) -> Result<Application, IpcError> {
    require_id(id)?;
    connection
        .query_row(
            &format!("SELECT {APPLICATION_COLUMNS} FROM applications a WHERE a.id = ?1"),
            [id],
            map_application,
        )
        .optional()
        .map_err(db)?
        .ok_or(IpcError::NotFound)
}

pub(crate) fn application_for_job(
    connection: &Connection,
    job_id: i64,
) -> Result<Option<Application>, IpcError> {
    connection
        .query_row(
            &format!("SELECT {APPLICATION_COLUMNS} FROM applications a WHERE a.job_id = ?1"),
            [job_id],
            map_application,
        )
        .optional()
        .map_err(db)
}

fn next_position(connection: &Connection, stage: Stage) -> Result<f64, IpcError> {
    let minimum: Option<f64> = connection
        .query_row(
            "SELECT min(position) FROM applications WHERE stage = ?1 AND archived = 0",
            [stage.as_str()],
            |row| row.get(0),
        )
        .map_err(db)?;
    Ok(minimum.map_or(0.0, |value| value - 1.0))
}

/// Creates an application (manual entry or from a vacancy snapshot). Returns the
/// existing application when the vacancy is already tracked.
pub(crate) fn create_application(
    connection: &Connection,
    job_id: Option<i64>,
    snapshot: &JobSnapshot,
    stage: Stage,
) -> Result<Application, IpcError> {
    write_with_history(connection, || {
        create_application_inner(connection, job_id, snapshot, stage)
    })
}

fn create_application_inner(
    connection: &Connection,
    job_id: Option<i64>,
    snapshot: &JobSnapshot,
    stage: Stage,
) -> Result<Application, IpcError> {
    if let Some(id) = job_id {
        if let Some(existing) = application_for_job(connection, id)? {
            return Ok(existing);
        }
    }
    let title = clean(&snapshot.title, MAX_TEXT)?;
    let company = clean(&snapshot.company, MAX_TEXT)?;
    let id = new_id(connection)?;
    let now = now_rfc3339();
    let applied_at = (stage.rank() >= Stage::Applied.rank()).then(|| now.clone());
    connection
        .execute(
            "INSERT INTO applications(id, job_id, title, company, location, source, source_url, salary_text,
               stage, position, created_at, updated_at, applied_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11, ?12)",
            params![
                id,
                job_id,
                title,
                company,
                snapshot.location.chars().take(MAX_TEXT).collect::<String>(),
                snapshot.source,
                snapshot.source_url,
                snapshot.salary_text,
                stage.as_str(),
                next_position(connection, stage)?,
                now,
                applied_at
            ],
        )
        .map_err(db)?;
    log_event(connection, &id, "created", None, Some(stage), None)?;
    get_application(connection, &id)
}

pub(crate) fn create_manual_application(
    connection: &Connection,
    input: &CreateApplicationInput,
) -> Result<Application, IpcError> {
    let snapshot = JobSnapshot {
        title: input.title.clone(),
        company: input.company.clone(),
        location: input.location.clone(),
        source: None,
        source_url: clean_optional(input.source_url.as_deref(), 2000)?,
        salary_text: None,
    };
    create_application(
        connection,
        job_id_value(input.job_id.as_deref())?,
        &snapshot,
        input.stage.unwrap_or(Stage::Saved),
    )
}

pub(crate) fn update_application(
    connection: &Connection,
    input: &UpdateApplicationInput,
) -> Result<Application, IpcError> {
    write_with_history(connection, || update_application_inner(connection, input))
}

fn update_application_inner(
    connection: &Connection,
    input: &UpdateApplicationInput,
) -> Result<Application, IpcError> {
    let current = get_application(connection, &input.id)?;
    let now = now_rfc3339();
    if let Some(stage) = input.stage.filter(|stage| *stage != current.stage) {
        // A manual jump to a later milestone is still a submission, just as
        // when creating a card directly in that column.
        let applied_at = if current.applied_at.is_none() && stage != Stage::Saved {
            Some(now.clone())
        } else {
            current.applied_at.clone()
        };
        let position = match input.position {
            Some(position) if position.is_finite() => position,
            _ => next_position(connection, stage)?,
        };
        connection
            .execute(
                "UPDATE applications SET stage = ?1, position = ?2, applied_at = ?3, updated_at = ?4 WHERE id = ?5",
                params![stage.as_str(), position, applied_at, now, input.id],
            )
            .map_err(db)?;
        log_event(
            connection,
            &input.id,
            "stage",
            Some(current.stage),
            Some(stage),
            None,
        )?;
    } else if let Some(position) = input.position.filter(|value| value.is_finite()) {
        connection
            .execute(
                "UPDATE applications SET position = ?1, updated_at = ?2 WHERE id = ?3",
                params![position, now, input.id],
            )
            .map_err(db)?;
    }
    let mut edited = Vec::new();
    if let Some(title) = input.title.as_deref() {
        connection
            .execute(
                "UPDATE applications SET title = ?1 WHERE id = ?2",
                params![clean(title, MAX_TEXT)?, input.id],
            )
            .map_err(db)?;
        edited.push("title");
    }
    if let Some(company) = input.company.as_deref() {
        connection
            .execute(
                "UPDATE applications SET company = ?1 WHERE id = ?2",
                params![clean(company, MAX_TEXT)?, input.id],
            )
            .map_err(db)?;
        edited.push("company");
    }
    if let Some(location) = input.location.as_deref() {
        connection
            .execute(
                "UPDATE applications SET location = ?1 WHERE id = ?2",
                params![
                    clean_optional(Some(location), MAX_TEXT)?.unwrap_or_default(),
                    input.id
                ],
            )
            .map_err(db)?;
        edited.push("location");
    }
    if let Some(salary) = input.salary_text.as_deref() {
        connection
            .execute(
                "UPDATE applications SET salary_text = ?1 WHERE id = ?2",
                params![clean_optional(Some(salary), 120)?, input.id],
            )
            .map_err(db)?;
        edited.push("salary");
    }
    if let Some(reason) = input.closed_reason.as_deref() {
        connection
            .execute(
                "UPDATE applications SET closed_reason = ?1 WHERE id = ?2",
                params![clean_optional(Some(reason), 120)?, input.id],
            )
            .map_err(db)?;
        edited.push("reason");
    }
    if let Some(archived) = input
        .archived
        .filter(|archived| *archived != current.archived)
    {
        connection
            .execute(
                "UPDATE applications SET archived = ?1 WHERE id = ?2",
                params![i64::from(archived), input.id],
            )
            .map_err(db)?;
        log_edit(
            connection,
            &input.id,
            if archived { "archived" } else { "restored" },
        )?;
    }
    if !edited.is_empty() {
        log_edit(connection, &input.id, &edited.join(","))?;
    }
    get_application(connection, &input.id)
}

pub(crate) fn delete_application(connection: &Connection, id: &str) -> Result<(), IpcError> {
    require_id(id)?;
    let deleted = connection
        .execute("DELETE FROM applications WHERE id = ?1", [id])
        .map_err(db)?;
    if deleted == 0 {
        return Err(IpcError::NotFound);
    }
    Ok(())
}

pub(crate) fn application_detail(
    connection: &Connection,
    id: &str,
) -> Result<ApplicationDetail, IpcError> {
    let application = get_application(connection, id)?;
    let notes = {
        let mut statement = connection
            .prepare("SELECT id, body, created_at, updated_at FROM application_notes WHERE application_id = ?1 ORDER BY created_at DESC, rowid DESC")
            .map_err(db)?;
        let rows = statement
            .query_map([id], |row| {
                Ok(Note {
                    id: row.get(0)?,
                    body: row.get(1)?,
                    created_at: row.get(2)?,
                    updated_at: row.get(3)?,
                })
            })
            .map_err(db)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db)?;
        rows
    };
    let events = {
        let mut statement = connection
            .prepare("SELECT id, kind, from_stage, to_stage, body, at FROM application_events WHERE application_id = ?1 ORDER BY at DESC, rowid DESC")
            .map_err(db)?;
        let rows = statement
            .query_map([id], |row| {
                Ok(ApplicationEvent {
                    id: row.get(0)?,
                    kind: row.get(1)?,
                    from_stage: row
                        .get::<_, Option<String>>(2)?
                        .as_deref()
                        .and_then(Stage::parse),
                    to_stage: row
                        .get::<_, Option<String>>(3)?
                        .as_deref()
                        .and_then(Stage::parse),
                    body: row.get(4)?,
                    at: row.get(5)?,
                })
            })
            .map_err(db)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db)?;
        rows
    };
    Ok(ApplicationDetail {
        reminders: list_reminders(connection, Some(id), true)?,
        interviews: list_interviews(connection, None, None, Some(id))?,
        application,
        notes,
        events,
    })
}

pub(crate) fn add_note(
    connection: &Connection,
    application_id: &str,
    body: &str,
) -> Result<Note, IpcError> {
    write_with_history(connection, || {
        add_note_inner(connection, application_id, body)
    })
}

fn add_note_inner(
    connection: &Connection,
    application_id: &str,
    body: &str,
) -> Result<Note, IpcError> {
    get_application(connection, application_id)?;
    let body = body.trim();
    if body.is_empty() || body.chars().count() > MAX_NOTE {
        return Err(IpcError::InvalidQuery);
    }
    let id = new_id(connection)?;
    let now = now_rfc3339();
    connection
        .execute(
            "INSERT INTO application_notes(id, application_id, body, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
            params![id, application_id, body, now],
        )
        .map_err(db)?;
    // History records the action, never a second copy of potentially private text.
    log_event(connection, application_id, "note", None, None, None)?;
    Ok(Note {
        id,
        body: body.to_owned(),
        created_at: now.clone(),
        updated_at: now,
    })
}

pub(crate) fn update_note(connection: &Connection, id: &str, body: &str) -> Result<(), IpcError> {
    write_with_history(connection, || update_note_inner(connection, id, body))
}

fn update_note_inner(connection: &Connection, id: &str, body: &str) -> Result<(), IpcError> {
    require_id(id)?;
    let body = body.trim();
    if body.is_empty() || body.chars().count() > MAX_NOTE {
        return Err(IpcError::InvalidQuery);
    }
    let application_id = connection.query_row(
        "UPDATE application_notes SET body = ?1, updated_at = ?2 WHERE id = ?3 RETURNING application_id",
        params![body, now_rfc3339(), id], |row| row.get::<_,String>(0)
    ).optional().map_err(db)?.ok_or(IpcError::NotFound)?;
    log_edit(connection, &application_id, "note_updated")
}

pub(crate) fn delete_note(connection: &Connection, id: &str) -> Result<(), IpcError> {
    delete_activity(
        connection,
        id,
        "DELETE FROM application_notes WHERE id = ?1 RETURNING application_id",
        "note_deleted",
    )
}

fn delete_activity(
    connection: &Connection,
    id: &str,
    sql: &str,
    detail: &str,
) -> Result<(), IpcError> {
    require_id(id)?;
    write_with_history(connection, || {
        let owner = connection
            .query_row(sql, [id], |row| row.get::<_, Option<String>>(0))
            .optional()
            .map_err(db)?
            .ok_or(IpcError::NotFound)?;
        if let Some(owner) = owner {
            log_edit(connection, &owner, detail)?;
        }
        Ok(())
    })
}

pub(crate) fn add_reminder(
    connection: &Connection,
    input: &ReminderInput,
) -> Result<Reminder, IpcError> {
    write_with_history(connection, || add_reminder_inner(connection, input))
}

fn add_reminder_inner(
    connection: &Connection,
    input: &ReminderInput,
) -> Result<Reminder, IpcError> {
    if let Some(application_id) = input.application_id.as_deref() {
        get_application(connection, application_id)?;
    }
    let title = clean(&input.title, MAX_TEXT)?;
    let due_at = timestamp(&input.due_at)?;
    let id = new_id(connection)?;
    connection
        .execute(
            "INSERT INTO reminders(id, application_id, title, due_at, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, input.application_id, title, due_at, now_rfc3339()],
        )
        .map_err(db)?;
    if let Some(application_id) = input.application_id.as_deref() {
        log_event(connection, application_id, "reminder", None, None, None)?;
    }
    list_reminders(connection, None, true)?
        .into_iter()
        .find(|reminder| reminder.id == id)
        .ok_or(IpcError::UserDataUnavailable)
}

pub(crate) fn set_reminder_done(
    connection: &Connection,
    id: &str,
    done: bool,
) -> Result<(), IpcError> {
    write_with_history(connection, || set_reminder_done_inner(connection, id, done))
}

fn set_reminder_done_inner(connection: &Connection, id: &str, done: bool) -> Result<(), IpcError> {
    require_id(id)?;
    let owner = connection
        .query_row(
            "UPDATE reminders SET done_at = CASE WHEN ?1 THEN ?2 ELSE NULL END
         WHERE id = ?3 AND (done_at IS NOT NULL) != ?1 RETURNING application_id",
            params![done, now_rfc3339(), id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(db)?;
    match owner {
        Some(Some(owner)) => log_edit(
            connection,
            &owner,
            if done {
                "reminder_done"
            } else {
                "reminder_reopened"
            },
        ),
        Some(None) => Ok(()),
        None => connection
            .query_row("SELECT 1 FROM reminders WHERE id = ?1", [id], |_| Ok(()))
            .optional()
            .map_err(db)?
            .ok_or(IpcError::NotFound),
    }
}

pub(crate) fn delete_reminder(connection: &Connection, id: &str) -> Result<(), IpcError> {
    delete_activity(
        connection,
        id,
        "DELETE FROM reminders WHERE id = ?1 RETURNING application_id",
        "reminder_deleted",
    )
}

pub(crate) fn list_reminders(
    connection: &Connection,
    application_id: Option<&str>,
    include_done: bool,
) -> Result<Vec<Reminder>, IpcError> {
    let mut statement = connection
        .prepare(
            "SELECT r.id, r.application_id, a.company || ' — ' || a.title, r.title, r.due_at, r.done_at
             FROM reminders r LEFT JOIN applications a ON a.id = r.application_id
             WHERE (?1 IS NULL OR r.application_id = ?1) AND (?2 OR r.done_at IS NULL)
             ORDER BY r.done_at IS NOT NULL, r.due_at",
        )
        .map_err(db)?;
    let rows = statement
        .query_map(params![application_id, include_done], |row| {
            Ok(Reminder {
                id: row.get(0)?,
                application_id: row.get(1)?,
                application_label: row.get(2)?,
                title: row.get(3)?,
                due_at: row.get(4)?,
                done_at: row.get(5)?,
            })
        })
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?;
    Ok(rows)
}

/// Due, not yet notified reminders. Marks them notified so each fires once.
pub(crate) fn take_due_reminders(
    connection: &Connection,
    now: &str,
) -> Result<Vec<Reminder>, IpcError> {
    let due = list_reminders(connection, None, false)?
        .into_iter()
        .filter(|reminder| reminder.due_at.as_str() <= now)
        .collect::<Vec<_>>();
    let mut fired = Vec::new();
    for reminder in due {
        let changed = connection
            .execute(
                "UPDATE reminders SET notified_at = ?1 WHERE id = ?2 AND notified_at IS NULL",
                params![now, reminder.id],
            )
            .map_err(db)?;
        if changed == 1 {
            fired.push(reminder);
        }
    }
    Ok(fired)
}

pub(crate) fn save_interview(
    connection: &Connection,
    input: &InterviewInput,
) -> Result<Interview, IpcError> {
    write_with_history(connection, || save_interview_inner(connection, input))
}

fn save_interview_inner(
    connection: &Connection,
    input: &InterviewInput,
) -> Result<Interview, IpcError> {
    let application = get_application(connection, &input.application_id)?;
    let starts_at = timestamp(&input.starts_at)?;
    if !(5..=600).contains(&input.duration_minutes) {
        return Err(IpcError::InvalidQuery);
    }
    let location = clean_optional(input.location.as_deref(), 500)?;
    let notes = clean_optional(input.notes.as_deref(), MAX_NOTE)?;
    let outcome = input.outcome.unwrap_or(InterviewOutcome::Pending);
    let now = now_rfc3339();
    let id = match input.id.as_deref() {
        Some(id) => {
            require_id(id)?;
            let changed = connection
                .execute(
                    "UPDATE interviews SET kind = ?1, starts_at = ?2, duration_minutes = ?3, location = ?4, notes = ?5,
                       outcome = ?6, updated_at = ?7 WHERE id = ?8 AND application_id = ?9",
                    params![input.kind.as_str(), starts_at, input.duration_minutes, location, notes, outcome.as_str(), now, id, input.application_id],
                )
                .map_err(db)?;
            if changed != 1 {
                return Err(IpcError::NotFound);
            }
            log_edit(connection, &input.application_id, "interview_updated")?;
            id.to_owned()
        }
        None => {
            let id = new_id(connection)?;
            connection
                .execute(
                    "INSERT INTO interviews(id, application_id, kind, starts_at, duration_minutes, location, notes, outcome, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
                    params![id, input.application_id, input.kind.as_str(), starts_at, input.duration_minutes, location, notes, outcome.as_str(), now],
                )
                .map_err(db)?;
            log_event(
                connection,
                &input.application_id,
                "interview",
                None,
                None,
                Some(&starts_at),
            )?;
            // Scheduling an interview moves an earlier-stage application forward.
            if application.stage.rank() < Stage::Interview.rank() {
                update_application(
                    connection,
                    &UpdateApplicationInput {
                        id: application.id.clone(),
                        stage: Some(Stage::Interview),
                        ..UpdateApplicationInput::default()
                    },
                )?;
            }
            id
        }
    };
    list_interviews(connection, None, None, Some(&input.application_id))?
        .into_iter()
        .find(|interview| interview.id == id)
        .ok_or(IpcError::UserDataUnavailable)
}

pub(crate) fn delete_interview(connection: &Connection, id: &str) -> Result<(), IpcError> {
    delete_activity(
        connection,
        id,
        "DELETE FROM interviews WHERE id = ?1 RETURNING application_id",
        "interview_deleted",
    )
}

pub(crate) fn list_interviews(
    connection: &Connection,
    from: Option<&str>,
    to: Option<&str>,
    application_id: Option<&str>,
) -> Result<Vec<Interview>, IpcError> {
    let mut statement = connection
        .prepare(
            "SELECT i.id, i.application_id, a.company || ' — ' || a.title, i.kind, i.starts_at, i.duration_minutes,
                    i.location, i.notes, i.outcome
             FROM interviews i JOIN applications a ON a.id = i.application_id
             WHERE (?1 IS NULL OR i.starts_at >= ?1) AND (?2 IS NULL OR i.starts_at < ?2)
               AND (?3 IS NULL OR i.application_id = ?3)
             ORDER BY i.starts_at",
        )
        .map_err(db)?;
    let rows = statement
        .query_map(params![from, to, application_id], |row| {
            let kind: String = row.get(3)?;
            let outcome: String = row.get(8)?;
            Ok(Interview {
                id: row.get(0)?,
                application_id: row.get(1)?,
                application_label: row.get(2)?,
                kind: InterviewKind::parse(&kind).unwrap_or(InterviewKind::Other),
                starts_at: row.get(4)?,
                duration_minutes: u32::try_from(row.get::<_, i64>(5)?).unwrap_or(60),
                location: row.get(6)?,
                notes: row.get(7)?,
                outcome: InterviewOutcome::parse(&outcome).unwrap_or(InterviewOutcome::Pending),
            })
        })
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?;
    Ok(rows)
}

fn ics_escape(value: &str) -> String {
    value
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace('\n', "\\n")
}

fn ics_time(value: &str) -> String {
    value.replace(['-', ':'], "")
}

/// iCalendar export of interviews, importable into Outlook, Google or Apple Calendar.
pub(crate) fn interviews_ics(interviews: &[Interview]) -> String {
    let mut lines = vec![
        "BEGIN:VCALENDAR".to_owned(),
        "VERSION:2.0".to_owned(),
        "PRODID:-//GiveMeJob//Interviews//EN".to_owned(),
        "CALSCALE:GREGORIAN".to_owned(),
    ];
    let stamp = ics_time(&now_rfc3339());
    for interview in interviews {
        let start = parse_iso8601(&interview.starts_at).unwrap_or(0);
        let end = unix_to_rfc3339(start + i64::from(interview.duration_minutes) * 60);
        lines.extend([
            "BEGIN:VEVENT".to_owned(),
            format!("UID:{}@givemejob", interview.id),
            format!("DTSTAMP:{stamp}"),
            format!("DTSTART:{}", ics_time(&interview.starts_at)),
            format!("DTEND:{}", ics_time(&end)),
            format!(
                "SUMMARY:{}",
                ics_escape(&format!("Interview: {}", interview.application_label))
            ),
        ]);
        if let Some(location) = &interview.location {
            lines.push(format!("LOCATION:{}", ics_escape(location)));
        }
        if let Some(notes) = &interview.notes {
            lines.push(format!("DESCRIPTION:{}", ics_escape(notes)));
        }
        lines.push("END:VEVENT".to_owned());
    }
    lines.push("END:VCALENDAR".to_owned());
    // Fold by UTF-8 octet length, never splitting a code point (RFC 5545).
    let mut output = String::new();
    for line in lines {
        let mut length = 0;
        for ch in line.chars() {
            if length + ch.len_utf8() > 75 {
                output.push_str("\r\n ");
                length = 1;
            }
            output.push(ch);
            length += ch.len_utf8();
        }
        output.push_str("\r\n");
    }
    output
}

fn week_start(seconds: i64) -> i64 {
    // 1970-01-01 was a Thursday; shift so weeks start on Monday.
    let days = seconds.div_euclid(DAY_SECONDS);
    let monday = days - (days + 3).rem_euclid(7);
    monday * DAY_SECONDS
}

pub(crate) fn application_stats(
    connection: &Connection,
    now: i64,
) -> Result<ApplicationStats, IpcError> {
    let applications = list_applications(connection, true)?;
    let mut by_stage = BTreeMap::new();
    for stage in Stage::ALL {
        by_stage.insert(stage.as_str().to_owned(), 0);
    }
    let events = {
        let mut statement = connection
            .prepare("SELECT application_id, to_stage, at FROM application_events WHERE kind IN ('created', 'stage') ORDER BY at, rowid")
            .map_err(db)?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(db)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db)?;
        rows
    };
    let mut reached: BTreeMap<String, Vec<(Stage, String)>> = BTreeMap::new();
    for (application_id, to_stage, at) in events {
        if let Some(stage) = to_stage.as_deref().and_then(Stage::parse) {
            reached.entry(application_id).or_default().push((stage, at));
        }
    }
    let mut applied = 0;
    let mut responded = 0;
    let mut reached_interview = 0;
    let mut offers = 0;
    let mut rejected = 0;
    let mut response_days = Vec::new();
    let mut weekly: BTreeMap<i64, u32> = BTreeMap::new();
    let mut sources: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    let current_week = week_start(now);
    for week in 0..12 {
        weekly.insert(current_week - week * 7 * DAY_SECONDS, 0);
    }
    for application in &applications {
        *by_stage
            .entry(application.stage.as_str().to_owned())
            .or_insert(0) += 1;
        let Some(applied_at) = application.applied_at.as_deref() else {
            continue;
        };
        applied += 1;
        let history = reached
            .get(&application.id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let reached_stage = |target| {
            application.stage == target
                || history
                    .iter()
                    .any(|(stage, at)| *stage == target && at.as_str() >= applied_at)
        };
        // Credit observed milestones, not ordinal guesses (a direct offer is
        // not proof of an interview). Reopening a card cannot erase a reply.
        let had_interview = reached_stage(Stage::Interview);
        let got_offer = reached_stage(Stage::Offer);
        let is_rejected = reached_stage(Stage::Rejected);
        let has_response = had_interview || got_offer || is_rejected;
        if has_response {
            responded += 1;
            // Creating a card directly at Interview/Offer/Rejected says nothing
            // about elapsed time. Never invent a zero-day turnaround for it.
            let first_submission = history.iter().find(|(stage, _)| *stage != Stage::Saved);
            if matches!(first_submission, Some((Stage::Applied, _))) {
                let first_response = history
                    .iter()
                    .find(|(stage, at)| {
                        matches!(stage, Stage::Interview | Stage::Offer | Stage::Rejected)
                            && at.as_str() >= applied_at
                    })
                    .and_then(|(_, at)| parse_iso8601(at));
                if let (Some(start), Some(end)) = (parse_iso8601(applied_at), first_response) {
                    response_days.push((end - start) as f64 / DAY_SECONDS as f64);
                }
            }
        }
        reached_interview += u32::from(had_interview);
        offers += u32::from(got_offer);
        rejected += u32::from(is_rejected);
        if let Some(seconds) = parse_iso8601(applied_at) {
            let week = week_start(seconds);
            if let Some(count) = weekly.get_mut(&week) {
                *count += 1;
            }
        }
        let source = application
            .source
            .clone()
            .map(|value| value.rsplit(" via ").next().unwrap_or(&value).to_owned())
            .unwrap_or_else(|| "Manual".to_owned());
        let entry = sources.entry(source).or_insert((0, 0));
        entry.0 += 1;
        entry.1 += u32::from(has_response);
    }
    response_days.sort_by(f64::total_cmp);
    let median_days_to_response = if response_days.is_empty() {
        None
    } else {
        let middle = response_days.len() / 2;
        Some(if response_days.len() % 2 == 0 {
            (response_days[middle - 1] + response_days[middle]) / 2.0
        } else {
            response_days[middle]
        })
    };
    let rate = |count: u32| (applied > 0).then(|| f64::from(count) / f64::from(applied));
    let upcoming: i64 = connection
        .query_row(
            "SELECT count(*) FROM interviews WHERE starts_at >= ?1 AND outcome = 'pending'",
            [unix_to_rfc3339(now)],
            |row| row.get(0),
        )
        .map_err(db)?;
    let mut by_source = sources
        .into_iter()
        .map(|(source, (applied, responded))| SourceEffectiveness {
            source,
            applied,
            responded,
        })
        .collect::<Vec<_>>();
    by_source.sort_by(|left, right| {
        right
            .applied
            .cmp(&left.applied)
            .then(left.source.cmp(&right.source))
    });
    Ok(ApplicationStats {
        total: u32::try_from(applications.len()).unwrap_or(u32::MAX),
        by_stage,
        applied,
        responded,
        reached_interview,
        offers,
        rejected,
        response_rate: rate(responded),
        interview_rate: rate(reached_interview),
        offer_rate: rate(offers),
        median_days_to_response,
        response_time_sample: u32::try_from(response_days.len()).unwrap_or(u32::MAX),
        interviews_upcoming: u32::try_from(upcoming).unwrap_or(0),
        weekly: weekly
            .into_iter()
            .map(|(week, applied)| WeeklyCount {
                week_start: unix_to_rfc3339(week),
                applied,
            })
            .collect(),
        by_source,
    })
}

pub(crate) fn save_saved_search(
    connection: &Connection,
    input: &SavedSearchInput,
) -> Result<SavedSearch, IpcError> {
    let name = clean(&input.name, 80)?;
    let mut query = input.query.clone();
    query.cursor = None;
    query.first_seen_after = None;
    query.validate()?;
    let query_json = serde_json::to_string(&query).map_err(|_| IpcError::InvalidQuery)?;
    let now = now_rfc3339();
    let id = match input.id.as_deref() {
        Some(id) => {
            require_id(id)?;
            let changed = connection
                .execute(
                    "UPDATE saved_searches SET name = ?1, query_json = ?2, notify = ?3 WHERE id = ?4",
                    params![name, query_json, input.notify, id],
                )
                .map_err(db)?;
            if changed != 1 {
                return Err(IpcError::NotFound);
            }
            id.to_owned()
        }
        None => {
            let id = new_id(connection)?;
            connection
                .execute(
                    "INSERT INTO saved_searches(id, name, query_json, notify, created_at, last_checked_at) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
                    params![id, name, query_json, input.notify, now],
                )
                .map_err(db)?;
            id
        }
    };
    list_saved_searches(connection)?
        .into_iter()
        .find(|search| search.id == id)
        .ok_or(IpcError::UserDataUnavailable)
}

pub(crate) fn list_saved_searches(connection: &Connection) -> Result<Vec<SavedSearch>, IpcError> {
    let mut statement = connection
        .prepare(
            "SELECT s.id, s.name, s.query_json, s.notify, s.created_at, s.last_checked_at,
                    (SELECT count(*) FROM alerts a WHERE a.saved_search_id = s.id AND a.read_at IS NULL)
             FROM saved_searches s ORDER BY s.created_at",
        )
        .map_err(db)?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
            ))
        })
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?;
    rows.into_iter()
        .map(
            |(id, name, query_json, notify, created_at, last_checked_at, unread)| {
                Ok(SavedSearch {
                    id,
                    name,
                    query: serde_json::from_str(&query_json)
                        .map_err(|_| IpcError::UserDataUnavailable)?,
                    notify: notify == 1,
                    created_at,
                    last_checked_at,
                    unread: u32::try_from(unread).unwrap_or(0),
                })
            },
        )
        .collect()
}

pub(crate) fn delete_saved_search(connection: &Connection, id: &str) -> Result<(), IpcError> {
    require_id(id)?;
    connection
        .execute("DELETE FROM saved_searches WHERE id = ?1", [id])
        .map_err(db)?;
    Ok(())
}

pub(crate) fn record_alerts(
    connection: &Connection,
    saved_search_id: &str,
    job_ids: &[i64],
    checked_at: &str,
) -> Result<usize, IpcError> {
    let mut inserted = 0;
    for job_id in job_ids {
        inserted += connection
            .execute(
                "INSERT OR IGNORE INTO alerts(saved_search_id, job_id, created_at) VALUES (?1, ?2, ?3)",
                params![saved_search_id, job_id, checked_at],
            )
            .map_err(db)?;
    }
    connection
        .execute(
            "UPDATE saved_searches SET last_checked_at = ?1 WHERE id = ?2",
            params![checked_at, saved_search_id],
        )
        .map_err(db)?;
    Ok(inserted)
}

pub(crate) fn alert_job_ids(
    connection: &Connection,
    saved_search_id: &str,
    unread_only: bool,
) -> Result<Vec<String>, IpcError> {
    let mut statement = connection
        .prepare(
            "SELECT job_id FROM alerts WHERE saved_search_id = ?1 AND (?2 = 0 OR read_at IS NULL)
             ORDER BY created_at DESC, job_id DESC LIMIT 200",
        )
        .map_err(db)?;
    let rows = statement
        .query_map(params![saved_search_id, unread_only], |row| {
            row.get::<_, i64>(0)
        })
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?;
    Ok(rows.into_iter().map(|id| id.to_string()).collect())
}

pub(crate) fn mark_alerts_read(
    connection: &Connection,
    saved_search_id: Option<&str>,
) -> Result<(), IpcError> {
    connection
        .execute(
            "UPDATE alerts SET read_at = ?1 WHERE read_at IS NULL AND (?2 IS NULL OR saved_search_id = ?2)",
            params![now_rfc3339(), saved_search_id],
        )
        .map_err(db)?;
    Ok(())
}

pub(crate) fn unread_alert_count(connection: &Connection) -> Result<u32, IpcError> {
    let count: i64 = connection
        .query_row(
            "SELECT count(*) FROM alerts WHERE read_at IS NULL",
            [],
            |row| row.get(0),
        )
        .map_err(db)?;
    Ok(u32::try_from(count).unwrap_or(0))
}

/// Applications migrated from the v1 shortlist only know their job ID. Fill their
/// snapshot from the library when it becomes available.
pub(crate) fn pending_snapshots(connection: &Connection) -> Result<Vec<(String, i64)>, IpcError> {
    let mut statement = connection
        .prepare(
            "SELECT id, job_id FROM applications WHERE snapshot_pending = 1 AND job_id IS NOT NULL",
        )
        .map_err(db)?;
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?;
    Ok(rows)
}

pub(crate) fn fill_snapshot(
    connection: &Connection,
    application_id: &str,
    snapshot: &JobSnapshot,
) -> Result<(), IpcError> {
    connection
        .execute(
            "UPDATE applications SET title = ?1, company = ?2, location = ?3, source = ?4, source_url = ?5,
               salary_text = ?6, snapshot_pending = 0 WHERE id = ?7",
            params![
                clean(&snapshot.title, MAX_TEXT)?,
                clean(&snapshot.company, MAX_TEXT)?,
                snapshot.location.chars().take(MAX_TEXT).collect::<String>(),
                snapshot.source,
                snapshot.source_url,
                snapshot.salary_text,
                application_id
            ],
        )
        .map_err(db)?;
    Ok(())
}

/// v1 → v2: every saved vacancy becomes an application in the "saved" column.
pub(crate) fn migrate_shortlist(connection: &Connection) -> Result<usize, IpcError> {
    let rows = {
        let mut statement = connection
            .prepare("SELECT job_id, saved_at FROM shortlist ORDER BY saved_at DESC")
            .map_err(db)?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(db)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db)?;
        rows
    };
    let mut migrated = 0;
    for (position, (job_id, saved_at)) in rows.iter().enumerate() {
        let id = new_id(connection)?;
        let inserted = connection
            .execute(
                "INSERT OR IGNORE INTO applications(id, job_id, title, company, stage, position, snapshot_pending, created_at, updated_at)
                 VALUES (?1, ?2, ?3, '—', 'saved', ?4, 1, ?5, ?5)",
                params![id, job_id, format!("#{job_id}"), position as f64, saved_at],
            )
            .map_err(db)?;
        if inserted == 1 {
            connection
                .execute(
                    "INSERT INTO application_events(id, application_id, kind, to_stage, body, at) VALUES (?1, ?2, 'created', 'saved', 'migrated', ?3)",
                    params![new_id(connection)?, id, saved_at],
                )
                .map_err(db)?;
            migrated += 1;
        }
    }
    Ok(migrated)
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;

    fn connection() -> Connection {
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch("PRAGMA foreign_keys = ON; CREATE TABLE shortlist (job_id INTEGER PRIMARY KEY, catalog_version TEXT NOT NULL, saved_at TEXT NOT NULL) STRICT;")
            .expect("legacy");
        connection.execute_batch(WORKSPACE_SCHEMA).expect("schema");
        connection
    }

    fn snapshot(title: &str) -> JobSnapshot {
        JobSnapshot {
            title: title.to_owned(),
            company: "Acme".to_owned(),
            location: "Berlin".to_owned(),
            source: Some("Acme via Greenhouse".to_owned()),
            source_url: Some("https://example.test/1".to_owned()),
            salary_text: Some("80k–100k EUR/year".to_owned()),
        }
    }

    #[test]
    fn kanban_moves_log_history_and_set_applied_date_once() {
        let connection = connection();
        let created = create_application(
            &connection,
            Some(42),
            &snapshot("Rust Engineer"),
            Stage::Saved,
        )
        .expect("create");
        assert_eq!(created.stage, Stage::Saved);
        assert!(created.applied_at.is_none());
        let again = create_application(
            &connection,
            Some(42),
            &snapshot("Rust Engineer"),
            Stage::Saved,
        )
        .expect("idempotent");
        assert_eq!(again.id, created.id);

        let applied = update_application(
            &connection,
            &UpdateApplicationInput {
                id: created.id.clone(),
                stage: Some(Stage::Applied),
                ..Default::default()
            },
        )
        .expect("apply");
        assert!(applied.applied_at.is_some());
        let interview = update_application(
            &connection,
            &UpdateApplicationInput {
                id: created.id.clone(),
                stage: Some(Stage::Interview),
                ..Default::default()
            },
        )
        .expect("interview");
        assert_eq!(interview.applied_at, applied.applied_at);

        add_note(
            &connection,
            &created.id,
            "Recruiter: Anna. Ask about on-call.",
        )
        .expect("note");
        let detail = application_detail(&connection, &created.id).expect("detail");
        assert_eq!(detail.notes.len(), 1);
        let kinds = detail
            .events
            .iter()
            .map(|event| event.kind.as_str())
            .collect::<Vec<_>>();
        assert!(kinds.contains(&"created") && kinds.contains(&"stage") && kinds.contains(&"note"));
        assert_eq!(detail.application.note_count, 1);
    }

    #[test]
    fn interviews_reminders_calendar_and_stats() {
        let connection = connection();
        let first = create_application(&connection, Some(1), &snapshot("Backend"), Stage::Applied)
            .expect("first");
        let second =
            create_application(&connection, Some(2), &snapshot("Platform"), Stage::Applied)
                .expect("second");
        create_application(&connection, Some(3), &snapshot("Saved only"), Stage::Saved)
            .expect("third");
        let interview = save_interview(
            &connection,
            &InterviewInput {
                id: None,
                application_id: first.id.clone(),
                kind: InterviewKind::Technical,
                starts_at: "2099-01-05T10:00:00Z".to_owned(),
                duration_minutes: 90,
                location: Some("Zoom, link in email".to_owned()),
                notes: None,
                outcome: None,
            },
        )
        .expect("interview");
        assert_eq!(
            get_application(&connection, &first.id)
                .expect("first")
                .stage,
            Stage::Interview
        );
        update_application(
            &connection,
            &UpdateApplicationInput {
                id: second.id.clone(),
                stage: Some(Stage::Rejected),
                ..Default::default()
            },
        )
        .expect("reject");

        let ics = interviews_ics(&[interview]);
        assert!(ics.contains("DTSTART:20990105T100000Z"));
        assert!(ics.contains("DTEND:20990105T113000Z"));
        assert!(ics.contains("LOCATION:Zoom\\, link in email"));

        let reminder = add_reminder(
            &connection,
            &ReminderInput {
                application_id: Some(first.id.clone()),
                title: "Send thank-you note".to_owned(),
                due_at: "2026-01-01T09:00:00Z".to_owned(),
            },
        )
        .expect("reminder");
        let due = take_due_reminders(&connection, "2026-06-01T00:00:00Z").expect("due");
        assert_eq!(due.len(), 1);
        assert!(
            take_due_reminders(&connection, "2026-06-01T00:00:00Z")
                .expect("again")
                .is_empty(),
            "fires once"
        );
        set_reminder_done(&connection, &reminder.id, true).expect("done");

        let stats = application_stats(
            &connection,
            parse_iso8601("2026-12-11T00:00:00Z").expect("now"),
        )
        .expect("stats");
        assert_eq!(stats.total, 3);
        assert_eq!(stats.applied, 2);
        assert_eq!(stats.responded, 2);
        assert_eq!(stats.reached_interview, 1);
        assert_eq!(stats.rejected, 1);
        assert_eq!(stats.response_rate, Some(1.0));
        assert_eq!(stats.interviews_upcoming, 1);
        assert_eq!(stats.weekly.len(), 12);
        assert_eq!(stats.by_source[0].source, "Greenhouse");
    }

    #[test]
    fn manual_milestones_and_reopened_rejections_count_once_without_inventing_durations() {
        let db = connection();
        let direct =
            create_application(&db, None, &snapshot("Offer"), Stage::Offer).expect("offer");
        let saved = create_application(&db, None, &snapshot("Saved"), Stage::Saved).expect("saved");
        for (app, stage) in [
            (&direct, Stage::Rejected),
            (&saved, Stage::Rejected),
            (&saved, Stage::Saved),
        ] {
            update_application(
                &db,
                &UpdateApplicationInput {
                    id: app.id.clone(),
                    stage: Some(stage),
                    ..Default::default()
                },
            )
            .expect("move");
        }
        let stats = application_stats(&db, crate::timeutil::now_unix()).expect("stats");
        assert_eq!(stats.applied, 2);
        assert_eq!(stats.responded, 2);
        assert_eq!(stats.rejected, 2);
        assert_eq!(stats.reached_interview, 0);
        assert_eq!(stats.offers, 1);
        assert_eq!(stats.offer_rate, Some(0.5));
        assert_eq!(stats.response_time_sample, 0);
        assert_eq!(stats.median_days_to_response, None);
    }

    #[test]
    fn edits_are_atomic_and_history_is_chronological_without_note_copies() {
        let db = connection();
        let a = create_application(&db, None, &snapshot("Original"), Stage::Saved).expect("create");
        assert!(update_application(
            &db,
            &UpdateApplicationInput {
                id: a.id.clone(),
                stage: Some(Stage::Applied),
                title: Some("  ".into()),
                ..Default::default()
            }
        )
        .is_err());
        assert_eq!(
            get_application(&db, &a.id).expect("still saved").stage,
            Stage::Saved
        );
        let n = add_note(&db, &a.id, "private note").expect("note");
        update_note(&db, &n.id, "revised note").expect("edit");
        delete_note(&db, &n.id).expect("delete note");
        let r = add_reminder(
            &db,
            &ReminderInput {
                application_id: Some(a.id.clone()),
                title: "Call".into(),
                due_at: "2027-01-01T10:00:00+04:00".into(),
            },
        )
        .expect("reminder");
        assert_eq!(r.due_at, "2027-01-01T06:00:00Z");
        set_reminder_done(&db, &r.id, true).expect("done");
        set_reminder_done(&db, &r.id, true).expect("idempotent");
        set_reminder_done(&db, &r.id, false).expect("reopen");
        delete_reminder(&db, &r.id).expect("delete");
        update_application(
            &db,
            &UpdateApplicationInput {
                id: a.id.clone(),
                archived: Some(true),
                ..Default::default()
            },
        )
        .expect("archive");
        let detail = application_detail(&db, &a.id).expect("detail");
        assert_eq!(detail.application.note_count, 0);
        assert!(detail.reminders.is_empty());
        assert_eq!(
            detail
                .events
                .iter()
                .map(|event| event.body.as_deref().unwrap_or(&event.kind))
                .collect::<Vec<_>>(),
            vec![
                "archived",
                "reminder_deleted",
                "reminder_reopened",
                "reminder_done",
                "reminder",
                "note_deleted",
                "note_updated",
                "note",
                "created"
            ]
        );
    }

    #[test]
    fn calendar_export_folds_multibyte_lines_and_preserves_notes() {
        let db = connection();
        let card = create_application(&db, None, &snapshot("Engineer"), Stage::Saved).expect("app");
        let input = InterviewInput {
            id: None,
            application_id: card.id.clone(),
            kind: InterviewKind::Final,
            starts_at: "2099-01-01T10:00:00+04:00".into(),
            duration_minutes: 75,
            location: Some("Office".into()),
            notes: Some(format!("First\r\n{}\rThird line", "План".repeat(40))),
            outcome: None,
        };
        let meeting = save_interview(&db, &input).expect("schedule");
        let ics = interviews_ics(std::slice::from_ref(&meeting));
        assert!(ics.contains("DTSTART:20990101T060000Z"));
        assert!(ics.contains("DTEND:20990101T071500Z"));
        assert!(ics
            .split("\r\n")
            .all(|line| line.len() <= 75 && !line.contains(['\r', '\n'])));
        assert!(ics
            .replace("\r\n ", "")
            .contains(&format!("First\\n{}\\nThird line", "План".repeat(40))));
        save_interview(
            &db,
            &InterviewInput {
                id: Some(meeting.id.clone()),
                outcome: Some(InterviewOutcome::Passed),
                ..input
            },
        )
        .expect("outcome");
        assert_eq!(
            application_stats(&db, crate::timeutil::now_unix())
                .expect("stats")
                .interviews_upcoming,
            0
        );
        delete_interview(&db, &meeting.id).expect("delete interview");
        let detail = application_detail(&db, &card.id).expect("history");
        assert_eq!(detail.events[0].body.as_deref(), Some("interview_deleted"));
        assert_eq!(detail.events[1].body.as_deref(), Some("interview_updated"));
    }

    #[test]
    fn shortlist_migration_and_snapshot_hydration() {
        let connection = connection();
        connection
            .execute_batch("INSERT INTO shortlist VALUES (5, '1', '2026-08-01T00:00:00Z'), (9, '1', '2026-08-02T00:00:00Z');")
            .expect("legacy rows");
        assert_eq!(migrate_shortlist(&connection).expect("migrate"), 2);
        let pending = pending_snapshots(&connection).expect("pending");
        assert_eq!(pending.len(), 2);
        fill_snapshot(&connection, &pending[0].0, &snapshot("Hydrated")).expect("fill");
        assert_eq!(pending_snapshots(&connection).expect("pending").len(), 1);
        let applications = list_applications(&connection, false).expect("list");
        assert!(applications
            .iter()
            .any(|application| application.title == "Hydrated"));
        assert!(applications
            .iter()
            .all(|application| application.stage == Stage::Saved));
    }

    #[test]
    fn saved_searches_track_alerts() {
        let connection = connection();
        let saved = save_saved_search(
            &connection,
            &SavedSearchInput {
                id: None,
                name: "Remote Rust".to_owned(),
                query: SearchQuery {
                    text: "rust".to_owned(),
                    ..SearchQuery::default()
                },
                notify: true,
            },
        )
        .expect("save");
        assert_eq!(
            record_alerts(&connection, &saved.id, &[10, 11], "2026-12-11T00:00:00Z")
                .expect("alerts"),
            2
        );
        assert_eq!(
            record_alerts(&connection, &saved.id, &[11], "2026-12-11T01:00:00Z").expect("dedup"),
            0
        );
        assert_eq!(unread_alert_count(&connection).expect("unread"), 2);
        assert_eq!(list_saved_searches(&connection).expect("list")[0].unread, 2);
        mark_alerts_read(&connection, Some(&saved.id)).expect("read");
        assert_eq!(unread_alert_count(&connection).expect("unread"), 0);
        assert_eq!(
            alert_job_ids(&connection, &saved.id, false)
                .expect("ids")
                .len(),
            2
        );
    }
}
