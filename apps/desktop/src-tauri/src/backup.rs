//! Backups, restore and data export for the user database.
//!
//! A backup is a zip archive with a consistent SQLite snapshot (`VACUUM INTO`)
//! and a manifest carrying the schema version and a SHA-256 of the snapshot.
//! Restore verifies the archive, checks the database before swapping it in and
//! keeps the replaced database next to the new one. The job library is not part
//! of a backup: it is rebuilt from the bundled snapshot and synced again, and
//! applications keep their own copy of the vacancy facts.

use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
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
    let temporary = staging.path().join("archive.zip");
    {
        let mut writer = ZipWriter::new(File::create(&temporary).map_err(io)?);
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
    if destination.exists() {
        fs::remove_file(destination).map_err(io)?;
    }
    fs::rename(&temporary, destination)
        .or_else(|_| fs::copy(&temporary, destination).map(|_| ()))
        .map_err(io)?;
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

fn read_manifest(archive: &mut ZipArchive<File>) -> Result<BackupManifest, IpcError> {
    let mut entry = archive
        .by_name("manifest.json")
        .map_err(|_| IpcError::InvalidQuery)?;
    if entry.size() > 64 * 1024 {
        return Err(IpcError::InvalidQuery);
    }
    let mut text = String::new();
    entry
        .read_to_string(&mut text)
        .map_err(|_| IpcError::InvalidQuery)?;
    let manifest: BackupManifest =
        serde_json::from_str(&text).map_err(|_| IpcError::InvalidQuery)?;
    if manifest.format != BACKUP_FORMAT
        || manifest.format_version != BACKUP_FORMAT_VERSION
        || manifest.user_schema_version == 0
        || manifest.user_schema_version > MAX_SUPPORTED_USER_SCHEMA
        || manifest.database_bytes > MAX_BACKUP_DB_BYTES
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
/// kept as `user.sqlite.before-restore`. Returns the restored manifest.
pub(crate) fn restore_backup(backup: &Path, user_db: &Path) -> Result<BackupManifest, IpcError> {
    let file = File::open(backup).map_err(|_| IpcError::NotFound)?;
    let mut archive = ZipArchive::new(file).map_err(|_| IpcError::InvalidQuery)?;
    let manifest = read_manifest(&mut archive)?;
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
            &mut entry.by_ref().take(MAX_BACKUP_DB_BYTES + 1),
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
    let (schema, _, _, _) = inspect_database(&extracted).map_err(|_| IpcError::InvalidQuery)?;
    if schema != manifest.user_schema_version {
        return Err(IpcError::InvalidQuery);
    }
    // Fold the live WAL into the current database before moving it aside.
    if user_db.is_file() {
        if let Ok(connection) = Connection::open(user_db) {
            let _ = connection.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        }
        let previous = user_db.with_extension("sqlite.before-restore");
        if previous.exists() {
            fs::remove_file(&previous).map_err(io)?;
        }
        fs::rename(user_db, &previous).map_err(io)?;
    }
    for suffix in ["-wal", "-shm"] {
        let _ = fs::remove_file(PathBuf::from(format!("{}{suffix}", user_db.display())));
    }
    fs::rename(&extracted, user_db).map_err(io)?;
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
                .is_some_and(|name| name.starts_with("auto-") && name.ends_with(BACKUP_EXTENSION))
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
                    "content": serde_json::from_str::<serde_json::Value>(&row.get::<_, String>(4)?).unwrap_or(serde_json::Value::Null),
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
    let needs_quotes =
        value.contains([',', '"', '\n', '\r']) || value.starts_with(['=', '+', '-', '@']);
    // Prefix formula-like cells so spreadsheet apps never execute them.
    let safe = if value.starts_with(['=', '+', '-', '@']) {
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
        auto_backup, create_backup, export_applications_csv, export_json, inspect_backup,
        list_backups, restore_backup,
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
        let restored = restore_backup(&archive, &user).expect("restore");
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
        create_backup(&user, &archive).expect("backup");
        let mut bytes = fs::read(&archive).expect("read");
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xff;
        let corrupted = directory.path().join("b.gmjbackup");
        fs::write(&corrupted, bytes).expect("write");
        assert!(restore_backup(&corrupted, &user).is_err());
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
