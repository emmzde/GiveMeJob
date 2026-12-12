//! Widen the v1 connector allowlist without touching source choices or history.
//! Only execute DDL compiled into this binary, never SQL retrieved from a profile.
use rusqlite::{Connection, Error, Result};

const CREATE: &str = "CREATE TABLE IF NOT EXISTS sync_sources (";
const NEXT: &str = "CREATE TABLE gmj_new_sources (";

fn table_sql() -> Result<String> {
    let (_, columns) = super::LIBRARY_SCHEMA
        .split_once(CREATE)
        .ok_or(Error::InvalidQuery)?;
    let (columns, _) = columns.split_once(';').ok_or(Error::InvalidQuery)?;
    Ok(format!("{NEXT}{columns};"))
}

pub(super) fn ensure(db: &Connection) -> Result<()> {
    let current: String = db.query_row(
        "SELECT sql FROM sqlite_schema WHERE type='table' AND name='sync_sources'",
        [],
        |r| r.get(0),
    )?;
    if ["'jobtech'", "'remotive'", "'trudvsem'"]
        .iter()
        .all(|kind| current.contains(*kind))
    {
        return Ok(());
    }
    db.execute_batch("SAVEPOINT gmj_expand_sources")?;
    let change = (|| -> Result<()> {
        db.execute_batch(&table_sql()?)?;
        // Refuse a nonstandard schema: SELECT * must be a lossless ordinal copy.
        // Refuse incoming references, user indexes and triggers rather than drop them.
        let incompatible: bool = db.query_row(
            "SELECT EXISTS (
                 SELECT * FROM pragma_table_xinfo('sync_sources')
                 EXCEPT SELECT * FROM pragma_table_xinfo('gmj_new_sources')
             ) OR EXISTS (
                 SELECT * FROM pragma_table_xinfo('gmj_new_sources')
                 EXCEPT SELECT * FROM pragma_table_xinfo('sync_sources')
             ) OR EXISTS (
                 SELECT 1 FROM sqlite_schema
                 WHERE tbl_name='sync_sources' AND type IN ('index','trigger') AND sql IS NOT NULL
             ) OR EXISTS (
                 SELECT 1 FROM sqlite_schema AS parent, pragma_foreign_key_list(parent.name) AS fk
                 WHERE parent.type='table' AND fk.[table]='sync_sources'
             )",
            [],
            |r| r.get(0),
        )?;
        if incompatible {
            return Err(Error::InvalidQuery);
        }
        db.execute_batch(
            "INSERT INTO gmj_new_sources SELECT * FROM sync_sources;
             DROP TABLE sync_sources;
             ALTER TABLE gmj_new_sources RENAME TO sync_sources;
             RELEASE gmj_expand_sources;",
        )
    })();
    if change.is_err() {
        db.execute_batch("ROLLBACK TO gmj_expand_sources; RELEASE gmj_expand_sources;")?;
    }
    change
}

#[cfg(test)]
mod tests {
    use super::*;

    fn old_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        let ddl = table_sql()
            .unwrap()
            .replace(NEXT, CREATE)
            .replace(", 'jobtech', 'remotive', 'trudvsem'", "");
        assert!(!ddl.contains("'jobtech'"));
        db.execute_batch(&ddl).unwrap();
        db.execute_batch(
            "INSERT INTO sync_sources VALUES
              ('lever:acme','lever','acme','Acme',0,'user','2020','2021','2022','throttled',21,3,4,'next');
             CREATE TABLE reference_copy AS SELECT * FROM sync_sources;",
        ).unwrap();
        db
    }

    #[test]
    fn all_old_columns_survive_and_new_allowlist_is_idempotent() {
        let mut db = old_db();
        let tx = db.transaction().unwrap();
        ensure(&tx).unwrap();
        ensure(&tx).unwrap();
        let same: bool = tx
            .query_row(
                "SELECT NOT EXISTS(SELECT * FROM reference_copy EXCEPT SELECT * FROM sync_sources)
             AND NOT EXISTS(SELECT * FROM sync_sources EXCEPT SELECT * FROM reference_copy)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(same);
        let add = "INSERT INTO sync_sources(id,kind,label,origin,added_at)
                   VALUES(?1,?1,?1,'builtin','2023')";
        tx.execute(add, ["jobtech"]).unwrap();
        tx.execute(add, ["remotive"]).unwrap();
        tx.execute(add, ["trudvsem"]).unwrap();
        assert!(tx.execute(add, ["unknown"]).is_err());
        tx.rollback().unwrap();
        assert!(db.execute(add, ["jobtech"]).is_err());
        ensure(&db).unwrap();
        db.execute(add, ["jobtech"]).unwrap();
    }

    #[test]
    fn unsupported_columns_are_not_silently_discarded() {
        let db = old_db();
        db.execute_batch("ALTER TABLE sync_sources ADD COLUMN future TEXT DEFAULT 'preserved'")
            .unwrap();
        assert!(ensure(&db).is_err());
        let value: String = db
            .query_row("SELECT future FROM sync_sources", [], |r| r.get(0))
            .unwrap();
        assert_eq!(value, "preserved");
        assert!(db.prepare("SELECT * FROM gmj_new_sources").is_err());
    }
}
