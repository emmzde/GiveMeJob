use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::{App, Manager};
use unicode_normalization::UnicodeNormalization;

use crate::{
    emmy::contracts::{
        valid_local_id, EmmyConversation, EmmyConversationSummary, EmmyMessage, EmmyMessageContent,
        EmmyMessageRole, EmmyToolCall, EmmyToolResult, ShortlistConfirmationStatus,
        ShortlistPreview, MAX_CONVERSATION_MEMORY_LENGTH, MAX_CONVERSATION_MESSAGES,
        RECENT_CONVERSATION_LIMIT,
    },
    ipc::IpcError,
    library::LIBRARY_CATALOG_VERSION,
    search::dto::{JobId, RemoteMode, Seniority},
    workspace::{self, JobSnapshot, Stage, WORKSPACE_SCHEMA},
};

const MAX_LIST_ITEM_LENGTH: usize = 100;
const MAX_PROFILE_ROLES: usize = 5;
const MAX_PROFILE_SKILLS: usize = 80;
const MAX_CONVERSATION_TITLE_LENGTH: usize = 60;
const MAX_SALARY_USD_YEAR: f64 = 10_000_000.0;
const USER_SCHEMA_VERSION: &str = "2";
const PRE_MIGRATION_BACKUP: &str = "user.pre-v2-backup.sqlite";

const USER_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS user_meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS profile (
  id                    INTEGER PRIMARY KEY CHECK (id = 1),
  preferred_roles_json  TEXT NOT NULL DEFAULT '[]',
  seniority             TEXT,
  skills_json           TEXT NOT NULL DEFAULT '[]',
  country               TEXT,
  city                  TEXT,
  remote_modes_json     TEXT NOT NULL DEFAULT '[]',
  salary_min_usd_year   REAL,
  version               INTEGER NOT NULL DEFAULT 1,
  created_at            TEXT NOT NULL,
  updated_at            TEXT NOT NULL,
  CHECK (json_valid(preferred_roles_json)),
  CHECK (json_valid(skills_json)),
  CHECK (json_valid(remote_modes_json)),
  CHECK (salary_min_usd_year IS NULL OR salary_min_usd_year BETWEEN 0 AND 10000000),
  CHECK (version > 0),
  CHECK (
    seniority IS NULL OR seniority IN (
      'intern', 'junior', 'middle', 'senior', 'lead', 'staff', 'principal',
      'manager', 'director', 'executive'
    )
  )
) STRICT;

CREATE TABLE IF NOT EXISTS shortlist (
  job_id            INTEGER PRIMARY KEY,
  catalog_version   TEXT NOT NULL,
  saved_at          TEXT NOT NULL,
  CHECK (job_id > 0),
  CHECK (trim(catalog_version) <> '')
) STRICT;

CREATE TABLE IF NOT EXISTS recent_searches (
  id          INTEGER PRIMARY KEY,
  query_json  TEXT NOT NULL,
  searched_at TEXT NOT NULL,
  CHECK (json_valid(query_json))
) STRICT;

CREATE INDEX IF NOT EXISTS recent_searches_time_idx
  ON recent_searches (searched_at DESC);

CREATE TABLE IF NOT EXISTS settings (
  key        TEXT PRIMARY KEY,
  value_json TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  CHECK (json_valid(value_json))
) STRICT;

CREATE TABLE IF NOT EXISTS conversations (
  id         TEXT PRIMARY KEY,
  title      TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS conversation_memory (
  conversation_id  TEXT PRIMARY KEY
                   REFERENCES conversations(id) ON DELETE CASCADE,
  memory            TEXT NOT NULL,
  updated_at        TEXT NOT NULL,
  CHECK (length(trim(memory)) BETWEEN 1 AND 4000)
) STRICT;

CREATE TABLE IF NOT EXISTS chat_messages (
  id               TEXT PRIMARY KEY,
  conversation_id  TEXT NOT NULL
                   REFERENCES conversations(id) ON DELETE CASCADE,
  role             TEXT NOT NULL,
  content_json     TEXT NOT NULL,
  created_at       TEXT NOT NULL,
  CHECK (role IN ('user', 'assistant', 'tool')),
  CHECK (json_valid(content_json))
) STRICT;

CREATE INDEX IF NOT EXISTS chat_messages_conversation_idx
  ON chat_messages (conversation_id, created_at);

CREATE TABLE IF NOT EXISTS provider_health (
  provider          TEXT NOT NULL,
  model             TEXT NOT NULL,
  ewma_latency_ms   REAL,
  success_count     INTEGER NOT NULL DEFAULT 0,
  error_count       INTEGER NOT NULL DEFAULT 0,
  last_status       TEXT,
  cooldown_until    TEXT,
  quota_window_json TEXT NOT NULL DEFAULT '{}',
  updated_at        TEXT NOT NULL,
  PRIMARY KEY (provider, model),
  CHECK (json_valid(quota_window_json))
) STRICT, WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS match_cache (
  job_id           INTEGER NOT NULL,
  profile_version  INTEGER NOT NULL,
  catalog_version  TEXT NOT NULL,
  score            REAL NOT NULL,
  breakdown_json   TEXT NOT NULL,
  computed_at      TEXT NOT NULL,
  PRIMARY KEY (job_id, profile_version, catalog_version),
  CHECK (job_id > 0),
  CHECK (profile_version > 0),
  CHECK (score >= 0 AND score <= 100),
  CHECK (json_valid(breakdown_json))
) STRICT, WITHOUT ROWID;

INSERT INTO user_meta(key, value)
VALUES ('schema_version', '1')
ON CONFLICT(key) DO NOTHING;
"#;

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ProfileInput {
    pub(crate) preferred_roles: Vec<String>,
    pub(crate) seniority: Option<Seniority>,
    pub(crate) skills: Vec<String>,
    pub(crate) country: Option<String>,
    pub(crate) city: Option<String>,
    pub(crate) remote_modes: Vec<RemoteMode>,
    pub(crate) salary_min_usd_year: Option<f64>,
    #[serde(default)]
    pub(crate) years_experience: Option<f64>,
    #[serde(default)]
    pub(crate) headline: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct UserProfile {
    pub(crate) preferred_roles: Vec<String>,
    pub(crate) seniority: Option<Seniority>,
    pub(crate) skills: Vec<String>,
    pub(crate) country: Option<String>,
    pub(crate) city: Option<String>,
    pub(crate) remote_modes: Vec<RemoteMode>,
    pub(crate) salary_min_usd_year: Option<f64>,
    #[serde(default)]
    pub(crate) years_experience: Option<f64>,
    #[serde(default)]
    pub(crate) headline: Option<String>,
    pub(crate) version: u64,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SetShortlistInput {
    pub(crate) job_id: JobId,
    pub(crate) saved: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ShortlistRecord {
    pub(crate) job_id: JobId,
    pub(crate) catalog_version: String,
    pub(crate) saved_at: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ShortlistState {
    pub(crate) job_id: JobId,
    pub(crate) saved: bool,
    pub(crate) catalog_version: String,
    pub(crate) saved_at: Option<String>,
}

impl ProfileInput {
    pub(crate) fn validate_and_normalize(self) -> Result<Self, IpcError> {
        if self.preferred_roles.len() > MAX_PROFILE_ROLES
            || self.skills.len() > MAX_PROFILE_SKILLS
            || self.remote_modes.len() > RemoteMode::ALL.len()
            || self.salary_min_usd_year.is_some_and(|salary| {
                !salary.is_finite() || !(0.0..=MAX_SALARY_USD_YEAR).contains(&salary)
            })
        {
            return Err(IpcError::InvalidQuery);
        }

        if self
            .years_experience
            .is_some_and(|years| !years.is_finite() || !(0.0..=70.0).contains(&years))
        {
            return Err(IpcError::InvalidQuery);
        }
        let headline = self
            .headline
            .map(|value| value.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|value| !value.is_empty());
        if headline
            .as_ref()
            .is_some_and(|value| value.chars().count() > 160)
        {
            return Err(IpcError::InvalidQuery);
        }
        let preferred_roles = normalize_list(self.preferred_roles)?;
        let skills = normalize_list(self.skills)?;
        let country = normalize_optional(self.country)?;
        let city = normalize_optional(self.city)?;
        let mut remote_modes_seen = HashSet::new();
        if self
            .remote_modes
            .iter()
            .any(|mode| !remote_modes_seen.insert(mode.as_str()))
        {
            return Err(IpcError::InvalidQuery);
        }

        Ok(Self {
            preferred_roles,
            seniority: self.seniority,
            skills,
            country,
            city,
            remote_modes: self.remote_modes,
            salary_min_usd_year: self.salary_min_usd_year,
            years_experience: self.years_experience,
            headline,
        })
    }
}

#[derive(Clone)]
pub(crate) struct UserStore {
    path: Option<PathBuf>,
}

impl UserStore {
    pub(crate) fn from_app(app: &App) -> Self {
        #[cfg(any(debug_assertions, test))]
        if let Some(configured) = std::env::var_os("GIVEMEJOB_USER_DATA_PATH") {
            return Self {
                path: Some(PathBuf::from(configured)),
            };
        }
        let path = app
            .path()
            .local_data_dir()
            .ok()
            .map(|root| root.join("GiveMeJob!").join("data").join("user.sqlite"));
        Self { path }
    }

    #[cfg(test)]
    pub(crate) fn for_test(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    pub(crate) fn get_profile(&self) -> Result<Option<UserProfile>, IpcError> {
        let connection = self.open()?;
        load_profile(&connection)
    }

    pub(crate) fn save_profile(&self, input: ProfileInput) -> Result<UserProfile, IpcError> {
        let input = input.validate_and_normalize()?;
        let connection = self.open()?;
        let preferred_roles = serde_json::to_string(&input.preferred_roles)
            .map_err(|_| IpcError::UserDataUnavailable)?;
        let skills =
            serde_json::to_string(&input.skills).map_err(|_| IpcError::UserDataUnavailable)?;
        let remote_modes = serde_json::to_string(&input.remote_modes)
            .map_err(|_| IpcError::UserDataUnavailable)?;
        connection
            .execute(
                r#"
                INSERT INTO profile (
                  id, preferred_roles_json, seniority, skills_json, country, city,
                  remote_modes_json, salary_min_usd_year, years_experience, headline,
                  version, created_at, updated_at
                )
                VALUES (
                  1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1,
                  strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
                  strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                )
                ON CONFLICT(id) DO UPDATE SET
                  preferred_roles_json = excluded.preferred_roles_json,
                  seniority = excluded.seniority,
                  skills_json = excluded.skills_json,
                  country = excluded.country,
                  city = excluded.city,
                  remote_modes_json = excluded.remote_modes_json,
                  salary_min_usd_year = excluded.salary_min_usd_year,
                  years_experience = excluded.years_experience,
                  headline = excluded.headline,
                  version = profile.version + 1,
                  updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                "#,
                params![
                    preferred_roles,
                    input.seniority.map(Seniority::as_str),
                    skills,
                    input.country,
                    input.city,
                    remote_modes,
                    input.salary_min_usd_year,
                    input.years_experience,
                    input.headline,
                ],
            )
            .map_err(|_| IpcError::UserDataUnavailable)?;
        load_profile(&connection)?.ok_or(IpcError::UserDataUnavailable)
    }

    pub(crate) fn list_shortlist(&self) -> Result<Vec<ShortlistRecord>, IpcError> {
        let connection = self.open()?;
        let mut statement = connection
            .prepare(
                "SELECT job_id, created_at FROM applications
                 WHERE job_id IS NOT NULL AND archived = 0
                 ORDER BY created_at DESC, job_id",
            )
            .map_err(|_| IpcError::UserDataUnavailable)?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|_| IpcError::UserDataUnavailable)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| IpcError::UserDataUnavailable)?;
        rows.into_iter()
            .map(|(raw_id, saved_at)| {
                Ok(ShortlistRecord {
                    job_id: JobId::from_i64(raw_id).map_err(|_| IpcError::UserDataUnavailable)?,
                    catalog_version: LIBRARY_CATALOG_VERSION.to_owned(),
                    saved_at,
                })
            })
            .collect()
    }

    /// Job IDs are stable across library versions, so the catalog version is ignored.
    pub(crate) fn is_shortlisted(
        &self,
        job_id: &JobId,
        _catalog_version: &str,
    ) -> Result<bool, IpcError> {
        let connection = self.open()?;
        let id = job_id.as_i64()?;
        connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM applications WHERE job_id = ?1 AND archived = 0)",
                params![id],
                |row| row.get(0),
            )
            .map_err(|_| IpcError::UserDataUnavailable)
    }

    pub(crate) fn set_shortlist(
        &self,
        input: SetShortlistInput,
        snapshot: Option<&JobSnapshot>,
        catalog_version: &str,
    ) -> Result<ShortlistState, IpcError> {
        if catalog_version.trim().is_empty() || catalog_version.chars().count() > 100 {
            return Err(IpcError::UserDataUnavailable);
        }
        let connection = self.open()?;
        set_shortlist_on(&connection, input, snapshot, catalog_version)
    }

    pub(crate) fn get_setting(&self, key: &str) -> Result<Option<serde_json::Value>, IpcError> {
        let connection = self.open()?;
        let raw: Option<String> = connection
            .query_row(
                "SELECT value_json FROM settings WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| IpcError::UserDataUnavailable)?;
        Ok(raw.and_then(|text| serde_json::from_str(&text).ok()))
    }

    pub(crate) fn set_setting(&self, key: &str, value: &serde_json::Value) -> Result<(), IpcError> {
        let connection = self.open()?;
        let encoded = serde_json::to_string(value).map_err(|_| IpcError::InvalidQuery)?;
        connection
            .execute(
                "INSERT INTO settings(key, value_json, updated_at) VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
                 ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
                params![key, encoded],
            )
            .map_err(|_| IpcError::UserDataUnavailable)?;
        Ok(())
    }

    /// Opens a connection with the current schema for workspace operations.
    pub(crate) fn connection(&self) -> Result<Connection, IpcError> {
        self.open()
    }

    pub(crate) fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub(crate) fn new_local_id(&self) -> Result<String, IpcError> {
        let connection = self.open()?;
        new_local_id(&connection)
    }

    pub(crate) fn ensure_conversation(
        &self,
        conversation_id: Option<&str>,
        initial_text: &str,
    ) -> Result<EmmyConversationSummary, IpcError> {
        let connection = self.open()?;
        if let Some(conversation_id) = conversation_id {
            if !valid_local_id(conversation_id) {
                return Err(IpcError::InvalidQuery);
            }
            return load_conversation_summary(&connection, conversation_id)?
                .ok_or(IpcError::NotFound);
        }
        let id = new_local_id(&connection)?;
        let title = conversation_title(initial_text);
        connection
            .execute(
                "INSERT INTO conversations (id, title, created_at, updated_at)
                 VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
                         strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
                params![id, title],
            )
            .map_err(|_| IpcError::UserDataUnavailable)?;
        load_conversation_summary(&connection, &id)?.ok_or(IpcError::UserDataUnavailable)
    }

    pub(crate) fn create_conversation(&self) -> Result<EmmyConversation, IpcError> {
        let conversation = self.ensure_conversation(None, "Новый разговор")?;
        Ok(EmmyConversation {
            conversation,
            messages: Vec::new(),
        })
    }

    pub(crate) fn list_conversations(&self) -> Result<Vec<EmmyConversationSummary>, IpcError> {
        let connection = self.open()?;
        let limit =
            i64::try_from(RECENT_CONVERSATION_LIMIT).map_err(|_| IpcError::UserDataUnavailable)?;
        let mut statement = connection
            .prepare(
                "SELECT id, title, created_at, updated_at
                 FROM conversations
                 ORDER BY updated_at DESC, id DESC
                 LIMIT ?1",
            )
            .map_err(|_| IpcError::UserDataUnavailable)?;
        let conversations = statement
            .query_map([limit], decode_conversation_summary_row)
            .map_err(|_| IpcError::UserDataUnavailable)?
            .map(|row| row.map_err(|_| IpcError::UserDataUnavailable))
            .collect();
        conversations
    }

    pub(crate) fn load_conversation(
        &self,
        conversation_id: &str,
    ) -> Result<EmmyConversation, IpcError> {
        if !valid_local_id(conversation_id) {
            return Err(IpcError::InvalidQuery);
        }
        let connection = self.open()?;
        let conversation =
            load_conversation_summary(&connection, conversation_id)?.ok_or(IpcError::NotFound)?;
        let limit =
            i64::try_from(MAX_CONVERSATION_MESSAGES).map_err(|_| IpcError::UserDataUnavailable)?;
        let mut statement = connection
            .prepare(
                "SELECT id, conversation_id, role, content_json, created_at
                 FROM (
                   SELECT id, conversation_id, role, content_json, created_at
                   FROM chat_messages
                   WHERE conversation_id = ?1
                   ORDER BY created_at DESC, id DESC
                   LIMIT ?2
                 ) AS recent_messages
                 ORDER BY created_at ASC, id ASC",
            )
            .map_err(|_| IpcError::UserDataUnavailable)?;
        let messages = statement
            .query_map(
                params![conversation_id, limit],
                decode_stored_emmy_message_row,
            )
            .map_err(|_| IpcError::UserDataUnavailable)?
            .map(|row| {
                row.map_err(|_| IpcError::UserDataUnavailable)
                    .and_then(decode_stored_emmy_message)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(EmmyConversation {
            conversation,
            messages,
        })
    }

    pub(crate) fn load_conversation_memory(
        &self,
        conversation_id: &str,
    ) -> Result<Option<String>, IpcError> {
        if !valid_local_id(conversation_id) {
            return Err(IpcError::InvalidQuery);
        }
        let connection = self.open()?;
        connection
            .query_row(
                "SELECT memory FROM conversation_memory WHERE conversation_id = ?1",
                [conversation_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| IpcError::UserDataUnavailable)
    }

    pub(crate) fn append_emmy_message(
        &self,
        conversation_id: &str,
        role: EmmyMessageRole,
        content: EmmyMessageContent,
    ) -> Result<EmmyMessage, IpcError> {
        self.append_emmy_message_with_memory(conversation_id, role, content, None)
    }

    pub(crate) fn append_emmy_response(
        &self,
        conversation_id: &str,
        content: EmmyMessageContent,
        conversation_memory: &str,
    ) -> Result<EmmyMessage, IpcError> {
        self.append_emmy_message_with_memory(
            conversation_id,
            EmmyMessageRole::Assistant,
            content,
            Some(conversation_memory),
        )
    }

    fn append_emmy_message_with_memory(
        &self,
        conversation_id: &str,
        role: EmmyMessageRole,
        content: EmmyMessageContent,
        conversation_memory: Option<&str>,
    ) -> Result<EmmyMessage, IpcError> {
        if !valid_local_id(conversation_id) || message_role(&content) != role {
            return Err(IpcError::InvalidQuery);
        }
        if conversation_memory.is_some()
            && !matches!(&content, EmmyMessageContent::Assistant { .. })
        {
            return Err(IpcError::InvalidQuery);
        }
        let conversation_memory = match conversation_memory {
            Some(memory) => {
                let memory = memory.trim();
                let length = memory.chars().count();
                if length == 0 || length > MAX_CONVERSATION_MEMORY_LENGTH {
                    return Err(IpcError::InvalidQuery);
                }
                Some(memory)
            }
            None => None,
        };
        let mut connection = self.open()?;
        let transaction = connection
            .transaction()
            .map_err(|_| IpcError::UserDataUnavailable)?;
        if load_conversation_summary(&transaction, conversation_id)?.is_none() {
            return Err(IpcError::NotFound);
        }
        let id = message_id_from_content(&content)
            .map(str::to_owned)
            .unwrap_or(new_local_id(&transaction)?);
        if !valid_local_id(&id) {
            return Err(IpcError::InvalidQuery);
        }
        let content_json =
            serde_json::to_string(&content).map_err(|_| IpcError::UserDataUnavailable)?;
        transaction
            .execute(
                "INSERT INTO chat_messages (id, conversation_id, role, content_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
                params![id, conversation_id, role.as_str(), content_json],
            )
            .map_err(|_| IpcError::UserDataUnavailable)?;
        transaction
            .execute(
                "UPDATE conversations
                 SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                 WHERE id = ?1",
                [conversation_id],
            )
            .map_err(|_| IpcError::UserDataUnavailable)?;
        if let Some(memory) = conversation_memory {
            transaction
                .execute(
                    "INSERT INTO conversation_memory (conversation_id, memory, updated_at)
                     VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
                     ON CONFLICT(conversation_id) DO UPDATE SET
                       memory = excluded.memory,
                       updated_at = excluded.updated_at",
                    params![conversation_id, memory],
                )
                .map_err(|_| IpcError::UserDataUnavailable)?;
        }
        let message = load_emmy_message(&transaction, conversation_id, &id)?
            .ok_or(IpcError::UserDataUnavailable)?;
        transaction
            .commit()
            .map_err(|_| IpcError::UserDataUnavailable)?;
        Ok(message)
    }

    pub(crate) fn pending_shortlist_preview(
        &self,
        conversation_id: &str,
        confirmation_id: &str,
    ) -> Result<ShortlistPreview, IpcError> {
        if !valid_local_id(conversation_id) || !valid_local_id(confirmation_id) {
            return Err(IpcError::InvalidQuery);
        }
        let connection = self.open()?;
        let message = load_emmy_message(&connection, conversation_id, confirmation_id)?
            .ok_or(IpcError::NotFound)?;
        shortlist_preview(&message)
            .cloned()
            .ok_or(IpcError::InvalidQuery)
    }

    pub(crate) fn resolve_shortlist_preview(
        &self,
        conversation_id: &str,
        confirmation_id: &str,
        confirmed: bool,
        catalog_version: &str,
    ) -> Result<(EmmyMessage, Option<ShortlistState>), IpcError> {
        if !valid_local_id(conversation_id)
            || !valid_local_id(confirmation_id)
            || catalog_version.trim().is_empty()
            || catalog_version.chars().count() > 100
        {
            return Err(IpcError::InvalidQuery);
        }
        let mut connection = self.open()?;
        let transaction = connection
            .transaction()
            .map_err(|_| IpcError::UserDataUnavailable)?;
        let message = load_emmy_message(&transaction, conversation_id, confirmation_id)?
            .ok_or(IpcError::NotFound)?;
        let preview = shortlist_preview(&message)
            .filter(|preview| preview.status == ShortlistConfirmationStatus::Pending)
            .cloned()
            .ok_or(IpcError::InvalidQuery)?;

        let shortlist = if confirmed {
            let snapshot = JobSnapshot::from(&preview.job);
            Some(set_shortlist_on(
                &transaction,
                SetShortlistInput {
                    job_id: preview.job.id.clone(),
                    saved: preview.saved,
                },
                Some(&snapshot),
                catalog_version,
            )?)
        } else {
            None
        };
        let mut content = message.content;
        let EmmyMessageContent::Tool { result, .. } = &mut content else {
            return Err(IpcError::InvalidQuery);
        };
        let EmmyToolResult::SetShortlist { preview } = result.as_mut() else {
            return Err(IpcError::InvalidQuery);
        };
        preview.status = if confirmed {
            ShortlistConfirmationStatus::Confirmed
        } else {
            ShortlistConfirmationStatus::Cancelled
        };
        let content_json =
            serde_json::to_string(&content).map_err(|_| IpcError::UserDataUnavailable)?;
        transaction
            .execute(
                "UPDATE chat_messages SET content_json = ?1
                 WHERE id = ?2 AND conversation_id = ?3",
                params![content_json, confirmation_id, conversation_id],
            )
            .map_err(|_| IpcError::UserDataUnavailable)?;
        transaction
            .execute(
                "UPDATE conversations
                 SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                 WHERE id = ?1",
                [conversation_id],
            )
            .map_err(|_| IpcError::UserDataUnavailable)?;
        let updated = load_emmy_message(&transaction, conversation_id, confirmation_id)?
            .ok_or(IpcError::UserDataUnavailable)?;
        transaction
            .commit()
            .map_err(|_| IpcError::UserDataUnavailable)?;
        Ok((updated, shortlist))
    }

    fn open(&self) -> Result<Connection, IpcError> {
        let path = self.path.as_ref().ok_or(IpcError::UserDataUnavailable)?;
        let parent = path.parent().ok_or(IpcError::UserDataUnavailable)?;
        fs::create_dir_all(parent).map_err(|_| IpcError::UserDataUnavailable)?;
        let mut connection = Connection::open(path).map_err(user_storage)?;
        connection
            .busy_timeout(Duration::from_secs(5))
            .map_err(user_storage)?;
        connection.execute_batch("PRAGMA foreign_keys = ON; PRAGMA trusted_schema = OFF; PRAGMA synchronous = NORMAL;").map_err(user_storage)?;
        match user_schema_version(&connection)?.as_deref() {
            Some(USER_SCHEMA_VERSION) => return Ok(connection),
            Some("1") | None => {}
            // Never run the current DDL against a newer or foreign database.
            _ => return Err(IpcError::UserDataUnavailable),
        }

        // More than one IPC command can arrive while the first window opens.
        // Serialize bootstrap and re-check the marker after taking the lock.
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(parent.join("user-migration.lock"))
            .map_err(|_| IpcError::UserDataUnavailable)?;
        fs2::FileExt::lock_exclusive(&lock).map_err(|_| IpcError::UserDataUnavailable)?;
        match user_schema_version(&connection)?.as_deref() {
            Some(USER_SCHEMA_VERSION) => return Ok(connection),
            Some("1") => snapshot_before_upgrade(&connection, parent)?,
            None => {}
            _ => return Err(IpcError::UserDataUnavailable),
        }
        connection
            .execute_batch("PRAGMA journal_mode = WAL;")
            .map_err(user_storage)?;
        migrate_v1_to_v2(&mut connection)?;
        Ok(connection)
    }
}

/// Exercise the same migration a v1 user will see, in a caller-owned fresh
/// diagnostic directory. This never consults the normal profile path.
pub(crate) fn probe_migration(root: &Path) -> Result<UserStore, IpcError> {
    let path = root.join("user.sqlite");
    if path.exists() {
        return Err(IpcError::UserDataUnavailable);
    }
    {
        let legacy = Connection::open(&path).map_err(user_storage)?;
        legacy.execute_batch(USER_SCHEMA).map_err(user_storage)?;
        legacy.execute_batch(
            "INSERT INTO settings VALUES ('diagnostic','1','2026-01-01T00:00:00Z');
             INSERT INTO shortlist (job_id,catalog_version,saved_at) VALUES (1,'1','2026-01-01T00:00:00Z');",
        ).map_err(user_storage)?;
    }
    let store = UserStore { path: Some(path) };
    let _ = store.connection()?;
    if !root.join(PRE_MIGRATION_BACKUP).is_file() {
        return Err(IpcError::UserDataUnavailable);
    }
    Ok(store)
}

fn user_storage(_: rusqlite::Error) -> IpcError {
    IpcError::UserDataUnavailable
}

fn user_schema_version(connection: &Connection) -> Result<Option<String>, IpcError> {
    let empty = connection
        .query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%')",
            [],
            |row| row.get::<_, bool>(0),
        )
        .map_err(user_storage)?;
    if empty {
        return Ok(None);
    }
    connection
        .query_row(
            "SELECT value FROM user_meta WHERE key = 'schema_version'",
            [],
            |row| row.get::<_, String>(0),
        )
        .map(Some)
        .map_err(user_storage)
}

fn snapshot_before_upgrade(connection: &Connection, directory: &Path) -> Result<(), IpcError> {
    let path = directory.join(PRE_MIGRATION_BACKUP);
    let path = if path.exists() {
        directory.join(format!(
            "user.pre-v2-backup-{}.sqlite",
            new_local_id(connection)?
        ))
    } else {
        path
    };
    let snapshot = tempfile::NamedTempFile::new_in(directory)
        .map_err(|_| IpcError::UserDataUnavailable)?
        .into_temp_path();
    connection
        .execute("VACUUM INTO ?1", [snapshot.to_string_lossy().to_string()])
        .map_err(user_storage)?;
    {
        let check =
            Connection::open_with_flags(&snapshot, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(user_storage)?;
        let integrity: String = check
            .query_row("PRAGMA quick_check", [], |row| row.get(0))
            .map_err(user_storage)?;
        if integrity != "ok" || user_schema_version(&check)?.as_deref() != Some("1") {
            return Err(IpcError::UserDataUnavailable);
        }
    }
    snapshot
        .persist_noclobber(path)
        .map_err(|_| IpcError::UserDataUnavailable)
}

/// Only call on an extracted, integrity-checked copy, never the active database.
/// Migrate and validate there so a failed upgrade cannot replace the profile.
pub(crate) fn prepare_restored_database(path: &Path) -> Result<(), IpcError> {
    let store = UserStore {
        path: Some(path.to_path_buf()),
    };
    let db = store.open()?;
    let reference = Connection::open_in_memory().map_err(user_storage)?;
    let mut reference = reference;
    migrate_v1_to_v2(&mut reference)?;
    let mut tables = reference
        .prepare("SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%'")
        .map_err(user_storage)?;
    let names = tables
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(user_storage)?;
    for name in names {
        let name = name.map_err(user_storage)?;
        let columns = |conn: &Connection| -> Result<Vec<(String, String, i64)>, IpcError> {
            let mut statement = conn
                .prepare("SELECT name,type,pk FROM pragma_table_info(?1) ORDER BY name")
                .map_err(user_storage)?;
            let rows = statement
                .query_map([&name], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .map_err(user_storage)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(user_storage)
        };
        if columns(&reference)? != columns(&db)? {
            return Err(IpcError::InvalidQuery);
        }
    }
    if db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_foreign_key_check)",
            [],
            |row| row.get::<_, bool>(0),
        )
        .map_err(user_storage)?
    {
        return Err(IpcError::InvalidQuery);
    }
    // A preference stored on another computer is not consent to make network
    // requests or show private reminders on this one.
    db.execute(
        "UPDATE settings SET value_json = json_set(value_json,
          '$.syncAuto', json('false'), '$.checkUpdates', json('false'),
          '$.notifyReminders', json('false'), '$.notifyNewMatches', json('false'))
         WHERE key='app'",
        [],
    )
    .map_err(user_storage)?;
    Ok(())
}

fn set_shortlist_on(
    connection: &Connection,
    input: SetShortlistInput,
    snapshot: Option<&JobSnapshot>,
    catalog_version: &str,
) -> Result<ShortlistState, IpcError> {
    let id = input.job_id.as_i64()?;
    let existing = workspace::application_for_job(connection, id)?;
    if input.saved {
        let application = match existing {
            Some(application) if !application.archived => application,
            Some(application) => workspace::update_application(
                connection,
                &workspace::UpdateApplicationInput {
                    id: application.id,
                    archived: Some(false),
                    ..workspace::UpdateApplicationInput::default()
                },
            )?,
            None => {
                let snapshot = snapshot.ok_or(IpcError::InvalidQuery)?;
                workspace::create_application(connection, Some(id), snapshot, Stage::Saved)?
            }
        };
        return Ok(ShortlistState {
            job_id: input.job_id,
            saved: true,
            catalog_version: catalog_version.to_owned(),
            saved_at: Some(application.created_at),
        });
    }
    match existing {
        // Unsaving only removes untouched bookmarks; real applications keep their history.
        Some(application) if application.stage == Stage::Saved => {
            workspace::delete_application(connection, &application.id)?;
        }
        Some(application) => {
            return Ok(ShortlistState {
                job_id: input.job_id,
                saved: true,
                catalog_version: catalog_version.to_owned(),
                saved_at: Some(application.created_at),
            });
        }
        None => {}
    }
    Ok(ShortlistState {
        job_id: input.job_id,
        saved: false,
        catalog_version: catalog_version.to_owned(),
        saved_at: None,
    })
}

fn table_has_column(connection: &Connection, table: &str, column: &str) -> Result<bool, IpcError> {
    let mut statement = connection
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(|_| IpcError::UserDataUnavailable)?;
    let names = statement
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|_| IpcError::UserDataUnavailable)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| IpcError::UserDataUnavailable)?;
    Ok(names.iter().any(|name| name == column))
}

/// All schema additions, new and migrated, have one transaction boundary.
fn migrate_v1_to_v2(connection: &mut Connection) -> Result<(), IpcError> {
    let transaction = connection
        .transaction()
        .map_err(|_| IpcError::UserDataUnavailable)?;
    transaction
        .execute_batch(USER_SCHEMA)
        .map_err(user_storage)?;
    transaction
        .execute_batch(WORKSPACE_SCHEMA)
        .map_err(|_| IpcError::UserDataUnavailable)?;
    for (column, definition) in [("years_experience", "REAL"), ("headline", "TEXT")] {
        if !table_has_column(&transaction, "profile", column)? {
            transaction
                .execute_batch(&format!(
                    "ALTER TABLE profile ADD COLUMN {column} {definition}"
                ))
                .map_err(|_| IpcError::UserDataUnavailable)?;
        }
    }
    workspace::migrate_shortlist(&transaction)?;
    transaction
        .execute(
            "UPDATE user_meta SET value = ?1 WHERE key = 'schema_version'",
            [USER_SCHEMA_VERSION],
        )
        .map_err(|_| IpcError::UserDataUnavailable)?;
    transaction
        .commit()
        .map_err(|_| IpcError::UserDataUnavailable)
}

fn new_local_id(connection: &Connection) -> Result<String, IpcError> {
    let id: String = connection
        .query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))
        .map_err(|_| IpcError::UserDataUnavailable)?;
    if valid_local_id(&id) {
        Ok(id)
    } else {
        Err(IpcError::UserDataUnavailable)
    }
}

fn conversation_title(initial_text: &str) -> String {
    let normalized = initial_text.nfkc().collect::<String>();
    let normalized = normalized.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        return "Новый разговор".to_owned();
    }
    let characters = normalized.chars().collect::<Vec<_>>();
    if characters.len() <= MAX_CONVERSATION_TITLE_LENGTH {
        normalized
    } else {
        characters
            .into_iter()
            .take(MAX_CONVERSATION_TITLE_LENGTH - 1)
            .chain(Some('…'))
            .collect()
    }
}

fn decode_conversation_summary_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<EmmyConversationSummary> {
    Ok(EmmyConversationSummary {
        id: row.get(0)?,
        title: row.get(1)?,
        created_at: row.get(2)?,
        updated_at: row.get(3)?,
    })
}

fn load_conversation_summary(
    connection: &Connection,
    conversation_id: &str,
) -> Result<Option<EmmyConversationSummary>, IpcError> {
    let summary = connection
        .query_row(
            "SELECT id, title, created_at, updated_at FROM conversations WHERE id = ?1",
            [conversation_id],
            decode_conversation_summary_row,
        )
        .optional()
        .map_err(|_| IpcError::UserDataUnavailable)?;
    if summary
        .as_ref()
        .is_some_and(|summary| !valid_local_id(&summary.id) || summary.title.trim().is_empty())
    {
        return Err(IpcError::UserDataUnavailable);
    }
    Ok(summary)
}

struct StoredEmmyMessage {
    id: String,
    conversation_id: String,
    role: String,
    content_json: String,
    created_at: String,
}

fn decode_stored_emmy_message_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredEmmyMessage> {
    Ok(StoredEmmyMessage {
        id: row.get(0)?,
        conversation_id: row.get(1)?,
        role: row.get(2)?,
        content_json: row.get(3)?,
        created_at: row.get(4)?,
    })
}

fn decode_stored_emmy_message(stored: StoredEmmyMessage) -> Result<EmmyMessage, IpcError> {
    if !valid_local_id(&stored.id) || !valid_local_id(&stored.conversation_id) {
        return Err(IpcError::UserDataUnavailable);
    }
    let role = EmmyMessageRole::parse(&stored.role)?;
    let content: EmmyMessageContent =
        serde_json::from_str(&stored.content_json).map_err(|_| IpcError::UserDataUnavailable)?;
    if message_role(&content) != role {
        return Err(IpcError::UserDataUnavailable);
    }
    Ok(EmmyMessage {
        id: stored.id,
        conversation_id: stored.conversation_id,
        role,
        content,
        created_at: stored.created_at,
    })
}

fn load_emmy_message(
    connection: &Connection,
    conversation_id: &str,
    message_id: &str,
) -> Result<Option<EmmyMessage>, IpcError> {
    connection
        .query_row(
            "SELECT id, conversation_id, role, content_json, created_at
             FROM chat_messages WHERE conversation_id = ?1 AND id = ?2",
            params![conversation_id, message_id],
            decode_stored_emmy_message_row,
        )
        .optional()
        .map_err(|_| IpcError::UserDataUnavailable)?
        .map(decode_stored_emmy_message)
        .transpose()
}

fn message_role(content: &EmmyMessageContent) -> EmmyMessageRole {
    match content {
        EmmyMessageContent::User { .. } => EmmyMessageRole::User,
        EmmyMessageContent::Assistant { .. } | EmmyMessageContent::Notice { .. } => {
            EmmyMessageRole::Assistant
        }
        EmmyMessageContent::Tool { .. } => EmmyMessageRole::Tool,
    }
}

fn message_id_from_content(content: &EmmyMessageContent) -> Option<&str> {
    let EmmyMessageContent::Tool { result, .. } = content else {
        return None;
    };
    let EmmyToolResult::SetShortlist { preview } = result.as_ref() else {
        return None;
    };
    Some(preview.confirmation_id.as_str())
}

fn shortlist_preview(message: &EmmyMessage) -> Option<&ShortlistPreview> {
    let EmmyMessageContent::Tool { call, result } = &message.content else {
        return None;
    };
    let EmmyToolCall::SetShortlist(args) = call.as_ref() else {
        return None;
    };
    let EmmyToolResult::SetShortlist { preview } = result.as_ref() else {
        return None;
    };
    (preview.confirmation_id == message.id
        && preview.job.id == args.job_id
        && preview.saved == args.saved)
        .then_some(preview)
}

struct StoredProfile {
    preferred_roles_json: String,
    seniority: Option<String>,
    skills_json: String,
    country: Option<String>,
    city: Option<String>,
    remote_modes_json: String,
    salary_min_usd_year: Option<f64>,
    years_experience: Option<f64>,
    headline: Option<String>,
    version: i64,
    created_at: String,
    updated_at: String,
}

fn load_profile(connection: &Connection) -> Result<Option<UserProfile>, IpcError> {
    let stored = connection
        .query_row(
            r#"
            SELECT preferred_roles_json, seniority, skills_json, country, city,
                   remote_modes_json, salary_min_usd_year, version, created_at, updated_at,
                   years_experience, headline
            FROM profile
            WHERE id = 1
            "#,
            [],
            |row| {
                Ok(StoredProfile {
                    preferred_roles_json: row.get(0)?,
                    seniority: row.get(1)?,
                    skills_json: row.get(2)?,
                    country: row.get(3)?,
                    city: row.get(4)?,
                    remote_modes_json: row.get(5)?,
                    salary_min_usd_year: row.get(6)?,
                    version: row.get(7)?,
                    created_at: row.get(8)?,
                    updated_at: row.get(9)?,
                    years_experience: row.get(10)?,
                    headline: row.get(11)?,
                })
            },
        )
        .optional()
        .map_err(|_| IpcError::UserDataUnavailable)?;

    stored.map(decode_profile).transpose()
}

fn decode_profile(stored: StoredProfile) -> Result<UserProfile, IpcError> {
    let preferred_roles = serde_json::from_str(&stored.preferred_roles_json)
        .map_err(|_| IpcError::UserDataUnavailable)?;
    let skills =
        serde_json::from_str(&stored.skills_json).map_err(|_| IpcError::UserDataUnavailable)?;
    let remote_modes = serde_json::from_str(&stored.remote_modes_json)
        .map_err(|_| IpcError::UserDataUnavailable)?;
    let seniority = stored
        .seniority
        .map(|value| serde_json::from_value(serde_json::Value::String(value)))
        .transpose()
        .map_err(|_| IpcError::UserDataUnavailable)?;
    Ok(UserProfile {
        preferred_roles,
        seniority,
        skills,
        country: stored.country,
        city: stored.city,
        remote_modes,
        salary_min_usd_year: stored.salary_min_usd_year,
        years_experience: stored.years_experience,
        headline: stored.headline,
        version: u64::try_from(stored.version).map_err(|_| IpcError::UserDataUnavailable)?,
        created_at: stored.created_at,
        updated_at: stored.updated_at,
    })
}

fn normalize_list(values: Vec<String>) -> Result<Vec<String>, IpcError> {
    let mut seen = HashSet::new();
    let mut normalized = Vec::with_capacity(values.len());
    for value in values {
        let value = normalize_required(value)?;
        if !seen.insert(value.to_lowercase()) {
            return Err(IpcError::InvalidQuery);
        }
        normalized.push(value);
    }
    Ok(normalized)
}

fn normalize_optional(value: Option<String>) -> Result<Option<String>, IpcError> {
    value
        .map(|value| {
            let normalized = value.nfkc().collect::<String>().trim().to_owned();
            if normalized.is_empty() {
                Ok(None)
            } else if normalized.chars().count() > MAX_LIST_ITEM_LENGTH {
                Err(IpcError::InvalidQuery)
            } else {
                Ok(Some(normalized))
            }
        })
        .transpose()
        .map(Option::flatten)
}

fn normalize_required(value: String) -> Result<String, IpcError> {
    let normalized = value.nfkc().collect::<String>().trim().to_owned();
    if normalized.is_empty() || normalized.chars().count() > MAX_LIST_ITEM_LENGTH {
        return Err(IpcError::InvalidQuery);
    }
    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::{ProfileInput, SetShortlistInput, UserStore};
    use crate::{
        emmy::contracts::{
            EmmyMessageContent, MAX_CONVERSATION_MEMORY_LENGTH, MAX_CONVERSATION_MESSAGES,
        },
        ipc::IpcError,
        search::dto::{JobId, RemoteMode, Seniority},
    };

    fn input() -> ProfileInput {
        ProfileInput {
            preferred_roles: vec!["  Rust Engineer  ".to_owned()],
            seniority: Some(Seniority::Senior),
            skills: vec!["Rust".to_owned(), "SQLite".to_owned()],
            country: Some("  Azerbaijan ".to_owned()),
            city: Some(" Baku ".to_owned()),
            remote_modes: vec![RemoteMode::Remote, RemoteMode::Hybrid],
            salary_min_usd_year: Some(100_000.0),
            years_experience: Some(6.0),
            headline: Some("Rust engineer".to_owned()),
        }
    }

    fn snapshot() -> crate::workspace::JobSnapshot {
        crate::workspace::JobSnapshot {
            title: "Rust Engineer".to_owned(),
            company: "Acme".to_owned(),
            location: "Remote".to_owned(),
            source: Some("Acme via Greenhouse".to_owned()),
            source_url: Some("https://example.test/42".to_owned()),
            salary_text: None,
        }
    }

    #[test]
    fn profile_round_trip_persists_and_increments_version() {
        let directory = tempdir().expect("temporary directory should exist");
        let path = directory.path().join("user.sqlite");
        let store = UserStore::for_test(path.clone());

        assert_eq!(
            store.get_profile().expect("empty database should open"),
            None
        );
        let first = store.save_profile(input()).expect("profile should save");
        assert_eq!(first.version, 1);
        assert_eq!(first.preferred_roles, vec!["Rust Engineer"]);
        assert_eq!(first.country.as_deref(), Some("Azerbaijan"));

        let reopened = UserStore::for_test(path);
        assert_eq!(
            reopened.get_profile().expect("profile should reload"),
            Some(first.clone())
        );
        let second = reopened
            .save_profile(input())
            .expect("profile should update");
        assert_eq!(second.version, 2);
        assert_eq!(second.created_at, first.created_at);
    }

    #[test]
    fn invalid_or_duplicate_values_are_rejected() {
        let directory = tempdir().expect("temporary directory should exist");
        let store = UserStore::for_test(directory.path().join("user.sqlite"));
        let mut duplicate = input();
        duplicate.skills = vec!["Rust".to_owned(), " rust ".to_owned()];
        assert_eq!(store.save_profile(duplicate), Err(IpcError::InvalidQuery));

        let mut excessive_salary = input();
        excessive_salary.salary_min_usd_year = Some(10_000_001.0);
        assert_eq!(
            store.save_profile(excessive_salary),
            Err(IpcError::InvalidQuery)
        );
    }

    #[test]
    fn shortlist_round_trip_survives_reopen_and_tracks_catalog_version() {
        let directory = tempdir().expect("temporary directory should exist");
        let path = directory.path().join("user.sqlite");
        let store = UserStore::for_test(path.clone());
        let job_id = JobId::parse("42").expect("fixture job ID should be valid");

        assert!(!store
            .is_shortlisted(&job_id, "1")
            .expect("empty shortlist should open"));
        let saved = store
            .set_shortlist(
                SetShortlistInput {
                    job_id: job_id.clone(),
                    saved: true,
                },
                Some(&snapshot()),
                "1",
            )
            .expect("shortlist item should save");
        assert!(saved.saved);
        assert!(saved.saved_at.is_some());

        let reopened = UserStore::for_test(path);
        assert!(reopened
            .is_shortlisted(&job_id, "1")
            .expect("shortlist item should reload"));
        assert!(reopened
            .is_shortlisted(&job_id, "live-1")
            .expect("job IDs are stable across library versions"));
        assert_eq!(
            reopened
                .list_shortlist()
                .expect("shortlist should list")
                .len(),
            1
        );

        let removed = reopened
            .set_shortlist(
                SetShortlistInput {
                    job_id,
                    saved: false,
                },
                None,
                "1",
            )
            .expect("shortlist item should remove");
        assert!(!removed.saved);
        assert!(reopened
            .list_shortlist()
            .expect("shortlist should remain readable")
            .is_empty());
    }

    #[test]
    fn restored_v1_archive_retains_shortlist_and_profile_and_clears_network_consent() {
        let root = tempdir().unwrap();
        let archived = root.path().join("old.sqlite");
        {
            let old = rusqlite::Connection::open(&archived).unwrap();
            old.execute_batch(super::USER_SCHEMA).unwrap();
            old.execute_batch(
                r#"INSERT INTO profile(id,preferred_roles_json,skills_json,created_at,updated_at)
                   VALUES(1,'["Designer"]','["Figma"]','2026-01-05','2026-01-05');
                   INSERT INTO shortlist(job_id,catalog_version,saved_at)
                   VALUES(209,'1','2026-01-05T00:00:00Z');
                   INSERT INTO settings VALUES ('app',
                    '{"syncAuto":true,"checkUpdates":true,"notifyReminders":true,"notifyNewMatches":true}',
                    '2026-01-05T00:00:00Z');"#,
            ).unwrap();
        }
        let archive = root.path().join("old.gmjbackup");
        let snapshot = crate::backup::create_backup(&archived, &archive).unwrap();
        assert_eq!(snapshot.manifest.user_schema_version, 1);
        let current = root.path().join("user.sqlite");
        let new = UserStore::for_test(current.clone());
        new.set_setting("marker", &serde_json::json!("newer"))
            .unwrap();
        crate::backup::restore_backup(&archive, &current, &snapshot.manifest.database_sha256)
            .unwrap();
        for _ in 0..2 {
            let db = new.connection().unwrap();
            assert_eq!(
                super::user_schema_version(&db).unwrap().as_deref(),
                Some("2")
            );
            let n: i64 = db
                .query_row(
                    "SELECT count(*) FROM applications WHERE job_id=209",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(n, 1);
            assert_eq!(new.get_profile().unwrap().unwrap().skills, vec!["Figma"]);
            let settings = crate::services::load_settings(&new);
            assert!(
                !settings.sync_auto
                    && !settings.check_updates
                    && !settings.notify_reminders
                    && !settings.notify_new_matches
            );
        }
        let previous = UserStore::for_test(current.with_extension("sqlite.before-restore"));
        assert_eq!(
            previous.get_setting("marker").unwrap(),
            Some(serde_json::json!("newer"))
        );
    }

    #[test]
    fn v1_database_with_data_migrates_to_v2_after_a_backup() {
        let directory = tempdir().expect("temporary directory should exist");
        let path = directory.path().join("user.sqlite");
        {
            let connection = rusqlite::Connection::open(&path).expect("v1 database");
            connection
                .execute_batch(super::USER_SCHEMA)
                .expect("v1 schema");
            connection
                .execute_batch(
                    r#"
                    INSERT INTO profile (id, preferred_roles_json, skills_json, remote_modes_json, created_at, updated_at)
                    VALUES (1, '["Data Analyst"]', '["SQL","Tableau"]', '["remote"]', '2026-08-01T00:00:00Z', '2026-08-01T00:00:00Z');
                    INSERT INTO shortlist (job_id, catalog_version, saved_at) VALUES
                      (11, '1', '2026-08-02T00:00:00Z'), (12, '1', '2026-08-03T00:00:00Z');
                    "#,
                )
                .expect("v1 rows");
        }
        let store = UserStore::for_test(path.clone());
        let profile = store
            .get_profile()
            .expect("migrated")
            .expect("profile kept");
        assert_eq!(profile.skills, vec!["SQL", "Tableau"]);
        assert_eq!(profile.years_experience, None);
        assert!(
            directory.path().join(super::PRE_MIGRATION_BACKUP).is_file(),
            "backup written before migrating"
        );
        let records = store.list_shortlist().expect("shortlist from applications");
        assert_eq!(records.len(), 2);
        let connection = store.connection().expect("v2 connection");
        let version: String = connection
            .query_row(
                "SELECT value FROM user_meta WHERE key = 'schema_version'",
                [],
                |row| row.get(0),
            )
            .expect("version");
        assert_eq!(version, "2");
        assert_eq!(
            crate::workspace::pending_snapshots(&connection)
                .expect("pending")
                .len(),
            2
        );
        // A second open is a no-op.
        UserStore::for_test(path).get_profile().expect("reopen");
    }

    #[test]
    fn schema_version_one_initializes_the_complete_public_user_schema() {
        let directory = tempdir().expect("temporary directory should exist");
        let path = directory.path().join("user.sqlite");
        let store = UserStore::for_test(path.clone());
        store.get_profile().expect("schema should initialize");
        let connection = rusqlite::Connection::open(path).expect("database should reopen");
        let mut statement = connection
            .prepare(
                "SELECT name FROM sqlite_schema
                 WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
                 ORDER BY name",
            )
            .expect("schema query should prepare");
        let tables = statement
            .query_map([], |row| row.get::<_, String>(0))
            .expect("schema query should run")
            .collect::<Result<Vec<_>, _>>()
            .expect("schema rows should decode");
        assert_eq!(
            tables,
            vec![
                "alerts",
                "application_events",
                "application_notes",
                "applications",
                "chat_messages",
                "conversation_memory",
                "conversations",
                "emmy_documents",
                "interviews",
                "match_cache",
                "profile",
                "provider_health",
                "recent_searches",
                "reminders",
                "resumes",
                "saved_searches",
                "settings",
                "shortlist",
                "user_meta",
            ]
        );
    }

    #[test]
    fn conversation_memory_is_written_atomically_with_an_assistant_response() {
        let directory = tempdir().expect("temporary directory should exist");
        let path = directory.path().join("user.sqlite");
        let store = UserStore::for_test(path.clone());
        let conversation = store
            .create_conversation()
            .expect("conversation should initialize");
        let conversation_id = conversation.conversation.id;
        let assistant = |text: &str| EmmyMessageContent::Assistant {
            text: text.to_owned(),
            job_cards: Vec::new(),
            quick_replies: Vec::new(),
            comparison: None,
        };

        store
            .append_emmy_response(
                &conversation_id,
                assistant("Первый ответ"),
                "Пользователь предпочитает удалённую работу.",
            )
            .expect("assistant response and memory should save");
        assert_eq!(
            store
                .load_conversation_memory(&conversation_id)
                .expect("memory should load")
                .as_deref(),
            Some("Пользователь предпочитает удалённую работу.")
        );

        let oversized = "x".repeat(MAX_CONVERSATION_MEMORY_LENGTH + 1);
        assert_eq!(
            store
                .append_emmy_response(&conversation_id, assistant("Невалидный ответ"), &oversized,),
            Err(IpcError::InvalidQuery)
        );
        let reopened = UserStore::for_test(path);
        assert_eq!(
            reopened
                .load_conversation_memory(&conversation_id)
                .expect("previous memory should survive reopen")
                .as_deref(),
            Some("Пользователь предпочитает удалённую работу.")
        );
        assert_eq!(
            reopened
                .load_conversation(&conversation_id)
                .expect("conversation should remain readable")
                .messages
                .len(),
            1
        );
    }

    #[test]
    fn conversation_limit_keeps_the_newest_messages_in_chronological_order() {
        let directory = tempdir().expect("temporary directory should exist");
        let path = directory.path().join("user.sqlite");
        let store = UserStore::for_test(path.clone());
        let conversation = store
            .create_conversation()
            .expect("conversation should initialize");
        let mut connection = rusqlite::Connection::open(path).expect("database should reopen");
        let transaction = connection
            .transaction()
            .expect("fixture transaction should start");
        for index in 0..=MAX_CONVERSATION_MESSAGES {
            transaction
                .execute(
                    "INSERT INTO chat_messages (
                       id, conversation_id, role, content_json, created_at
                     ) VALUES (?1, ?2, 'user', ?3, ?4)",
                    rusqlite::params![
                        format!("{index:032x}"),
                        conversation.conversation.id,
                        serde_json::json!({
                            "type": "user",
                            "text": format!("message-{index}")
                        })
                        .to_string(),
                        format!("2026-08-01T00:00:{index:04}Z")
                    ],
                )
                .expect("fixture message should insert");
        }
        transaction.commit().expect("fixture should commit");

        let loaded = store
            .load_conversation(&conversation.conversation.id)
            .expect("conversation should load");
        assert_eq!(loaded.messages.len(), MAX_CONVERSATION_MESSAGES);
        let text = |index: usize| match &loaded.messages[index].content {
            EmmyMessageContent::User { text } => text.as_str(),
            _ => panic!("user message expected"),
        };
        assert_eq!(text(0), "message-1");
        assert_eq!(text(MAX_CONVERSATION_MESSAGES - 1), "message-500");
    }

    #[test]
    fn foreign_file_is_not_initialized_or_rewritten() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("user.sqlite");
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE unrelated (x); INSERT INTO unrelated VALUES (7)")
            .unwrap();
        drop(db);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(
            UserStore::for_test(path.clone()).get_profile(),
            Err(IpcError::UserDataUnavailable)
        );
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn concurrent_upgrade_protects_a_settings_only_profile_before_any_ddl() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("user.sqlite");
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(super::USER_SCHEMA).unwrap();
        db.execute_batch("INSERT INTO settings VALUES ('app','{}','2026-01-02T00:00:00Z')")
            .unwrap();
        drop(db);
        let threads = (0..5)
            .map(|_| {
                let store = UserStore::for_test(path.clone());
                std::thread::spawn(move || store.get_setting("app"))
            })
            .collect::<Vec<_>>();
        for t in threads {
            assert_eq!(t.join().unwrap().unwrap(), Some(serde_json::json!({})));
        }
        let snapshot =
            rusqlite::Connection::open(dir.path().join(super::PRE_MIGRATION_BACKUP)).unwrap();
        assert_eq!(
            super::user_schema_version(&snapshot).unwrap().as_deref(),
            Some("1")
        );
        assert!(!super::table_has_column(&snapshot, "profile", "headline").unwrap());
        assert_eq!(
            std::fs::read_dir(dir.path())
                .unwrap()
                .flatten()
                .filter(|e| e
                    .file_name()
                    .to_string_lossy()
                    .starts_with("user.pre-v2-backup"))
                .count(),
            1
        );
    }

    #[test]
    fn unknown_schema_version_fails_closed() {
        let directory = tempdir().expect("temporary directory should exist");
        let path = directory.path().join("user.sqlite");
        let store = UserStore::for_test(path.clone());
        store.get_profile().expect("schema should initialize");
        let connection = rusqlite::Connection::open(path).expect("database should reopen");
        connection
            .execute(
                "UPDATE user_meta SET value = '999' WHERE key = 'schema_version'",
                [],
            )
            .expect("fixture should update");
        assert_eq!(store.get_profile(), Err(IpcError::UserDataUnavailable));
    }
}
