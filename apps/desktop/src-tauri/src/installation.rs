//! Offline diagnostics for the exact shipped executable. This path never
//! initializes the Tauri profile, credential manager, scheduler or WebView.
use std::path::Path;

use crate::{backup, library, user};

const NOTICES: &str = "THIRD-PARTY-NOTICES.txt";

/// Codes: 10 packaging, 20 temp space, 30 FTS/library, 40 migration,
/// 50 snapshot/restore, 60 export. Success is always zero.
pub(crate) fn run() -> Result<(), u8> {
    let executable = std::env::current_exe().map_err(|_| 10_u8)?;
    let install = executable.parent().ok_or(10_u8)?;
    verify(&install.join("resources"))
}

fn verify(resources: &Path) -> Result<(), u8> {
    let notices = std::fs::read_to_string(resources.join(NOTICES)).map_err(|_| 10_u8)?;
    if !notices.contains("GiveMeJob!")
        || !notices.contains("Third-party acknowledgements")
        || resources.join("catalog-v1.sqlite.zst").exists()
    {
        return Err(10);
    }
    let temp = tempfile::Builder::new()
        .prefix("givemejob-check-")
        .tempdir()
        .map_err(|_| 20_u8)?;
    let root = temp.path();
    let catalog = library::library_path(root);
    if library::build_empty(&catalog, &|_| {}).map_err(|_| 30_u8)? != 0
        || library::validate_library(&catalog).map_err(|_| 30_u8)? != 0
    {
        return Err(30);
    }
    {
        let db = crate::catalog::readonly_connection(&catalog).map_err(|_| 30_u8)?;
        let count: i64 = db
            .query_row(
                "SELECT count(*) FROM jobs_fts WHERE jobs_fts MATCH 'engineer'",
                [],
                |row| row.get(0),
            )
            .map_err(|_| 30_u8)?;
        if count != 0 {
            return Err(30);
        }
        // Read the exact Settings DTO from the newly created library. This
        // catches missing tables and silent opt-ins in a packaged executable,
        // without making network requests or opening a normal profile.
        let sources = crate::services::Services::source_info(&db).map_err(|_| 31_u8)?;
        let required = [
            "himalayas",
            "jobicy",
            "jobtech",
            "remoteok",
            "remotive",
            "trudvsem",
        ];
        if sources.len() != required.len()
            || !required
                .iter()
                .all(|name| sources.iter().any(|s| s.id == *name && s.kind == *name))
            || sources.iter().any(|s| {
                s.enabled != (s.kind == "jobicy")
                    || s.board.is_some()
                    || s.active_jobs != 0
                    || s.stale_jobs != 0
                    || s.last_attempt_at.is_some()
                    || s.last_success_at.is_some()
                    || s.last_error.is_some()
            })
        {
            return Err(31);
        }
    }
    let store = user::probe_migration(root).map_err(|_| 40_u8)?;
    let user = store.path().ok_or(40_u8)?;
    let archive = root.join("check.gmjbackup");
    let snapshot = backup::create_backup(user, &archive).map_err(|_| 50_u8)?;
    store
        .set_setting("diagnostic", &serde_json::json!(2))
        .map_err(|_| 50_u8)?;
    backup::restore_backup(&archive, user, &snapshot.manifest.database_sha256)
        .map_err(|_| 50_u8)?;
    let marker = store.get_setting("diagnostic").map_err(|_| 50_u8)?;
    if marker != Some(serde_json::json!(1)) {
        return Err(50);
    }
    {
        let connection = store.connection().map_err(|_| 60_u8)?;
        let exported = backup::export_json(&connection).map_err(|_| 60_u8)?;
        let csv = backup::export_applications_csv(&connection).map_err(|_| 60_u8)?;
        if exported["applications"].as_array().map(Vec::len) != Some(1) || csv.is_empty() {
            return Err(60);
        }
    }
    temp.close().map_err(|_| 20_u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installed_resources_and_an_isolated_offline_profile_pass() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(verify(root.path()), Err(10));
        std::fs::write(
            root.path().join(NOTICES),
            "GiveMeJob!\nThird-party acknowledgements",
        )
        .unwrap();
        assert_eq!(verify(root.path()), Ok(()));
        std::fs::write(root.path().join("catalog-v1.sqlite.zst"), b"not allowed").unwrap();
        assert_eq!(verify(root.path()), Err(10));
    }
}
