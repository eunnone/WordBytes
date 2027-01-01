//! Shared helpers for unit tests inside `src/`: a migrated temporary
//! database pool and a one-call vocabulary seeder. Integration tests have
//! their own equivalents in `tests/common/`; this module exists so the
//! inline `#[cfg(test)]` modules do not each redefine the same 3-liners.

use rusqlite::Connection;

use crate::models::Status;
use crate::repo::TermRepo;

/// A migrated file-backed pool in a temp directory (see `db::test_pool`).
/// The directory must stay alive alongside the pool.
pub(crate) fn setup() -> (tempfile::TempDir, crate::db::Pool) {
    crate::db::test_pool()
}

/// Inserts one vocabulary entry and returns its id.
pub(crate) fn seed_term(
    conn: &Connection,
    text: &str,
    meaning: &str,
    rank: Option<i64>,
    status: Status,
) -> i64 {
    let repo = TermRepo::new(conn);
    repo.upsert_seed(text, meaning, "", rank, status, &[])
        .unwrap();
    repo.find_by_lc(text).unwrap().unwrap().id
}

/// Inserts one meaning-less `Unknown` vocabulary entry and returns its id.
pub(crate) fn seed_unknown(conn: &Connection, text: &str, rank: Option<i64>) -> i64 {
    seed_term(conn, text, "", rank, Status::Unknown)
}
