//! Consistent database snapshots for download.

use std::path::Path;

use anyhow::Result;

/// Writes a consistent copy of the open database with `VACUUM INTO`.
///
/// `VACUUM INTO` also works with active WAL connections and produces
/// a single, already compact file. The target file must not yet
/// exist; SQLite deliberately refuses to overwrite it.
pub fn create_snapshot(conn: &rusqlite::Connection, path: &Path) -> Result<()> {
    Ok(crate::db::vacuum_into(conn, path)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_is_a_readable_copy_of_the_database() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.db");
        let target = dir.path().join("backup.db");
        let pool = crate::db::init_pool(&source).unwrap();
        {
            let mut conn = pool.get().unwrap();
            crate::db::run_migrations(&mut conn).unwrap();
            conn.execute(
                "INSERT INTO terms
                    (text, text_lc, meaning, example_sentence, status, created_at, updated_at)
                 VALUES ('Haus', 'haus', 'house', '', 2, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                [],
            )
            .unwrap();
        }

        let conn = pool.get().unwrap();
        create_snapshot(&conn, &target).unwrap();
        assert!(target.exists());

        let copy = rusqlite::Connection::open(&target).unwrap();
        let integrity: String = copy
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(integrity, "ok");
        let meaning: String = copy
            .query_row(
                "SELECT meaning FROM terms WHERE text_lc = 'haus'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(meaning, "house");
    }
}
