//! Backups, restore and data export for the user database.
//!
//! A backup is a zip archive with a consistent SQLite snapshot (`VACUUM INTO`)
//! and a manifest carrying the schema version and a SHA-256 of the snapshot.
//! Restore verifies the archive, checks the database before swapping it in and
//! keeps the replaced database next to the new one. The job library is not part
//! of a backup: it is retained locally or populated by a separate sync, and
//! applications keep their own copy of the vacancy facts.

use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
};

use rusqlite::{
    backup::{Backup, StepResult},
    Connection, OpenFlags, OptionalExtension,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

use crate::{
    ipc::IpcError,
    timeutil::{now_rfc3339, parse_iso8601},
    workspace,
};

pub(crate) const BACKUP_EXTENSION: &str = "gmjbackup";
const BACKUP_FORMAT: &str = "givemejob-backup";
const BACKUP_FORMAT_VERSION: u32 = 1;
const MAX_BACKUP_DB_BYTES: u64 = 512 * 1024 * 1024;
const MAX_SUPPORTED_USER_SCHEMA: u32 = 2;
const AUTO_BACKUP_KEEP: usize = 7;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct BackupManifest {
    pub(crate) format: String,
    pub(crate) format_version: u32,
    pub(crate) app_version: String,
    pub(crate) user_schema_version: u32,
    pub(crate) created_at: String,
    pub(crate) database_sha256: String,
    pub(crate) database_bytes: u64,
    pub(crate) applications: u64,
    pub(crate) saved_searches: u64,
    pub(crate) has_profile: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BackupFile {
    pub(crate) path: String,
    pub(crate) file_name: String,
    pub(crate) bytes: u64,
    pub(crate) manifest: BackupManifest,
}

fn io(_: std::io::Error) -> IpcError {
    IpcError::UserDataUnavailable
}

fn sql(_: rusqlite::Error) -> IpcError {
    IpcError::UserDataUnavailable
}

fn count(connection: &Connection, table: &str) -> u64 {
    connection
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
            row.get::<_, i64>(0)
        })
        .optional()
        .ok()
        .flatten()
        .and_then(|value| u64::try_from(value).ok())
        .unwrap_or(0)
}

fn sha256_file(path: &Path) -> Result<(String, u64), IpcError> {
    let mut file = File::open(path).map_err(io)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 1024 * 1024];
    let mut total = 0_u64;
    loop {
        let read = file.read(&mut buffer).map_err(io)?;
        if read == 0 {
            break;
        }
        total += read as u64;
        hasher.update(&buffer[..read]);
    }
    Ok((format!("{:x}", hasher.finalize()), total))
}

/// Inspects a SQLite user database (schema version and integrity).
fn inspect_database(path: &Path) -> Result<(u32, u64, u64, bool), IpcError> {
    let connection =
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(sql)?;
    connection
        .execute_batch("PRAGMA trusted_schema = OFF; PRAGMA query_only = ON;")
        .map_err(sql)?;
    // Our profile uses data tables only. Refuse unknown executable schema
    // before a restored file reaches a writable workspace connection.
    if connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type IN ('trigger','view') OR upper(sql) LIKE 'CREATE VIRTUAL TABLE%')",
        [], |row| row.get::<_,bool>(0),
    ).map_err(sql)? {
        return Err(IpcError::InvalidQuery);
    }
    let check: String = connection
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .map_err(sql)?;
    if check != "ok" {
        return Err(IpcError::UserDataUnavailable);
    }
    let version: String = connection
        .query_row(
            "SELECT value FROM user_meta WHERE key = 'schema_version'",
            [],
            |row| row.get(0),
        )
        .map_err(sql)?;
    let version = version
        .parse::<u32>()
        .map_err(|_| IpcError::UserDataUnavailable)?;
    let has_profile = count(&connection, "profile") > 0;
    Ok((
        version,
        count(&connection, "applications"),
        count(&connection, "saved_searches"),
        has_profile,
    ))
}

/// Writes a backup archive of `user_db` to `destination`.
pub(crate) fn create_backup(user_db: &Path, destination: &Path) -> Result<BackupFile, IpcError> {
    if !user_db.is_file() {
        return Err(IpcError::NotFound);
    }
    if !has_extension(destination, BACKUP_EXTENSION) || destination == user_db {
        return Err(IpcError::InvalidQuery);
    }
    let parent = destination.parent().ok_or(IpcError::InvalidQuery)?;
    fs::create_dir_all(parent).map_err(io)?;
    let staging = tempfile::Builder::new()
        .prefix(".gmj-backup-")
        .tempdir_in(parent)
        .map_err(io)?;
    let snapshot = staging.path().join("user.sqlite");
    {
        let connection = Connection::open(user_db).map_err(sql)?;
        connection
            .busy_timeout(std::time::Duration::from_secs(5))
            .map_err(sql)?;
        connection
            .execute("VACUUM INTO ?1", [snapshot.to_string_lossy().to_string()])
            .map_err(sql)?;
    }
    let (schema, applications, saved_searches, has_profile) = inspect_database(&snapshot)?;
    let (sha256, bytes) = sha256_file(&snapshot)?;
    // Never write a backup that this application would refuse to restore.
    if !(1..=MAX_SUPPORTED_USER_SCHEMA).contains(&schema)
        || !(1..=MAX_BACKUP_DB_BYTES).contains(&bytes)
    {
        return Err(IpcError::InvalidQuery);
    }
    let manifest = BackupManifest {
        format: BACKUP_FORMAT.to_owned(),
        format_version: BACKUP_FORMAT_VERSION,
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        user_schema_version: schema,
        created_at: now_rfc3339(),
        database_sha256: sha256,
        database_bytes: bytes,
        applications,
        saved_searches,
        has_profile,
    };
    let mut temporary = NamedTempFile::new_in(parent).map_err(io)?;
    {
        let mut writer = ZipWriter::new(temporary.as_file_mut());
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        writer
            .start_file("manifest.json", options)
            .map_err(|_| IpcError::UserDataUnavailable)?;
        writer
            .write_all(&serde_json::to_vec_pretty(&manifest).map_err(|_| IpcError::Internal)?)
            .map_err(io)?;
        writer
            .start_file("user.sqlite", options)
            .map_err(|_| IpcError::UserDataUnavailable)?;
        let mut source = File::open(&snapshot).map_err(io)?;
        std::io::copy(&mut source, &mut writer).map_err(io)?;
        writer.finish().map_err(|_| IpcError::UserDataUnavailable)?;
    }
    temporary.as_file().sync_all().map_err(io)?;
    temporary
        .persist(destination)
        .map_err(|error| io(error.error))?;
    describe(destination, manifest)
}

fn describe(path: &Path, manifest: BackupManifest) -> Result<BackupFile, IpcError> {
    Ok(BackupFile {
        path: path.to_string_lossy().to_string(),
        file_name: path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default(),
        bytes: fs::metadata(path).map_err(io)?.len(),
        manifest,
    })
}

fn has_extension(path: &Path, expected: &str) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case(expected))
}

pub(crate) fn write_export(path: &Path, content: &str, extension: &str) -> Result<(), IpcError> {
    if !has_extension(path, extension) || !matches!(extension, "json" | "csv" | "ics") {
        return Err(IpcError::InvalidQuery);
    }
    let mut pending =
        NamedTempFile::new_in(path.parent().ok_or(IpcError::InvalidQuery)?).map_err(io)?;
    pending
        .write_all(content.as_bytes())
        .map_err(|_| IpcError::DiskFull)?;
    pending
        .as_file()
        .sync_all()
        .map_err(|_| IpcError::DiskFull)?;
    pending.persist(path).map_err(|error| io(error.error))?;
    Ok(())
}

fn read_manifest(archive: &mut ZipArchive<File>) -> Result<BackupManifest, IpcError> {
    if archive.len() != 2 || !archive.file_names().any(|name| name == "user.sqlite") {
        return Err(IpcError::InvalidQuery);
    }
    let entry = archive
        .by_name("manifest.json")
        .map_err(|_| IpcError::InvalidQuery)?;
    if entry.size() > 64 * 1024 {
        return Err(IpcError::InvalidQuery);
    }
    let mut text = String::new();
    entry
        .take(64 * 1024 + 1)
        .read_to_string(&mut text)
        .map_err(|_| IpcError::InvalidQuery)?;
    if text.len() > 64 * 1024 {
        return Err(IpcError::InvalidQuery);
    }
    let manifest: BackupManifest =
        serde_json::from_str(&text).map_err(|_| IpcError::InvalidQuery)?;
    if manifest.format != BACKUP_FORMAT
        || manifest.format_version != BACKUP_FORMAT_VERSION
        || manifest.user_schema_version == 0
        || manifest.user_schema_version > MAX_SUPPORTED_USER_SCHEMA
        || !(1..=MAX_BACKUP_DB_BYTES).contains(&manifest.database_bytes)
        || manifest.database_sha256.len() != 64
        || !manifest
            .database_sha256
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
        || parse_iso8601(&manifest.created_at).is_none()
    {
        return Err(IpcError::InvalidQuery);
    }
    Ok(manifest)
}

pub(crate) fn inspect_backup(path: &Path) -> Result<BackupFile, IpcError> {
    let file = File::open(path).map_err(|_| IpcError::NotFound)?;
    let mut archive = ZipArchive::new(file).map_err(|_| IpcError::InvalidQuery)?;
    let manifest = read_manifest(&mut archive)?;
    describe(path, manifest)
}

/// Verifies `backup` and replaces `user_db` with it. The previous database is
/// kept as `user.sqlite.before-restore` (with a unique suffix when a recovery
/// file already exists). Returns the restored manifest.
pub(crate) fn restore_backup(
    backup: &Path,
    user_db: &Path,
    approved_sha256: &str,
) -> Result<BackupManifest, IpcError> {
    let file = File::open(backup).map_err(|_| IpcError::NotFound)?;
    let mut archive = ZipArchive::new(file).map_err(|_| IpcError::InvalidQuery)?;
    let manifest = read_manifest(&mut archive)?;
    if approved_sha256 != manifest.database_sha256 {
        return Err(IpcError::InvalidQuery);
    }
    let parent = user_db.parent().ok_or(IpcError::UserDataUnavailable)?;
    fs::create_dir_all(parent).map_err(io)?;
    let staging = tempfile::Builder::new()
        .prefix(".gmj-restore-")
        .tempdir_in(parent)
        .map_err(io)?;
    let extracted = staging.path().join("user.sqlite");
    {
        let mut entry = archive
            .by_name("user.sqlite")
            .map_err(|_| IpcError::InvalidQuery)?;
        if entry.size() != manifest.database_bytes {
            return Err(IpcError::InvalidQuery);
        }
        let mut output = File::create(&extracted).map_err(io)?;
        let copied = std::io::copy(
            &mut entry.by_ref().take(manifest.database_bytes + 1),
            &mut output,
        )
        .map_err(io)?;
        if copied != manifest.database_bytes {
            return Err(IpcError::InvalidQuery);
        }
        output.sync_all().map_err(io)?;
    }
    let (sha256, _) = sha256_file(&extracted)?;
    if sha256 != manifest.database_sha256 {
        return Err(IpcError::InvalidQuery);
    }
    let metadata = inspect_database(&extracted).map_err(|_| IpcError::InvalidQuery)?;
    if metadata
        != (
            manifest.user_schema_version,
            manifest.applications,
            manifest.saved_searches,
            manifest.has_profile,
        )
    {
        return Err(IpcError::InvalidQuery);
    }
    crate::user::prepare_restored_database(&extracted).map_err(|_| IpcError::InvalidQuery)?;
    let source =
        Connection::open_with_flags(&extracted, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(sql)?;
    let existing = user_db.is_file();
    let mut destination = Connection::open(user_db).map_err(sql)?;
    destination
        .busy_timeout(std::time::Duration::from_millis(300))
        .map_err(sql)?;
    if existing {
        // VACUUM includes committed WAL pages without discarding a live
        // writer's sidecar. The rollback copy is complete before we restore.
        let previous = user_db.with_extension("sqlite.before-restore");
        let pending = tempfile::Builder::new()
            .prefix("user.sqlite.before-restore-")
            .tempfile_in(parent)
            .map_err(io)?
            .into_temp_path();
        destination
            .execute("VACUUM INTO ?1", [pending.to_string_lossy().to_string()])
            .map_err(sql)?;
        let (schema, ..) = inspect_database(&pending)?;
        if !(1..=MAX_SUPPORTED_USER_SCHEMA).contains(&schema) {
            // Restoring an older archive must not silently downgrade a profile
            // that this version of the application cannot open.
            return Err(IpcError::UserDataUnavailable);
        }
        // SQLite can still return Busy below. Preserve prior recovery points
        // and make this copy durable before attempting any replacement.
        if previous.try_exists().map_err(io)? {
            pending.keep().map_err(|error| io(error.error))?;
        } else {
            pending
                .persist_noclobber(previous)
                .map_err(|error| io(error.error))?;
        }
    }
    // SQLite owns the destination transaction, including WAL/SHM. On any
    // busy/locked/IO error, dropping an unfinished backup rolls back the
    // partial copy. Never unlink an active DB or replace its files by hand.
    let transfer = Backup::new(&source, &mut destination).map_err(sql)?;
    if !matches!(transfer.step(-1).map_err(sql)?, StepResult::Done) {
        return Err(IpcError::UserDataUnavailable);
    }
    drop(transfer);
    Ok(manifest)
}

/// Writes a daily automatic backup into `directory` and keeps the newest seven.
pub(crate) fn auto_backup(
    user_db: &Path,
    directory: &Path,
) -> Result<Option<BackupFile>, IpcError> {
    if !user_db.is_file() {
        return Ok(None);
    }
    fs::create_dir_all(directory).map_err(io)?;
    let today = now_rfc3339()[..10].replace('-', "");
    let target = directory.join(format!("auto-{today}.{BACKUP_EXTENSION}"));
    if target.exists() {
        return Ok(None);
    }
    let created = create_backup(user_db, &target)?;
    let mut existing = fs::read_dir(directory)
        .map_err(io)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_prefix("auto-"))
                .and_then(|name| name.strip_suffix(".gmjbackup"))
                .is_some_and(|day| {
                    day.len() == 8
                        && day.bytes().all(|b| b.is_ascii_digit())
                        && inspect_backup(path).is_ok_and(|file| {
                            file.manifest.created_at[..10].replace('-', "") == day
                        })
                })
        })
        .collect::<Vec<_>>();
    existing.sort();
    while existing.len() > AUTO_BACKUP_KEEP {
        let oldest = existing.remove(0);
        let _ = fs::remove_file(oldest);
    }
    Ok(Some(created))
}

pub(crate) fn list_backups(directory: &Path) -> Vec<BackupFile> {
    let mut files = fs::read_dir(directory)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    path.extension().and_then(|value| value.to_str()) == Some(BACKUP_EXTENSION)
                })
                .filter_map(|path| inspect_backup(&path).ok())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    files.sort_by(|left, right| right.manifest.created_at.cmp(&left.manifest.created_at));
    files
}

// A portable export is a user's journal, not another job feed. Unlike a
// private database backup, do not copy embedded vacancy records from older
// Studio document formats. Document prose and the user's answers remain.
fn portable_document(text: &str) -> serde_json::Value {
    use serde_json::Value;

    fn remove_attachments(value: &mut Value) {
        match value {
            Value::Array(items) => items.iter_mut().for_each(remove_attachments),
            Value::Object(fields) => {
                fields.retain(|name, _| {
                    !matches!(
                        name.replace('_', "").to_ascii_lowercase().as_str(),
                        "job"
                            | "jobs"
                            | "jobsnapshot"
                            | "jobsummary"
                            | "jobdetail"
                            | "jobdescription"
                            | "jobcards"
                            | "vacancy"
                            | "vacancies"
                            | "vacancytext"
                            | "vacancydescription"
                            | "listing"
                            | "listings"
                            | "description"
                            | "descriptiontext"
                            | "descriptionexcerpt"
                            | "rawlisting"
                            | "rawjob"
                            | "comparison"
                            | "toolresult"
                    )
                });
                fields.values_mut().for_each(remove_attachments);
            }
            _ => {}
        }
    }

    let mut content = serde_json::from_str(text).unwrap_or(Value::Null);
    remove_attachments(&mut content);
    content
}

/// Portable JSON export of everything the user created.
pub(crate) fn export_json(connection: &Connection) -> Result<serde_json::Value, IpcError> {
    let applications = workspace::list_applications(connection, true)?;
    let mut detailed = Vec::new();
    for application in &applications {
        detailed.push(workspace::application_detail(connection, &application.id)?);
    }
    let profile: Option<serde_json::Value> = connection
        .query_row(
            "SELECT json_object('preferredRoles', json(preferred_roles_json), 'seniority', seniority,
               'skills', json(skills_json), 'country', country, 'city', city, 'remoteModes', json(remote_modes_json),
               'salaryMinUsdYear', salary_min_usd_year, 'yearsExperience', years_experience, 'headline', headline,
               'updatedAt', updated_at) FROM profile WHERE id = 1",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(sql)?
        .and_then(|text| serde_json::from_str(&text).ok());
    let resumes = {
        let mut statement = connection
            .prepare("SELECT id, file_name, format, imported_at, text, parsed_json FROM resumes ORDER BY imported_at")
            .map_err(sql)?;
        let rows = statement
            .query_map([], |row| {
                Ok(serde_json::json!({
                    "id": row.get::<_, String>(0)?,
                    "fileName": row.get::<_, String>(1)?,
                    "format": row.get::<_, String>(2)?,
                    "importedAt": row.get::<_, String>(3)?,
                    "text": row.get::<_, String>(4)?,
                    "parsed": serde_json::from_str::<serde_json::Value>(&row.get::<_, String>(5)?).unwrap_or(serde_json::Value::Null),
                }))
            })
            .map_err(sql)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql)?;
        rows
    };
    let documents = {
        let mut statement = connection
            .prepare("SELECT id, kind, job_id, title, content_json, created_at FROM emmy_documents ORDER BY created_at")
            .map_err(sql)?;
        let rows = statement
            .query_map([], |row| {
                Ok(serde_json::json!({
                    "id": row.get::<_, String>(0)?,
                    "kind": row.get::<_, String>(1)?,
                    "jobId": row.get::<_, Option<i64>>(2)?,
                    "title": row.get::<_, String>(3)?,
                    "content": portable_document(&row.get::<_, String>(4)?),
                    "createdAt": row.get::<_, String>(5)?,
                }))
            })
            .map_err(sql)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql)?;
        rows
    };
    Ok(serde_json::json!({
        "format": "givemejob-export",
        "formatVersion": 1,
        "appVersion": env!("CARGO_PKG_VERSION"),
        "exportedAt": now_rfc3339(),
        "profile": profile,
        "applications": detailed,
        "savedSearches": workspace::list_saved_searches(connection)?,
        "resumes": resumes,
        "emmyDocuments": documents,
    }))
}

fn csv_cell(value: &str) -> String {
    let formula = value
        .trim_start_matches(|c: char| c.is_whitespace() || c.is_control() || c == '\u{feff}')
        .starts_with(['=', '+', '-', '@']);
    let needs_quotes = value.contains([',', '"', '\n', '\r', '\t']) || formula;
    // Spreadsheet programs may skip leading whitespace before formulas.
    let safe = if formula {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    if needs_quotes {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

pub(crate) fn export_applications_csv(connection: &Connection) -> Result<String, IpcError> {
    let mut lines = vec!["company,title,stage,location,salary,source,source_url,created_at,applied_at,next_interview,archived".to_owned()];
    for application in workspace::list_applications(connection, true)? {
        lines.push(
            [
                application.company.as_str(),
                application.title.as_str(),
                application.stage.as_str(),
                application.location.as_str(),
                application.salary_text.as_deref().unwrap_or_default(),
                application.source.as_deref().unwrap_or_default(),
                application.source_url.as_deref().unwrap_or_default(),
                application.created_at.as_str(),
                application.applied_at.as_deref().unwrap_or_default(),
                application.next_interview_at.as_deref().unwrap_or_default(),
                if application.archived { "yes" } else { "no" },
            ]
            .iter()
            .map(|value| csv_cell(value))
            .collect::<Vec<_>>()
            .join(","),
        );
    }
    Ok(format!("\u{feff}{}\r\n", lines.join("\r\n")))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{
        auto_backup, count, create_backup, csv_cell, export_applications_csv, export_json,
        inspect_backup, list_backups, restore_backup, write_export,
    };
    use crate::{
        user::UserStore,
        workspace::{create_application, JobSnapshot, Stage},
    };

    fn seeded_store(path: &std::path::Path) -> UserStore {
        let store = UserStore::for_test(path.to_path_buf());
        let connection = store.connection().expect("connection");
        create_application(
            &connection,
            Some(7),
            &JobSnapshot {
                title: "=HYPERLINK(\"x\")".to_owned(),
                company: "Acme, Inc.".to_owned(),
                location: "Berlin".to_owned(),
                source: None,
                source_url: None,
                salary_text: None,
            },
            Stage::Applied,
        )
        .expect("application");
        store
    }

    #[test]
    fn portable_journal_excludes_ad_payloads_and_keeps_notes_and_private_history() {
        use crate::{documents, workspace};
        let directory = tempfile::tempdir().unwrap();
        let store = seeded_store(&directory.path().join("user.sqlite"));
        let connection = store.connection().unwrap();
        let application = workspace::list_applications(&connection, true)
            .unwrap()
            .remove(0);
        workspace::add_note(&connection, &application.id, "personal follow-up").unwrap();
        let original = serde_json::json!({
            "jobId": "7", "questions": [{"id":"q1","question":"What did you build?"}],
            "job": { "source":"himalayas", "description":"private-ad-payload" },
            "answers": [{"questionId":"q1", "answer":"my own work", "feedback":{
                "verdict":"practical", "description_excerpt":"private-ad-payload",
                "jobCards":[{"title":"private-ad-payload"}]
            }}]
        });
        let doc = documents::save_document(
            &connection,
            documents::DocumentKind::InterviewSession,
            Some(7),
            "Practice",
            &original,
        )
        .unwrap();
        let export = export_json(&connection).unwrap();
        let text = export.to_string();
        assert!(!text.contains("private-ad-payload"));
        assert!(
            text.contains("personal follow-up")
                && text.contains("my own work")
                && text.contains("practical")
        );
        assert_eq!(export["emmyDocuments"][0]["content"]["jobId"], "7");
        assert_eq!(
            documents::get_document(&connection, &doc.id)
                .unwrap()
                .content,
            original
        );
    }

    #[test]
    fn restore_does_not_overwrite_a_newer_profile_or_its_previous_recovery_copy() {
        let directory = tempfile::tempdir().unwrap();
        let archive = directory.path().join("source.gmjbackup");
        let seed = directory.path().join("source.sqlite");
        seeded_store(&seed);
        let approved = create_backup(&seed, &archive).unwrap();

        let target = directory.path().join("user.sqlite");
        let store = seeded_store(&target);
        let prior = target.with_extension("sqlite.before-restore");
        std::fs::write(&prior, b"existing local recovery file").unwrap();
        {
            let db = store.connection().unwrap();
            db.execute_batch(
                "UPDATE user_meta SET value='99' WHERE key='schema_version';
                 CREATE TABLE later_version_state (value TEXT) STRICT;
                 INSERT INTO later_version_state VALUES ('local-only work');",
            )
            .unwrap();
        }
        assert!(restore_backup(&archive, &target, &approved.manifest.database_sha256).is_err());
        let db = rusqlite::Connection::open(&target).unwrap();
        let saved: String = db
            .query_row("SELECT value FROM later_version_state", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(saved, "local-only work");
        assert_eq!(
            std::fs::read(&prior).unwrap(),
            b"existing local recovery file"
        );
    }

    #[test]
    fn busy_restore_does_not_discard_the_previous_recovery_copy() {
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join("user.sqlite");
        let store = seeded_store(&user);
        let archive = dir.path().join("restore.gmjbackup");
        let snapshot = create_backup(&user, &archive).unwrap();
        let previous = user.with_extension("sqlite.before-restore");
        std::fs::copy(&user, &previous).unwrap();
        let saved = std::fs::read(&previous).unwrap();
        store
            .set_setting("marker", &serde_json::json!("changed"))
            .unwrap();
        let mut db = store.connection().unwrap();
        let tx = db.transaction().unwrap();
        tx.execute("UPDATE settings SET value_json='42' WHERE key='marker'", [])
            .unwrap();
        assert!(restore_backup(&archive, &user, &snapshot.manifest.database_sha256).is_err());
        assert!(
            std::fs::read(&previous).unwrap() == saved,
            "prior recovery point changed after a failed restore"
        );
        tx.commit().unwrap();
        assert_eq!(
            store.get_setting("marker").unwrap(),
            Some(serde_json::json!(42))
        );
    }

    #[test]
    fn backup_round_trip_restores_and_keeps_the_previous_database() {
        let directory = tempfile::tempdir().expect("temp");
        let user = directory.path().join("data").join("user.sqlite");
        let store = seeded_store(&user);
        let archive = directory.path().join("export").join("mine.gmjbackup");
        let created = create_backup(&user, &archive).expect("backup");
        assert_eq!(created.manifest.applications, 1);
        assert_eq!(created.manifest.user_schema_version, 2);
        assert_eq!(
            inspect_backup(&archive).expect("inspect").manifest,
            created.manifest
        );

        // Change data after the backup, then restore.
        let connection = store.connection().expect("connection");
        connection
            .execute("DELETE FROM applications", [])
            .expect("delete");
        drop(connection);
        let restored =
            restore_backup(&archive, &user, &created.manifest.database_sha256).expect("restore");
        assert_eq!(restored.applications, 1);
        let connection = store.connection().expect("reopen");
        let count: i64 = connection
            .query_row("SELECT count(*) FROM applications", [], |row| row.get(0))
            .expect("count");
        assert_eq!(count, 1);
        assert!(user.with_extension("sqlite.before-restore").is_file());
    }

    #[test]
    fn tampered_or_foreign_archives_are_rejected() {
        let directory = tempfile::tempdir().expect("temp");
        let user = directory.path().join("user.sqlite");
        seeded_store(&user);
        let archive = directory.path().join("a.gmjbackup");
        let original = create_backup(&user, &archive).expect("backup");
        let mut bytes = fs::read(&archive).expect("read");
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xff;
        let corrupted = directory.path().join("b.gmjbackup");
        fs::write(&corrupted, bytes).expect("write");
        assert!(restore_backup(&corrupted, &user, &original.manifest.database_sha256).is_err());
        fs::write(directory.path().join("c.gmjbackup"), b"not a zip").expect("write");
        assert!(inspect_backup(&directory.path().join("c.gmjbackup")).is_err());
        // The live database is untouched by failed restores.
        let store = UserStore::for_test(user.clone());
        assert_eq!(
            crate::workspace::list_applications(&store.connection().expect("c"), true)
                .expect("list")
                .len(),
            1
        );
    }

    #[test]
    fn restore_is_pinned_to_previewed_content_and_does_not_consent_to_network_calls() {
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join("user.sqlite");
        let store = seeded_store(&user);
        let archive = dir.path().join("profile.gmjbackup");
        let first = create_backup(&user, &archive).unwrap();
        store.set_setting("app",&serde_json::json!({"syncAuto":true,"checkUpdates":true,"notifyReminders":true,"onboardingCompleted":true})).unwrap();
        let second = create_backup(&user, &archive).unwrap();
        assert!(restore_backup(&archive, &user, &first.manifest.database_sha256).is_err());
        assert!(!user.with_extension("sqlite.before-restore").exists());
        restore_backup(&archive, &user, &second.manifest.database_sha256).unwrap();
        let settings = crate::services::load_settings(&store);
        assert!(settings.onboarding_completed);
        assert!(
            !settings.sync_auto
                && !settings.check_updates
                && !settings.notify_reminders
                && !settings.notify_new_matches
        );
    }

    #[test]
    fn restore_failure_does_not_lose_committed_or_pending_rows() {
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join("user.sqlite");
        let store = seeded_store(&user);
        let archive = dir.path().join("restore.gmjbackup");
        let snapshot = create_backup(&user, &archive).unwrap();
        store
            .set_setting("marker", &serde_json::json!("old"))
            .unwrap();
        let mut connection = store.connection().unwrap();
        let writer = connection.transaction().unwrap();
        writer
            .execute(
                "UPDATE settings SET value_json='123' WHERE key='marker'",
                [],
            )
            .unwrap();
        assert!(restore_backup(&archive, &user, &snapshot.manifest.database_sha256).is_err());
        assert_eq!(
            store.get_setting("marker").unwrap(),
            Some(serde_json::json!("old"))
        );
        writer.commit().unwrap();
        assert_eq!(
            store.get_setting("marker").unwrap(),
            Some(serde_json::json!(123))
        );
        assert_eq!(count(&connection, "applications"), 1);
    }

    #[test]
    fn restore_rejects_matching_hash_with_an_incomplete_schema() {
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join("user.sqlite");
        let store = seeded_store(&user);
        let other = dir.path().join("incomplete.sqlite");
        let db = seeded_store(&other).connection().unwrap();
        db.execute("DROP TABLE resumes", []).unwrap();
        drop(db);
        let archive = dir.path().join("other.gmjbackup");
        let snapshot = create_backup(&other, &archive).unwrap();
        assert!(restore_backup(&archive, &user, &snapshot.manifest.database_sha256).is_err());
        assert_eq!(count(&store.connection().unwrap(), "applications"), 1);
        assert!(!user.with_extension("sqlite.before-restore").exists());
    }

    #[test]
    fn exports_do_not_replace_an_unrelated_file_and_quote_whitespace_formulas() {
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join("user.sqlite");
        let _store = seeded_store(&user);
        let bytes = fs::read(&user).unwrap();
        assert!(write_export(&user, "hello", "csv").is_err());
        assert!(create_backup(&user, &user).is_err());
        assert_eq!(fs::read(user).unwrap(), bytes);
        for text in ["  =1+2", "\t+1", " \r-42", "\u{feff}@test"] {
            assert!(csv_cell(text).starts_with("\"'"));
        }
        let csv = dir.path().join("my.csv");
        write_export(&csv, "one", "csv").unwrap();
        write_export(&csv, "two", "csv").unwrap();
        assert_eq!(fs::read_to_string(csv).unwrap(), "two");
    }

    #[test]
    fn automatic_backups_are_daily_and_exports_are_safe() {
        let directory = tempfile::tempdir().expect("temp");
        let user = directory.path().join("user.sqlite");
        let store = seeded_store(&user);
        let backups = directory.path().join("backups");
        assert!(auto_backup(&user, &backups).expect("auto").is_some());
        assert!(
            auto_backup(&user, &backups).expect("again").is_none(),
            "one per day"
        );
        assert_eq!(list_backups(&backups).len(), 1);
        let connection = store.connection().expect("connection");
        let json = export_json(&connection).expect("json");
        assert_eq!(json["applications"].as_array().map(Vec::len), Some(1));
        let csv = export_applications_csv(&connection).expect("csv");
        assert!(csv.contains("\"Acme, Inc.\""));
        assert!(
            csv.contains("\"'=HYPERLINK(\"\"x\"\")\""),
            "formula cells are neutralised: {csv}"
        );
    }
}
