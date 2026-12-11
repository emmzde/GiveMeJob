//! The live job library.
//!
//! v1 shipped a sealed, read-only catalog snapshot. v2 keeps that snapshot as the
//! offline seed and turns a copy of it into a writable library that the sync engine
//! keeps current: new vacancies are added, duplicates are linked to a primary
//! posting and vacancies that disappeared from their source are marked closed.
//! The `jobs`, `skills`, `job_skills` and `jobs_fts` tables keep the seed schema so
//! the search engine works unchanged; lifecycle data lives in `job_meta`.

pub(crate) mod fx;
pub(crate) mod ingest;

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Transaction};

use crate::{
    geo,
    skills::taxonomy,
    textutil::{normalize_company, normalize_key, normalize_title},
    timeutil::{now_rfc3339, now_unix, parse_iso8601, unix_to_rfc3339, DAY_SECONDS},
};

pub(crate) const LIBRARY_SCHEMA_VERSION: &str = "1";
pub(crate) const LIBRARY_CATALOG_VERSION: &str = "live-1";
pub(crate) const LIBRARY_FILE: &str = "library.sqlite";

/// A vacancy that has not been confirmed for this long and was posted earlier than
/// `STALE_AGE_DAYS` ago is shown as "possibly outdated".
const STALE_UNCONFIRMED_DAYS: i64 = 14;
const STALE_AGE_DAYS: i64 = 45;
/// Himalayas documents a 60-day listing lifetime (expiryDate = pubDate + 60 days).
pub(crate) const HIMALAYAS_LIFETIME_DAYS: i64 = 60;

const LIBRARY_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS library_meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS job_meta (
  job_id        INTEGER PRIMARY KEY,
  status        TEXT NOT NULL DEFAULT 'active',
  origin        TEXT NOT NULL,
  dedup_key     TEXT NOT NULL,
  duplicate_of  INTEGER,
  board_key     TEXT,
  first_seen_at TEXT NOT NULL,
  last_seen_at  TEXT,
  closed_at     TEXT,
  expires_at    TEXT,
  content_hash  TEXT,
  CHECK (status IN ('active', 'stale', 'closed')),
  CHECK (origin IN ('seed', 'sync'))
) STRICT;

CREATE INDEX IF NOT EXISTS job_meta_visible_idx ON job_meta (status, duplicate_of, job_id);
CREATE INDEX IF NOT EXISTS job_meta_dedup_idx ON job_meta (dedup_key);
CREATE INDEX IF NOT EXISTS job_meta_board_idx ON job_meta (board_key, status);
CREATE INDEX IF NOT EXISTS job_meta_first_seen_idx ON job_meta (first_seen_at DESC, job_id);
CREATE INDEX IF NOT EXISTS job_meta_duplicate_idx ON job_meta (duplicate_of);

CREATE TABLE IF NOT EXISTS sync_sources (
  id              TEXT PRIMARY KEY,
  kind            TEXT NOT NULL,
  board           TEXT,
  label           TEXT NOT NULL,
  enabled         INTEGER NOT NULL DEFAULT 1,
  origin          TEXT NOT NULL,
  added_at        TEXT NOT NULL,
  last_attempt_at TEXT,
  last_success_at TEXT,
  last_error      TEXT,
  last_added      INTEGER NOT NULL DEFAULT 0,
  last_updated    INTEGER NOT NULL DEFAULT 0,
  last_closed     INTEGER NOT NULL DEFAULT 0,
  cursor          TEXT,
  CHECK (kind IN ('himalayas', 'greenhouse', 'lever', 'ashby', 'arbeitnow', 'remoteok', 'jobicy')),
  CHECK (origin IN ('builtin', 'seed', 'user')),
  CHECK (enabled IN (0, 1))
) STRICT;

CREATE TABLE IF NOT EXISTS sync_runs (
  id              INTEGER PRIMARY KEY,
  trigger         TEXT NOT NULL,
  started_at      TEXT NOT NULL,
  finished_at     TEXT,
  status          TEXT NOT NULL,
  added           INTEGER NOT NULL DEFAULT 0,
  updated         INTEGER NOT NULL DEFAULT 0,
  closed          INTEGER NOT NULL DEFAULT 0,
  duplicates      INTEGER NOT NULL DEFAULT 0,
  sources_ok      INTEGER NOT NULL DEFAULT 0,
  sources_failed  INTEGER NOT NULL DEFAULT 0,
  CHECK (status IN ('running', 'completed', 'partial', 'failed', 'cancelled'))
) STRICT;

CREATE TABLE IF NOT EXISTS fx_rates (
  currency     TEXT PRIMARY KEY,
  usd_per_unit REAL NOT NULL,
  as_of        TEXT NOT NULL,
  provider     TEXT NOT NULL,
  CHECK (usd_per_unit > 0)
) STRICT;

CREATE TRIGGER IF NOT EXISTS jobs_fts_after_insert AFTER INSERT ON jobs BEGIN
  INSERT INTO jobs_fts(rowid, title, skills_text, company, location_text, description_text, search_aliases)
  VALUES (new.id, new.title, new.skills_text, new.company, new.location_text, new.description_text, new.search_aliases);
END;

CREATE TRIGGER IF NOT EXISTS jobs_fts_after_delete AFTER DELETE ON jobs BEGIN
  INSERT INTO jobs_fts(jobs_fts, rowid, title, skills_text, company, location_text, description_text, search_aliases)
  VALUES ('delete', old.id, old.title, old.skills_text, old.company, old.location_text, old.description_text, old.search_aliases);
END;

CREATE TRIGGER IF NOT EXISTS jobs_fts_after_update AFTER UPDATE OF title, skills_text, company, location_text, description_text, search_aliases ON jobs BEGIN
  INSERT INTO jobs_fts(jobs_fts, rowid, title, skills_text, company, location_text, description_text, search_aliases)
  VALUES ('delete', old.id, old.title, old.skills_text, old.company, old.location_text, old.description_text, old.search_aliases);
  INSERT INTO jobs_fts(rowid, title, skills_text, company, location_text, description_text, search_aliases)
  VALUES (new.id, new.title, new.skills_text, new.company, new.location_text, new.description_text, new.search_aliases);
END;
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LibraryFailure {
    Io,
    DiskFull,
    Corrupt,
    Unsupported,
}

pub(crate) type BuildProgress<'a> = dyn Fn(u8) + Send + Sync + 'a;

fn sql_error(_: rusqlite::Error) -> LibraryFailure {
    LibraryFailure::Corrupt
}

fn io_error(error: std::io::Error) -> LibraryFailure {
    if error.raw_os_error() == Some(112) || error.kind() == std::io::ErrorKind::StorageFull {
        LibraryFailure::DiskFull
    } else {
        LibraryFailure::Io
    }
}

pub(crate) fn library_path(root: &Path) -> PathBuf {
    root.join(LIBRARY_FILE)
}

/// Opens the library for writing (sync engine, maintenance).
pub(crate) fn open_writable(path: &Path) -> Result<Connection, LibraryFailure> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|_| LibraryFailure::Io)?;
    connection
        .busy_timeout(Duration::from_secs(10))
        .map_err(sql_error)?;
    connection
        .execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = OFF; PRAGMA temp_store = MEMORY;",
        )
        .map_err(sql_error)?;
    Ok(connection)
}

/// Cheap startup validation: the schema marker and core tables must be present.
pub(crate) fn validate_library(path: &Path) -> Result<u64, LibraryFailure> {
    if !path.is_file() {
        return Err(LibraryFailure::Io);
    }
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|_| LibraryFailure::Io)?;
    let version: Option<String> = connection
        .query_row(
            "SELECT value FROM library_meta WHERE key = 'schema_version'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(sql_error)?;
    if version.as_deref() != Some(LIBRARY_SCHEMA_VERSION) {
        return Err(LibraryFailure::Unsupported);
    }
    let complete: Option<String> = connection
        .query_row(
            "SELECT value FROM library_meta WHERE key = 'build_complete'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(sql_error)?;
    if complete.as_deref() != Some("1") {
        return Err(LibraryFailure::Corrupt);
    }
    visible_job_count(&connection)
}

pub(crate) fn visible_job_count(connection: &Connection) -> Result<u64, LibraryFailure> {
    let count: i64 = connection
        .query_row(
            "SELECT count(*) FROM job_meta WHERE status <> 'closed' AND duplicate_of IS NULL",
            [],
            |row| row.get(0),
        )
        .map_err(sql_error)?;
    u64::try_from(count).map_err(|_| LibraryFailure::Corrupt)
}

pub(crate) fn meta_value(connection: &Connection, key: &str) -> Option<String> {
    connection
        .query_row(
            "SELECT value FROM library_meta WHERE key = ?1",
            [key],
            |row| row.get(0),
        )
        .optional()
        .ok()
        .flatten()
}

pub(crate) fn set_meta(connection: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    connection.execute(
        "INSERT INTO library_meta(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

fn copy_with_progress(
    from: &Path,
    to: &Path,
    progress: &BuildProgress<'_>,
    start: u8,
    end: u8,
) -> Result<(), LibraryFailure> {
    let total = fs::metadata(from).map_err(io_error)?.len().max(1);
    let mut source = File::open(from).map_err(io_error)?;
    let mut target = File::create(to).map_err(io_error)?;
    let mut buffer = vec![0_u8; 8 * 1024 * 1024];
    let mut copied = 0_u64;
    loop {
        let read = source.read(&mut buffer).map_err(io_error)?;
        if read == 0 {
            break;
        }
        target.write_all(&buffer[..read]).map_err(io_error)?;
        copied += read as u64;
        let span = u64::from(end - start);
        progress(start + u8::try_from(copied * span / total).unwrap_or(end - start));
    }
    target.sync_all().map_err(io_error)?;
    Ok(())
}

/// Builds the live library from a verified seed catalog. The result is written to a
/// temporary file and atomically renamed into place, so an interrupted build never
/// leaves a half-upgraded library behind.
pub(crate) fn build_from_seed(
    seed: &Path,
    destination: &Path,
    seed_catalog_version: &str,
    seed_frozen_at: &str,
    progress: &BuildProgress<'_>,
) -> Result<u64, LibraryFailure> {
    let parent = destination.parent().ok_or(LibraryFailure::Io)?;
    fs::create_dir_all(parent).map_err(io_error)?;
    let building = destination.with_extension("sqlite.building");
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let _ = fs::remove_file(PathBuf::from(format!("{}{suffix}", building.display())));
    }
    copy_with_progress(seed, &building, progress, 0, 20)?;

    let result = (|| {
        let mut connection = Connection::open(&building).map_err(|_| LibraryFailure::Io)?;
        connection
            .execute_batch(
                "PRAGMA journal_mode = DELETE; PRAGMA synchronous = OFF; PRAGMA temp_store = MEMORY; PRAGMA cache_size = -65536;",
            )
            .map_err(sql_error)?;
        let transaction = connection.transaction().map_err(sql_error)?;
        upgrade_seed(&transaction, seed_catalog_version, seed_frozen_at, progress)?;
        transaction.commit().map_err(sql_error)?;
        progress(94);
        apply_lifecycle(&connection, now_unix(), &[]).map_err(sql_error)?;
        connection
            .execute_batch("ANALYZE job_meta; ANALYZE job_skills; ANALYZE skills;")
            .map_err(sql_error)?;
        set_meta(&connection, "build_complete", "1").map_err(sql_error)?;
        let total = visible_job_count(&connection)?;
        connection
            .execute_batch("PRAGMA journal_mode = WAL;")
            .map_err(sql_error)?;
        drop(connection);
        Ok(total)
    })();

    match result {
        Ok(total) => {
            if destination.exists() {
                fs::remove_file(destination).map_err(io_error)?;
            }
            for suffix in ["-wal", "-shm"] {
                let _ =
                    fs::remove_file(PathBuf::from(format!("{}{suffix}", destination.display())));
            }
            fs::rename(&building, destination).map_err(io_error)?;
            progress(100);
            Ok(total)
        }
        Err(failure) => {
            let _ = fs::remove_file(&building);
            Err(failure)
        }
    }
}

fn has_column(
    transaction: &Transaction<'_>,
    table: &str,
    column: &str,
) -> Result<bool, LibraryFailure> {
    let mut statement = transaction
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(sql_error)?;
    let names = statement
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(sql_error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql_error)?;
    Ok(names.iter().any(|name| name == column))
}

fn upgrade_seed(
    transaction: &Transaction<'_>,
    seed_catalog_version: &str,
    seed_frozen_at: &str,
    progress: &BuildProgress<'_>,
) -> Result<(), LibraryFailure> {
    // Triggers are created at the end so the bulk repair below does not touch FTS.
    let (tables, triggers) = LIBRARY_SCHEMA
        .split_once("CREATE TRIGGER")
        .ok_or(LibraryFailure::Unsupported)?;
    transaction.execute_batch(tables).map_err(sql_error)?;
    if !has_column(transaction, "skills", "category")? {
        transaction
            .execute_batch("ALTER TABLE skills ADD COLUMN category TEXT")
            .map_err(sql_error)?;
    }
    progress(22);
    migrate_skills(transaction)?;
    progress(26);
    repair_locations(transaction)?;
    progress(30);
    enrich_skills(transaction, progress)?;
    progress(80);
    seed_job_meta(transaction, seed_frozen_at)?;
    progress(86);
    deduplicate_all(transaction)?;
    progress(90);
    seed_sources(transaction)?;
    transaction
        .execute_batch(&format!("CREATE TRIGGER{triggers}"))
        .map_err(sql_error)?;
    for (key, value) in [
        ("schema_version", LIBRARY_SCHEMA_VERSION.to_owned()),
        ("created_at", now_rfc3339()),
        ("seed_catalog_version", seed_catalog_version.to_owned()),
        ("seed_frozen_at", seed_frozen_at.to_owned()),
        ("revision", "1".to_owned()),
        ("build_complete", "0".to_owned()),
    ] {
        set_meta(transaction, key, &value).map_err(sql_error)?;
    }
    fx::seed_reference_rates(transaction).map_err(sql_error)?;
    Ok(())
}

/// Renames legacy ESCO skill names to taxonomy names, merges duplicates and adds
/// every taxonomy skill that the seed did not contain.
fn migrate_skills(transaction: &Transaction<'_>) -> Result<(), LibraryFailure> {
    let tax = taxonomy();
    let existing = {
        let mut statement = transaction
            .prepare("SELECT id, canonical_name FROM skills ORDER BY id")
            .map_err(sql_error)?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(sql_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql_error)?;
        rows
    };
    let mut by_name: HashMap<String, i64> = existing
        .iter()
        .map(|(id, name)| (name.clone(), *id))
        .collect();
    for (id, name) in &existing {
        let Some(skill) = tax.canonicalize(name) else {
            continue;
        };
        if &skill.name == name {
            continue;
        }
        if let Some(target) = by_name.get(&skill.name).copied() {
            if target != *id {
                transaction
                    .execute(
                        "INSERT OR IGNORE INTO job_skills(job_id, skill_id)
                         SELECT job_id, ?1 FROM job_skills WHERE skill_id = ?2",
                        params![target, id],
                    )
                    .map_err(sql_error)?;
                transaction
                    .execute("DELETE FROM job_skills WHERE skill_id = ?1", [id])
                    .map_err(sql_error)?;
                transaction
                    .execute("DELETE FROM skills WHERE id = ?1", [id])
                    .map_err(sql_error)?;
                by_name.remove(name);
            }
        } else {
            transaction
                .execute(
                    "UPDATE skills SET canonical_name = ?1, esco_uri = esco_uri WHERE id = ?2",
                    params![skill.name, id],
                )
                .map_err(sql_error)?;
            by_name.remove(name);
            by_name.insert(skill.name.clone(), *id);
        }
    }
    for skill in tax.skills() {
        let aliases =
            serde_json::to_string(&skill.search_aliases).map_err(|_| LibraryFailure::Corrupt)?;
        transaction
            .execute(
                "INSERT INTO skills(canonical_name, aliases_json, category) VALUES (?1, ?2, ?3)
                 ON CONFLICT(canonical_name) DO UPDATE SET
                   aliases_json = excluded.aliases_json,
                   category = excluded.category",
                params![skill.name, aliases, skill.category.as_str()],
            )
            .map_err(sql_error)?;
    }
    Ok(())
}

/// The seed left a third of vacancies without a country and sometimes stored a
/// country name as the city. Re-parse those locations offline.
fn repair_locations(transaction: &Transaction<'_>) -> Result<(), LibraryFailure> {
    let rows = {
        let mut statement = transaction
            .prepare(
                "SELECT id, location_text, country, city FROM jobs
                 WHERE country IS NULL OR (city IS NOT NULL AND city = location_text)",
            )
            .map_err(sql_error)?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })
            .map_err(sql_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql_error)?;
        rows
    };
    let mut update = transaction
        .prepare("UPDATE jobs SET country = ?1, city = ?2 WHERE id = ?3")
        .map_err(sql_error)?;
    for (id, location, country, city) in rows {
        let parsed = geo::parse_location(&location);
        let new_country = country.or(parsed.country.clone());
        let city_is_country = city
            .as_deref()
            .is_some_and(|value| geo::country_from_name(value).is_some());
        let new_city = if city_is_country || city.is_none() {
            parsed
                .city
                .filter(|value| geo::country_from_name(value).is_none())
        } else {
            city.clone()
        };
        if new_country.is_some() || new_city != city {
            update
                .execute(params![new_country, new_city, id])
                .map_err(sql_error)?;
        }
    }
    Ok(())
}

fn skill_id_map(connection: &Connection) -> Result<HashMap<String, i64>, LibraryFailure> {
    let mut statement = connection
        .prepare("SELECT canonical_name, id FROM skills")
        .map_err(sql_error)?;
    let map = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(sql_error)?
        .collect::<Result<HashMap<_, _>, _>>()
        .map_err(sql_error)?;
    Ok(map)
}

/// Extracts taxonomy skills from every seed vacancy so analytics and matching use
/// the richer taxonomy instead of the 54 legacy skills.
fn enrich_skills(
    transaction: &Transaction<'_>,
    progress: &BuildProgress<'_>,
) -> Result<(), LibraryFailure> {
    let tax = taxonomy();
    let ids = skill_id_map(transaction)?;
    let total: i64 = transaction
        .query_row("SELECT count(*) FROM jobs", [], |row| row.get(0))
        .map_err(sql_error)?;
    let mut insert = transaction
        .prepare("INSERT OR IGNORE INTO job_skills(job_id, skill_id) VALUES (?1, ?2)")
        .map_err(sql_error)?;
    let mut statement = transaction
        .prepare("SELECT id, title, description_text FROM jobs ORDER BY id")
        .map_err(sql_error)?;
    let mut rows = statement.query([]).map_err(sql_error)?;
    let mut processed = 0_i64;
    while let Some(row) = rows.next().map_err(sql_error)? {
        let id: i64 = row.get(0).map_err(sql_error)?;
        let title: String = row.get(1).map_err(sql_error)?;
        let description: String = row.get(2).map_err(sql_error)?;
        let text = format!("{title}\n{description}");
        for hit in tax.extract(&text) {
            if let Some(skill) = tax.get(hit.index) {
                if let Some(skill_id) = ids.get(&skill.name) {
                    insert.execute(params![id, skill_id]).map_err(sql_error)?;
                }
            }
        }
        processed += 1;
        if processed % 2000 == 0 && total > 0 {
            let value = 30 + processed * 50 / total;
            progress(u8::try_from(value.min(80)).unwrap_or(80));
        }
    }
    Ok(())
}

pub(crate) fn dedup_key(
    title: &str,
    company: &str,
    country: Option<&str>,
    location_text: &str,
) -> String {
    let place = country
        .map(str::to_owned)
        .unwrap_or_else(|| normalize_key(location_text));
    format!(
        "{}|{}|{}",
        normalize_company(company),
        normalize_title(title),
        place
    )
}

pub(crate) fn board_key_for(source: &str, source_job_id: &str) -> Option<String> {
    match source {
        "greenhouse" | "lever" | "ashby" => source_job_id
            .split_once(':')
            .map(|(board, _)| format!("{source}:{}", board.to_lowercase())),
        "himalayas" | "arbeitnow" | "remoteok" | "jobicy" => Some(source.to_owned()),
        _ => None,
    }
}

fn seed_job_meta(
    transaction: &Transaction<'_>,
    seed_frozen_at: &str,
) -> Result<(), LibraryFailure> {
    let mut insert = transaction
        .prepare(
            "INSERT OR IGNORE INTO job_meta(job_id, status, origin, dedup_key, board_key, first_seen_at)
             VALUES (?1, 'active', 'seed', ?2, ?3, ?4)",
        )
        .map_err(sql_error)?;
    let mut statement = transaction
        .prepare(
            "SELECT id, title, company, country, location_text, source, source_job_id FROM jobs",
        )
        .map_err(sql_error)?;
    let mut rows = statement.query([]).map_err(sql_error)?;
    while let Some(row) = rows.next().map_err(sql_error)? {
        let id: i64 = row.get(0).map_err(sql_error)?;
        let title: String = row.get(1).map_err(sql_error)?;
        let company: String = row.get(2).map_err(sql_error)?;
        let country: Option<String> = row.get(3).map_err(sql_error)?;
        let location: String = row.get(4).map_err(sql_error)?;
        let source: String = row.get(5).map_err(sql_error)?;
        let source_job_id: String = row.get(6).map_err(sql_error)?;
        insert
            .execute(params![
                id,
                dedup_key(&title, &company, country.as_deref(), &location),
                board_key_for(&source, &source_job_id),
                seed_frozen_at
            ])
            .map_err(sql_error)?;
    }
    Ok(())
}

/// Lower is better: direct employer ATS postings win over aggregators.
pub(crate) fn source_priority(source: &str) -> u8 {
    match source {
        "greenhouse" | "lever" | "ashby" => 0,
        "himalayas" => 1,
        "jobicy" | "remoteok" => 2,
        _ => 3,
    }
}

#[derive(Debug, Clone)]
struct DedupCandidate {
    id: i64,
    priority: u8,
    posted: i64,
    status_rank: u8,
}

fn better(left: &DedupCandidate, right: &DedupCandidate) -> bool {
    (left.status_rank, left.priority, -left.posted, left.id)
        < (right.status_rank, right.priority, -right.posted, right.id)
}

/// Recomputes duplicate links for every key that has more than one open posting.
pub(crate) fn deduplicate_all(connection: &Connection) -> Result<(), LibraryFailure> {
    let keys = {
        let mut statement = connection
            .prepare(
                "SELECT dedup_key FROM job_meta WHERE status <> 'closed'
                 GROUP BY dedup_key HAVING count(*) > 1",
            )
            .map_err(sql_error)?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(sql_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql_error)?;
        rows
    };
    for key in keys {
        deduplicate_key(connection, &key)?;
    }
    Ok(())
}

pub(crate) fn deduplicate_key(connection: &Connection, key: &str) -> Result<(), LibraryFailure> {
    let candidates = {
        let mut statement = connection
            .prepare(
                "SELECT meta.job_id, job.source, job.posted_at, meta.status
                 FROM job_meta AS meta JOIN jobs AS job ON job.id = meta.job_id
                 WHERE meta.dedup_key = ?1",
            )
            .map_err(sql_error)?;
        let rows = statement
            .query_map([key], |row| {
                let source: String = row.get(1)?;
                let posted: Option<String> = row.get(2)?;
                let status: String = row.get(3)?;
                Ok(DedupCandidate {
                    id: row.get(0)?,
                    priority: source_priority(&source),
                    posted: posted.as_deref().and_then(parse_iso8601).unwrap_or(0),
                    status_rank: match status.as_str() {
                        "active" => 0,
                        "stale" => 1,
                        _ => 2,
                    },
                })
            })
            .map_err(sql_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql_error)?;
        rows
    };
    let open = candidates
        .iter()
        .filter(|candidate| candidate.status_rank < 2)
        .collect::<Vec<_>>();
    let Some(primary) = open
        .iter()
        .copied()
        .fold(None::<&DedupCandidate>, |best, candidate| match best {
            Some(current) if !better(candidate, current) => Some(current),
            _ => Some(candidate),
        })
    else {
        connection
            .execute(
                "UPDATE job_meta SET duplicate_of = NULL WHERE dedup_key = ?1",
                [key],
            )
            .map_err(sql_error)?;
        return Ok(());
    };
    connection
        .execute(
            "UPDATE job_meta SET duplicate_of = CASE WHEN job_id = ?2 THEN NULL ELSE ?2 END
             WHERE dedup_key = ?1",
            params![key, primary.id],
        )
        .map_err(sql_error)?;
    Ok(())
}

fn seed_sources(transaction: &Transaction<'_>) -> Result<(), LibraryFailure> {
    let now = now_rfc3339();
    for (id, label) in [
        ("himalayas", "Himalayas"),
        ("arbeitnow", "Arbeitnow"),
        ("remoteok", "Remote OK"),
        ("jobicy", "Jobicy"),
    ] {
        transaction
            .execute(
                "INSERT OR IGNORE INTO sync_sources(id, kind, label, origin, added_at)
                 VALUES (?1, ?1, ?2, 'builtin', ?3)",
                params![id, label, now],
            )
            .map_err(sql_error)?;
    }
    let boards = {
        let mut statement = transaction
            .prepare(
                "SELECT meta.board_key, job.company, count(*) AS jobs
                 FROM job_meta AS meta JOIN jobs AS job ON job.id = meta.job_id
                 WHERE meta.board_key LIKE 'greenhouse:%' OR meta.board_key LIKE 'lever:%'
                 GROUP BY meta.board_key, job.company
                 ORDER BY meta.board_key, jobs DESC",
            )
            .map_err(sql_error)?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(sql_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql_error)?;
        rows
    };
    let mut seen = HashSet::new();
    for (board_key, company) in boards {
        if !seen.insert(board_key.clone()) {
            continue;
        }
        let Some((kind, board)) = board_key.split_once(':') else {
            continue;
        };
        transaction
            .execute(
                "INSERT OR IGNORE INTO sync_sources(id, kind, board, label, origin, added_at)
                 VALUES (?1, ?2, ?3, ?4, 'seed', ?5)",
                params![board_key, kind, board, company, now],
            )
            .map_err(sql_error)?;
    }
    for (kind, board, label) in ingest::CURATED_BOARDS {
        let id = format!("{kind}:{board}");
        transaction
            .execute(
                "INSERT OR IGNORE INTO sync_sources(id, kind, board, label, origin, added_at)
                 VALUES (?1, ?2, ?3, ?4, 'builtin', ?5)",
                params![id, kind, board, label, now],
            )
            .map_err(sql_error)?;
    }
    Ok(())
}

/// Applies freshness rules. `confirmed_feeds` lists feed sources that completed a
/// successful sync in this run; their unconfirmed vacancies past the source's
/// documented lifetime are closed instead of merely marked stale.
pub(crate) fn apply_lifecycle(
    connection: &Connection,
    now: i64,
    confirmed_feeds: &[&str],
) -> rusqlite::Result<u64> {
    let now_text = unix_to_rfc3339(now);
    let stale_seen_cutoff = unix_to_rfc3339(now - STALE_UNCONFIRMED_DAYS * DAY_SECONDS);
    let stale_age_cutoff = unix_to_rfc3339(now - STALE_AGE_DAYS * DAY_SECONDS);
    let mut closed = connection.execute(
        "UPDATE job_meta SET status = 'closed', closed_at = ?1
         WHERE status <> 'closed' AND expires_at IS NOT NULL AND expires_at < ?1",
        [&now_text],
    )?;
    if confirmed_feeds.contains(&"himalayas") {
        let lifetime_cutoff = unix_to_rfc3339(now - HIMALAYAS_LIFETIME_DAYS * DAY_SECONDS);
        closed += connection.execute(
            "UPDATE job_meta SET status = 'closed', closed_at = ?1
             WHERE board_key = 'himalayas' AND status <> 'closed'
               AND (last_seen_at IS NULL OR last_seen_at < ?2)
               AND job_id IN (SELECT id FROM jobs WHERE source = 'himalayas' AND (posted_at IS NULL OR posted_at < ?2))",
            params![now_text, lifetime_cutoff],
        )?;
    }
    connection.execute(
        "UPDATE job_meta SET status = 'stale'
         WHERE status = 'active'
           AND coalesce(last_seen_at, first_seen_at) < ?1
           AND job_id IN (SELECT id FROM jobs WHERE posted_at IS NULL OR posted_at < ?2)",
        params![stale_seen_cutoff, stale_age_cutoff],
    )?;
    connection.execute(
        "UPDATE job_meta SET status = 'active'
         WHERE status = 'stale' AND last_seen_at IS NOT NULL AND last_seen_at >= ?1",
        [&stale_seen_cutoff],
    )?;
    if closed > 0 {
        repair_closed_primaries(connection)?;
    }
    Ok(closed as u64)
}

/// When a primary posting closes, promote its best open duplicate.
pub(crate) fn repair_closed_primaries(connection: &Connection) -> rusqlite::Result<()> {
    let keys = {
        let mut statement = connection.prepare(
            "SELECT DISTINCT duplicate.dedup_key
             FROM job_meta AS duplicate
             JOIN job_meta AS primary_job ON primary_job.job_id = duplicate.duplicate_of
             WHERE duplicate.status <> 'closed' AND primary_job.status = 'closed'",
        )?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        rows
    };
    for key in keys {
        deduplicate_key(connection, &key).map_err(|_| rusqlite::Error::InvalidQuery)?;
    }
    Ok(())
}

pub(crate) fn bump_revision(connection: &Connection) -> rusqlite::Result<u64> {
    let current = meta_value(connection, "revision")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(1);
    let next = current + 1;
    set_meta(connection, "revision", &next.to_string())?;
    Ok(next)
}

#[cfg(test)]
pub(crate) mod tests_support {
    use std::path::Path;

    use rusqlite::Connection;

    pub(crate) const FIXTURE_SCHEMA: &str =
        include_str!("../../../../../tools/catalog_export/schema.sql");

    /// Creates a tiny seed catalog in the exporter's schema.
    pub(crate) fn write_seed(path: &Path) {
        let connection = Connection::open(path).expect("seed should open");
        connection
            .execute_batch(FIXTURE_SCHEMA)
            .expect("seed schema should apply");
        connection
            .execute_batch(
                r#"
                INSERT INTO skills (id, canonical_name, aliases_json) VALUES
                  (1, 'Python (computer programming)', '["Python"]'),
                  (2, 'lead others', '[]'),
                  (3, 'SQL', '["sql"]');
                INSERT INTO jobs (
                  id, source_job_id, title, title_normalized, company, company_normalized,
                  description_text, seniority, employment_type, remote_mode, country, city,
                  location_text, salary_min, salary_max, salary_currency, salary_period,
                  salary_usd_year, posted_at, source, source_url, apply_url, attribution,
                  skills_text, search_aliases, snapshot_version
                ) VALUES
                  (1, 'acme:1', 'Senior Python Engineer', 'senior python engineer', 'Acme', 'acme',
                   'Build APIs with Python, Django and PostgreSQL on AWS.', 'senior', 'full_time', 'remote', 'US', NULL,
                   'US', 120000, 160000, 'USD', 'year', 140000, '2026-07-20T00:00:00Z', 'greenhouse',
                   'https://job-boards.greenhouse.io/acme/jobs/1', NULL, 'Acme via Greenhouse',
                   'Python (computer programming)', '', '1'),
                  (2, 'https://himalayas.app/companies/acme/jobs/senior-python-engineer', 'Senior Python Engineer', 'senior python engineer', 'Acme Inc.', 'acme inc.',
                   'Same role reposted by an aggregator. Python and SQL.', 'senior', 'full_time', 'remote', 'US', NULL,
                   'US', NULL, NULL, NULL, NULL, NULL, '2026-07-21T00:00:00Z', 'himalayas',
                   'https://himalayas.app/companies/acme/jobs/senior-python-engineer', NULL, 'Himalayas',
                   'SQL', '', '1'),
                  (3, 'beta:2', 'Data Analyst', 'data analyst', 'Beta', 'beta',
                   'SQL, Tableau and Excel reporting for the finance team.', 'junior', 'full_time', 'onsite', NULL, NULL,
                   'Berlin, Germany', NULL, NULL, NULL, NULL, NULL, '2026-07-28T00:00:00Z', 'lever',
                   'https://jobs.lever.co/beta/2', NULL, 'Beta via Lever',
                   'SQL', '', '1');
                INSERT INTO job_skills(job_id, skill_id) VALUES (1, 1), (1, 2), (2, 3), (3, 3);
                INSERT INTO jobs_fts(rowid, title, skills_text, company, location_text, description_text, search_aliases)
                  SELECT id, title, skills_text, company, location_text, description_text, search_aliases FROM jobs;
                "#,
            )
            .expect("seed rows should insert");
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::{params, Connection};

    use super::{
        apply_lifecycle, build_from_seed, dedup_key, open_writable, tests_support::write_seed,
        validate_library,
    };
    use crate::timeutil::parse_iso8601;

    fn build() -> (tempfile::TempDir, std::path::PathBuf) {
        let directory = tempfile::tempdir().expect("temp dir");
        let seed = directory.path().join("catalog-v1.sqlite");
        write_seed(&seed);
        let library = directory.path().join("library.sqlite");
        let total = build_from_seed(&seed, &library, "1", "2026-07-29T20:30:03Z", &|_| {})
            .expect("library should build");
        assert_eq!(total, 2, "the aggregator duplicate must be hidden");
        (directory, library)
    }

    #[test]
    fn seed_is_upgraded_with_taxonomy_skills_and_metadata() {
        let (_directory, library) = build();
        assert_eq!(validate_library(&library).expect("valid"), 2);
        let connection = Connection::open(&library).expect("open");
        let python: i64 = connection
            .query_row(
                "SELECT count(*) FROM skills WHERE canonical_name = 'Python'",
                [],
                |row| row.get(0),
            )
            .expect("python skill");
        assert_eq!(python, 1);
        let legacy: i64 = connection
            .query_row(
                "SELECT count(*) FROM skills WHERE canonical_name IN ('Python (computer programming)', 'lead others')",
                [],
                |row| row.get(0),
            )
            .expect("legacy count");
        assert_eq!(legacy, 0);
        let enriched: Vec<String> = connection
            .prepare(
                "SELECT skill.canonical_name FROM job_skills JOIN skills AS skill ON skill.id = job_skills.skill_id
                 WHERE job_skills.job_id = 1 ORDER BY 1",
            )
            .expect("prepare")
            .query_map([], |row| row.get(0))
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows");
        for expected in ["AWS", "Django", "Leadership", "PostgreSQL", "Python"] {
            assert!(
                enriched.contains(&expected.to_owned()),
                "{expected} missing in {enriched:?}"
            );
        }
        let country: Option<String> = connection
            .query_row("SELECT country FROM jobs WHERE id = 3", [], |row| {
                row.get(0)
            })
            .expect("country");
        assert_eq!(country.as_deref(), Some("DE"));
        let sources: i64 = connection
            .query_row("SELECT count(*) FROM sync_sources WHERE id IN ('greenhouse:acme', 'lever:beta', 'himalayas')", [], |row| row.get(0))
            .expect("sources");
        assert_eq!(sources, 3);
    }

    #[test]
    fn duplicates_prefer_the_employer_posting_and_fts_triggers_follow_updates() {
        let (_directory, library) = build();
        let connection = open_writable(&library).expect("writable");
        let duplicate_of: Option<i64> = connection
            .query_row(
                "SELECT duplicate_of FROM job_meta WHERE job_id = 2",
                [],
                |row| row.get(0),
            )
            .expect("dup");
        assert_eq!(duplicate_of, Some(1));
        connection
            .execute(
                "UPDATE jobs SET title = 'Staff Rust Engineer' WHERE id = 3",
                [],
            )
            .expect("update");
        let hits: i64 = connection
            .query_row(
                "SELECT count(*) FROM jobs_fts WHERE jobs_fts MATCH 'rust'",
                [],
                |row| row.get(0),
            )
            .expect("fts");
        assert_eq!(hits, 1);
        assert_eq!(
            dedup_key(
                "Senior Python Engineer (Remote)",
                "Acme, Inc.",
                Some("US"),
                "US"
            ),
            dedup_key("Senior Python Engineer", "ACME", Some("US"), "Remote")
        );
    }

    #[test]
    fn lifecycle_marks_unconfirmed_seed_jobs_stale_and_promotes_duplicates() {
        let (_directory, library) = build();
        let connection = open_writable(&library).expect("writable");
        let statuses: Vec<String> = connection
            .prepare("SELECT status FROM job_meta ORDER BY job_id")
            .expect("prepare")
            .query_map([], |row| row.get(0))
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows");
        assert_eq!(statuses, ["stale", "stale", "stale"]);

        // The employer posting closes; the aggregator copy becomes the visible one.
        connection
            .execute("UPDATE job_meta SET status = 'closed', closed_at = '2026-12-01T00:00:00Z' WHERE job_id = 1", [])
            .expect("close");
        let now = parse_iso8601("2026-12-11T00:00:00Z").expect("now");
        connection
            .execute(
                "UPDATE job_meta SET expires_at = '2026-12-12T00:00:00Z' WHERE job_id = 2",
                [],
            )
            .expect("expiry");
        apply_lifecycle(&connection, now, &[]).expect("lifecycle");
        super::repair_closed_primaries(&connection).expect("repair");
        let promoted: Option<i64> = connection
            .query_row(
                "SELECT duplicate_of FROM job_meta WHERE job_id = 2",
                [],
                |row| row.get(0),
            )
            .expect("dup");
        assert_eq!(promoted, None);

        let later = parse_iso8601("2026-12-13T00:00:00Z").expect("later");
        let closed = apply_lifecycle(&connection, later, &[]).expect("lifecycle");
        assert_eq!(closed, 1, "expired feed postings close");
        let status: String = connection
            .query_row(
                "SELECT status FROM job_meta WHERE job_id = ?1",
                params![2],
                |row| row.get(0),
            )
            .expect("status");
        assert_eq!(status, "closed");
    }
}

#[cfg(test)]
mod real_seed_tests {
    use std::{path::PathBuf, time::Instant};

    use rusqlite::Connection;

    use super::build_from_seed;

    /// Builds the library from the restored frozen catalog and reports timings.
    /// Run with `cargo test --release -- --ignored real_seed`.
    #[test]
    #[ignore = "requires .artifacts/catalog/catalog-v1.sqlite"]
    fn real_seed_builds_a_consistent_library() {
        let seed = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.artifacts/catalog/catalog-v1.sqlite");
        assert!(seed.is_file(), "restore the frozen catalog first");
        let directory = tempfile::tempdir().expect("temp dir");
        let library = directory.path().join("library.sqlite");
        let started = Instant::now();
        let visible = build_from_seed(&seed, &library, "1", "2026-07-29T20:30:03Z", &|_| {})
            .expect("library should build");
        let elapsed = started.elapsed();
        let connection = Connection::open(&library).expect("open");
        let duplicates: i64 = connection
            .query_row(
                "SELECT count(*) FROM job_meta WHERE duplicate_of IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .expect("dups");
        let links: i64 = connection
            .query_row("SELECT count(*) FROM job_skills", [], |row| row.get(0))
            .expect("links");
        let missing_country: i64 = connection
            .query_row(
                "SELECT count(*) FROM jobs WHERE country IS NULL",
                [],
                |row| row.get(0),
            )
            .expect("country");
        let sources: i64 = connection
            .query_row("SELECT count(*) FROM sync_sources", [], |row| row.get(0))
            .expect("sources");
        let top: Vec<(String, i64)> = connection
            .prepare(
                "SELECT s.canonical_name, count(*) n FROM job_skills js JOIN skills s ON s.id = js.skill_id
                 GROUP BY s.id ORDER BY n DESC LIMIT 25",
            )
            .expect("prepare")
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows");
        eprintln!(
            "built in {elapsed:?}: visible={visible} duplicates={duplicates} skill_links={links} missing_country={missing_country} sources={sources}\ntop skills: {top:?}"
        );
        assert!(visible > 60_000);
        assert!(links > 300_000);
    }
}

#[cfg(test)]
mod search_integration_tests {
    use rusqlite::Connection;

    use super::{build_from_seed, tests_support::write_seed};
    use crate::search::{
        dto::{Freshness, JobId, JobStatus, SearchQuery},
        get_job_detail, search_catalog,
    };

    fn library() -> (tempfile::TempDir, Connection) {
        let directory = tempfile::tempdir().expect("temp dir");
        let seed = directory.path().join("seed.sqlite");
        write_seed(&seed);
        let path = directory.path().join("library.sqlite");
        build_from_seed(&seed, &path, "1", "2026-07-29T20:30:03Z", &|_| {}).expect("build");
        (directory, Connection::open(&path).expect("open"))
    }

    fn ids(connection: &Connection, query: &SearchQuery) -> Vec<String> {
        search_catalog(connection, query, "live-1")
            .expect("search")
            .items
            .into_iter()
            .map(|item| item.id.as_str().to_owned())
            .collect()
    }

    #[test]
    fn library_search_hides_duplicates_and_closed_postings() {
        let (_directory, connection) = library();
        let all = SearchQuery::default();
        assert_eq!(ids(&connection, &all), ["3", "1"]);
        let page = search_catalog(&connection, &all, "live-1").expect("search");
        assert_eq!(page.items[0].status, Some(JobStatus::Stale));

        connection
            .execute("UPDATE job_meta SET status = 'closed' WHERE job_id = 3", [])
            .expect("close");
        assert_eq!(ids(&connection, &all), ["1"]);
        let everything = SearchQuery {
            freshness: Freshness::All,
            ..SearchQuery::default()
        };
        assert_eq!(ids(&connection, &everything), ["3", "1"]);

        let text = SearchQuery {
            text: "python".to_owned(),
            ..SearchQuery::default()
        };
        assert_eq!(
            ids(&connection, &text),
            ["1"],
            "the aggregator duplicate never surfaces"
        );
    }

    #[test]
    fn freshness_new_since_company_and_lifecycle_detail() {
        let (_directory, connection) = library();
        connection
            .execute(
                "UPDATE job_meta SET status = 'active', last_seen_at = '2026-12-10T00:00:00Z', first_seen_at = '2026-12-10T00:00:00Z' WHERE job_id = 3",
                [],
            )
            .expect("confirm");
        let active = SearchQuery {
            freshness: Freshness::Active,
            ..SearchQuery::default()
        };
        assert_eq!(ids(&connection, &active), ["3"]);
        let new_since = SearchQuery {
            first_seen_after: Some("2026-12-01T00:00:00Z".to_owned()),
            ..SearchQuery::default()
        };
        assert_eq!(ids(&connection, &new_since), ["3"]);
        let company = SearchQuery {
            companies: vec!["Acme".to_owned()],
            ..SearchQuery::default()
        };
        assert_eq!(ids(&connection, &company), ["1"]);

        let detail = get_job_detail(&connection, &JobId::parse("1").expect("id")).expect("detail");
        let lifecycle = detail.lifecycle.expect("library detail has lifecycle");
        assert_eq!(lifecycle.origin, "seed");
        assert_eq!(lifecycle.also_posted_on.len(), 1);
        assert_eq!(lifecycle.also_posted_on[0].source, "himalayas");
        assert!(detail.skills.contains(&"Python".to_owned()));
    }
}
