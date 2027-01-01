use std::path::Path;

use anyhow::Context;
use r2d2_sqlite::SqliteConnectionManager;

/// Typed database-layer errors. Services and handlers convert these into
/// their own error types (or `anyhow` at the outermost boundary).
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("Datenbankpool: {0}")]
    Pool(#[from] r2d2::Error),
    #[error("SQLite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("{0}")]
    Message(String),
}

/// Result type of the database and repository layers.
pub type Result<T> = std::result::Result<T, DbError>;

/// Connection pool for the SQLite database.
pub type Pool = r2d2::Pool<r2d2_sqlite::SqliteConnectionManager>;

const FILE_INIT_PRAGMAS: &str = "PRAGMA journal_mode=WAL; \
     PRAGMA synchronous=NORMAL; \
     PRAGMA foreign_keys=ON; \
     PRAGMA busy_timeout=5000;";

const MEMORY_INIT_PRAGMAS: &str = "PRAGMA foreign_keys=ON;";

/// Opens the pool for the file database and creates missing directories.
pub fn init_pool(path: &Path) -> Result<Pool> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|error| {
                DbError::Message(format!(
                    "Datenbankverzeichnis {} konnte nicht angelegt werden: {error}",
                    parent.display()
                ))
            })?;
        }
    }

    let manager =
        SqliteConnectionManager::file(path).with_init(|conn| conn.execute_batch(FILE_INIT_PRAGMAS));
    r2d2::Pool::builder()
        .max_size(4)
        .build(manager)
        .map_err(|error| {
            DbError::Message(format!(
                "Datenbankpool konnte nicht erstellt werden: {error}"
            ))
        })
}

/// Pool for tests with a single in-memory connection.
///
/// r2d2 creates a separate in-memory database for each connection; this pool
/// is therefore deliberately limited to exactly one connection. Multi-step
/// tests must use `init_pool` with a file.
pub fn init_memory_pool() -> Result<Pool> {
    let manager =
        SqliteConnectionManager::memory().with_init(|conn| conn.execute_batch(MEMORY_INIT_PRAGMAS));
    r2d2::Pool::builder()
        .max_size(1)
        .build(manager)
        .map_err(|error| {
            DbError::Message(format!(
                "In-Memory-Datenbankpool konnte nicht erstellt werden: {error}"
            ))
        })
}

/// All schema migrations in order. Never edit an already released migration;
/// add a new version instead.
const MIGRATIONS: &[(i64, &str)] = &[
    (1, include_str!("../migrations/0001_init.sql")),
    (2, include_str!("../migrations/0002_text_stats.sql")),
    (3, include_str!("../migrations/0003_lemmas.sql")),
    (4, include_str!("../migrations/0004_lemma_texts.sql")),
    (5, include_str!("../migrations/0005_text_difficulty.sql")),
    (6, include_str!("../migrations/0006_reading_stats.sql")),
    (7, include_str!("../migrations/0007_lemma_entities.sql")),
    (8, include_str!("../migrations/0008_term_pos.sql")),
    (
        9,
        include_str!("../migrations/0009_text_stats_likely_names.sql"),
    ),
    (10, include_str!("../migrations/0010_chapters.sql")),
    (11, include_str!("../migrations/0011_token_counts.sql")),
    (12, include_str!("../migrations/0012_status_history.sql")),
    (
        13,
        include_str!("../migrations/0013_token_counts_safety.sql"),
    ),
    (
        14,
        include_str!("../migrations/0014_form_frequency_rank.sql"),
    ),
    (15, include_str!("../migrations/0015_page_completion.sql")),
    (
        16,
        include_str!("../migrations/0016_phrase_lookup_index.sql"),
    ),
    (
        17,
        include_str!("../migrations/0017_terms_pos_identity.sql"),
    ),
    (
        18,
        include_str!("../migrations/0018_lemma_index_pos.sql"),
    ),
    (
        19,
        include_str!("../migrations/0019_family_one_level.sql"),
    ),
    (
        20,
        include_str!("../migrations/0020_lab_review.sql"),
    ),
    (
        21,
        include_str!("../migrations/0021_pages_fts.sql"),
    ),
    (
        22,
        include_str!("../migrations/0022_token_counts_key_index.sql"),
    ),
    (
        23,
        include_str!("../migrations/0023_review_exclusions.sql"),
    ),
    (
        24,
        include_str!("../migrations/0024_base_suggest_fold.sql"),
    ),
    (
        25,
        include_str!("../migrations/0025_phase4_search_and_indexes.sql"),
    ),
    (
        26,
        include_str!("../migrations/0026_schema_integrity.sql"),
    ),
    (
        27,
        include_str!("../migrations/0027_text_stats_dirty.sql"),
    ),
    (
        28,
        include_str!("../migrations/0028_page_formats.sql"),
    ),
];

/// Applies all pending migrations.
pub fn run_migrations(conn: &mut rusqlite::Connection) -> Result<()> {
    run_with_foreign_keys_disabled(conn, |conn| apply_migrations(conn, MIGRATIONS))
}

#[cfg(test)]
fn run_migrations_up_to(conn: &mut rusqlite::Connection, max_version: i64) -> Result<()> {
    let migrations: Vec<(i64, &str)> = MIGRATIONS
        .iter()
        .copied()
        .filter(|(version, _)| *version <= max_version)
        .collect();
    run_with_foreign_keys_disabled(conn, |conn| apply_migrations(conn, &migrations))
}

/// Runs migrations with foreign keys temporarily off so table rebuilds do not
/// trigger cascade deletes, then restores the original pragma setting.
fn run_with_foreign_keys_disabled(
    conn: &mut rusqlite::Connection,
    apply: impl FnOnce(&mut rusqlite::Connection) -> Result<()>,
) -> Result<()> {
    let enabled: bool = conn
        .query_row("PRAGMA foreign_keys", [], |row| row.get::<_, i64>(0))
        .map(|value| value != 0)
        .map_err(|error| {
            DbError::Message(format!(
                "PRAGMA foreign_keys konnte nicht gelesen werden: {error}"
            ))
        })?;
    if enabled {
        conn.execute_batch("PRAGMA foreign_keys = OFF").map_err(|error| {
            DbError::Message(format!(
                "PRAGMA foreign_keys konnte nicht deaktiviert werden: {error}"
            ))
        })?;
    }
    let result = apply(conn);
    let restore = if enabled {
        conn.execute_batch("PRAGMA foreign_keys = ON").map_err(|error| {
            DbError::Message(format!(
                "PRAGMA foreign_keys konnte nicht wieder aktiviert werden: {error}"
            ))
        })
    } else {
        Ok(())
    };
    result?;
    restore
}

fn apply_migrations(
    conn: &mut rusqlite::Connection,
    migrations: &[(i64, &str)],
) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
             version    INTEGER PRIMARY KEY,
             applied_at TEXT NOT NULL
         );",
    )
    .map_err(|error| {
        DbError::Message(format!(
            "Tabelle schema_migrations konnte nicht erstellt werden: {error}"
        ))
    })?;

    let tx = conn.transaction().map_err(|error| {
        DbError::Message(format!(
            "Migrationstransaktion konnte nicht begonnen werden: {error}"
        ))
    })?;
    for (version, sql) in migrations {
        let applied: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1)",
                [version],
                |row| row.get(0),
            )
            .map_err(|error| {
                DbError::Message(format!(
                    "Migrationsstatus konnte nicht gelesen werden: {error}"
                ))
            })?;
        if applied {
            continue;
        }
        tx.execute_batch(sql).map_err(|error| {
            DbError::Message(format!(
                "Migration {version:04} konnte nicht angewendet werden: {error}"
            ))
        })?;
        tx.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
            rusqlite::params![version, now_iso()],
        )
        .map_err(|error| {
            DbError::Message(format!(
                "Migrationsversion konnte nicht gespeichert werden: {error}"
            ))
        })?;
    }
    {
        let mut stmt = tx.prepare("PRAGMA foreign_key_check").map_err(|error| {
            DbError::Message(format!(
                "Fremdschluesselpruefung konnte nicht vorbereitet werden: {error}"
            ))
        })?;
        let mut rows = stmt.query([]).map_err(|error| {
            DbError::Message(format!(
                "Fremdschluesselpruefung konnte nicht ausgefuehrt werden: {error}"
            ))
        })?;
        if let Some(row) = rows.next().map_err(|error| {
            DbError::Message(format!(
                "Fremdschluesselpruefung konnte nicht gelesen werden: {error}"
            ))
        })? {
            let table: String = row.get(0).unwrap_or_default();
            let rowid: i64 = row.get(1).unwrap_or_default();
            let parent: String = row.get(2).unwrap_or_default();
            return Err(DbError::Message(format!(
                "Fremdschluesselverletzung nach Migration: {table} (rowid {rowid}) -> {parent}"
            )));
        }
    }
    tx.commit().map_err(|error| {
        DbError::Message(format!(
            "Migrationstransaktion konnte nicht abgeschlossen werden: {error}"
        ))
    })
}

/// Runs a database operation in a blocking thread.
pub async fn with_conn<T: Send + 'static>(
    pool: &Pool,
    f: impl FnOnce(&mut rusqlite::Connection) -> anyhow::Result<T> + Send + 'static,
) -> anyhow::Result<T> {
    let pool = pool.clone();
    tokio::task::spawn_blocking(move || {
        let mut conn = pool
            .get()
            .context("Datenbankverbindung konnte nicht bezogen werden")?;
        f(&mut conn)
    })
    .await
    .context("Datenbankaufgabe ist fehlgeschlagen")?
}

/// Writes a consistent copy of the open database with VACUUM INTO.
/// The target file must not yet exist; SQLite refuses to overwrite it.
pub fn vacuum_into(conn: &rusqlite::Connection, path: &Path) -> Result<()> {
    let path_str = path.to_str().ok_or_else(|| {
        DbError::Message("Der Pfad für den Datenbank-Snapshot ist kein gültiges UTF-8".to_string())
    })?;
    conn.execute("VACUUM INTO ?1", [path_str])
        .map_err(|error| {
            DbError::Message(format!(
                "Datenbank-Snapshot konnte nicht nach {path_str} geschrieben werden: {error}"
            ))
        })?;
    Ok(())
}

/// Current UTC timestamp in ISO 8601 format with a `Z` suffix.
pub(crate) fn now_iso() -> String {
    format_iso(chrono::Utc::now())
}

/// Formats a UTC timestamp in ISO 8601 format with a `Z` suffix.
pub(crate) fn format_iso(value: chrono::DateTime<chrono::Utc>) -> String {
    value.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Shared fixture for unit tests: a migrated file-backed pool in a temp
/// directory. The directory must stay alive alongside the pool. A file pool
/// (not in-memory) because several tests use more than one connection.
#[cfg(test)]
pub(crate) fn test_pool() -> (tempfile::TempDir, Pool) {
    let dir = tempfile::tempdir().unwrap();
    let pool = init_pool(&dir.path().join("t.db")).unwrap();
    {
        let mut conn = pool.get().unwrap();
        run_migrations(&mut conn).unwrap();
    }
    (dir, pool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_create_all_tables() {
        let pool = init_memory_pool().unwrap();
        let mut conn = pool.get().unwrap();
        run_migrations(&mut conn).unwrap();
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
            .unwrap();
        let names: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(std::result::Result::unwrap)
            .collect();
        for expected in [
            "terms",
            "term_attributes",
            "texts",
            "pages",
            "chapters",
            "settings",
            "app_meta",
            "text_word_stats",
            "text_stats_dirty",
            "text_difficulty",
            "lemma_index",
            "lemma_text_index",
            "lemma_text_entities",
            "lemma_text_scans",
            "reading_time_daily",
            "status_history",
            "text_token_counts",
            "review_cards",
            "review_logs",
            "review_exclusions",
            "pages_fts",
            "schema_migrations",
        ] {
            assert!(
                names.iter().any(|n| n == expected),
                "missing {expected}: {names:?}"
            );
        }
    }

    #[test]
    fn migrations_are_idempotent() {
        let pool = init_memory_pool().unwrap();
        let mut conn = pool.get().unwrap();
        run_migrations(&mut conn).unwrap();
        run_migrations(&mut conn).unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM schema_migrations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 28);
    }

    #[test]
    fn migration_25_upgrades_a_version_24_database() {
        let pool = init_memory_pool().unwrap();
        let mut conn = pool.get().unwrap();
        run_migrations(&mut conn).unwrap();

        // Simulate a database created by the previous schema version: drop
        // everything migration 25 added and remove its version stamp.
        let triggers: Vec<String> = {
            let mut stmt = conn
                .prepare(
                    "SELECT name FROM sqlite_master
                      WHERE type = 'trigger'
                        AND (name LIKE 'terms_fts_%' OR name LIKE 'vocabulary_stats_%')
                      ORDER BY name",
                )
                .unwrap();
            let rows = stmt.query_map([], |row| row.get(0)).unwrap();
            rows.map(std::result::Result::unwrap).collect()
        };
        for trigger in triggers {
            conn.execute_batch(&format!("DROP TRIGGER IF EXISTS {trigger};"))
                .unwrap();
        }
        conn.execute_batch(
            "DROP TABLE IF EXISTS terms_fts;
             DROP TABLE IF EXISTS vocabulary_stats;
             DELETE FROM schema_migrations WHERE version = 25;
             INSERT INTO terms (text, text_lc, meaning, example_sentence, frequency_rank, status, created_at, updated_at)
             VALUES ('Haus', 'haus', '', '', NULL, 0, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');",
        )
        .unwrap();

        run_migrations(&mut conn).unwrap();

        let matched: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM terms_fts WHERE terms_fts MATCH '\"haus\"'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(matched, 1, "migration must backfill the search index");
        for index in [
            "idx_pages_text",
            "idx_chapters_text",
            "idx_lemma_text_index_text",
            "idx_lemma_text_entities_text",
            "idx_terms_status",
        ] {
            let dropped: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = ?1)",
                    [index],
                    |row| row.get(0),
                )
                .unwrap();
            assert!(!dropped, "redundant index {index} must be dropped");
        }
        let dirty: i64 = conn
            .query_row("SELECT dirty FROM vocabulary_stats WHERE id = 1", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(dirty, 1, "upgraded database starts with a dirty cached count");
    }

    #[test]
    fn migration_26_upgrades_a_version_25_database_and_enforces_integrity() {
        let pool = init_memory_pool().unwrap();
        let mut conn = pool.get().unwrap();
        run_migrations_up_to(&mut conn, 25).unwrap();
        conn.execute_batch(
            "INSERT INTO texts (id, title, source, created_at, current_page)
             VALUES (1, 'Buch', 'paste', '2026-01-01T00:00:00Z', 1);
             INSERT INTO pages (id, text_id, page_number, content, word_count, seconds_viewed, bottom_reached)
             VALUES (1, 1, 1, 'Haus Baum', 2, 5, 1);
             INSERT INTO chapters (id, text_id, chapter_number, title, start_page, end_page)
             VALUES (1, 1, 1, 'Kapitel', 1, 1);
             INSERT INTO terms
                 (id, text, text_lc, pos, meaning, example_sentence, frequency_rank, status,
                  parent_id, parent_source, created_at, updated_at)
             VALUES
                 (1, 'Haus', 'haus', 'noun', 'house', '', 10, 0, NULL, NULL, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                 (2, 'Form', 'form', 'noun', '', '', NULL, 0, 1, 'manual', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                 (3, 'Alt', 'alt', NULL, '', '', NULL, 0, 1, 'csv', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                 (4, 'Stale', 'stale', '', '', '', NULL, 0, NULL, 'auto', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
             INSERT INTO term_attributes (term_id, key, value) VALUES (2, 'gender', 'das');
             INSERT INTO settings (key, value) VALUES
                 ('language', 'en'),
                 ('pos_sync_stamp', 'v2|legacy');
             INSERT INTO reading_time_daily (day, seconds, updated_at)
             VALUES ('2026-12-01', 5, '2026-12-01T00:00:00Z');
             INSERT INTO review_cards
                 (id, term_id, due_at, context_surface, context_sentence, context_text_id,
                  context_page_number, created_at, updated_at)
             VALUES (1, 1, '2026-12-02T00:00:00Z', 'Haus', 'Haus Baum', 1, 1,
                     '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
             INSERT INTO review_logs
                 (id, card_id, term_id, rating, reviewed_at, elapsed_days, scheduled_days,
                  stability_after, stability_fast_after, difficulty_after)
             VALUES (1, 1, 1, 3, '2026-12-01T00:00:00Z', 1, 2, 1, 1, 3);
             INSERT INTO review_exclusions (term_id, excluded_at)
             VALUES (3, '2026-12-01T00:00:00Z');
             INSERT INTO status_history (id, action, created_at, payload)
             VALUES (1, 'quick_status', '2026-12-01T00:00:00Z', '[[1,1]]');",
        )
        .unwrap();

        run_migrations(&mut conn).unwrap();

        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            28
        );
        assert_eq!(
            conn.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))
                .unwrap(),
            "ok"
        );
        assert!(conn
            .prepare("PRAGMA foreign_key_check")
            .unwrap()
            .query([])
            .unwrap()
            .next()
            .unwrap()
            .is_none());

        // Legacy data cleanup and preservation.
        assert_eq!(
            conn.query_row(
                "SELECT parent_source FROM terms WHERE id = 3",
                [],
                |row| row.get::<_, Option<String>>(0)
            )
            .unwrap()
            .as_deref(),
            Some("csv")
        );
        assert_eq!(
            conn.query_row(
                "SELECT parent_source FROM terms WHERE id = 4",
                [],
                |row| row.get::<_, Option<String>>(0)
            )
            .unwrap(),
            None
        );
        assert_eq!(
            conn.query_row("SELECT pos FROM terms WHERE id = 3", [], |row| row
                .get::<_, String>(0))
                .unwrap(),
            ""
        );
        let pos_not_null: i64 = conn
            .prepare("PRAGMA table_info(terms)")
            .unwrap()
            .query_map([], |row| Ok((row.get::<_, String>(1)?, row.get::<_, i64>(3)?)))
            .unwrap()
            .map(std::result::Result::unwrap)
            .find(|(name, _)| name == "pos")
            .unwrap()
            .1;
        assert_eq!(pos_not_null, 1, "pos must be NOT NULL");

        // Internal metadata was moved out of user settings.
        let internal_in_settings: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM settings
                  WHERE key IN ('pos_sync_stamp', 'stats_likely_names_backfill')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(internal_in_settings, 0);
        let meta_rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM app_meta", [], |row| row.get(0))
            .unwrap();
        assert_eq!(meta_rows, 2);
        let language: String = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'language'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(language, "en");

        // Schema hardening.
        assert!(conn
            .execute(
                "UPDATE terms SET status = 99 WHERE id = 1",
                []
            )
            .is_err());
        assert!(conn
            .execute(
                "INSERT INTO texts (title, source, created_at, current_page)
                 VALUES ('X', 'file', '2026-01-01T00:00:00Z', 1)",
                []
            )
            .is_err());
        assert!(conn
            .execute(
                "INSERT INTO terms (text, text_lc, pos, created_at, updated_at)
                 VALUES ('X', 'x', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                []
            )
            .is_ok(), "pos default must be empty string");
        let default_pos: String = conn
            .query_row("SELECT pos FROM terms WHERE text_lc = 'x'", [], |row| row.get(0))
            .unwrap();
        assert_eq!(default_pos, "");
        assert!(conn
            .execute(
                "INSERT INTO terms (text, text_lc, pos, frequency_rank, created_at, updated_at)
                 VALUES ('Y', 'y', '', 0, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                []
            )
            .is_err());

        // Context columns are gone, review logs have the terms FK, and newer
        // indexes/triggers are in place.
        let context_column: i64 = conn
            .prepare("PRAGMA table_info(review_cards)")
            .unwrap()
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .map(std::result::Result::unwrap)
            .filter(|name| name.starts_with("context_"))
            .count() as i64;
        assert_eq!(context_column, 0);
        let review_terms_fk: i64 = conn
            .prepare("PRAGMA foreign_key_list(review_logs)")
            .unwrap()
            .query_map([], |row| row.get::<_, String>(2))
            .unwrap()
            .map(std::result::Result::unwrap)
            .filter(|table| table == "terms")
            .count() as i64;
        assert_eq!(review_terms_fk, 1);
        for (index, exists) in [
            ("idx_lemma_text_index_surface", false),
            ("idx_lemma_text_index_pair", true),
            ("idx_term_attributes_key", true),
            ("idx_terms_updated_at", true),
            ("idx_terms_text_lc_pos", true),
        ] {
            let found: i64 = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = ?1)",
                    [index],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(found != 0, exists, "index {index}");
        }
        for trigger in ["trg_terms_pos_default_insert", "trg_terms_pos_default_update"] {
            let found: i64 = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name = ?1)",
                    [trigger],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(found, 0, "obsolete trigger {trigger}");
        }
        let pages_fts_trigger: String = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type = 'trigger' AND name = 'pages_fts_au'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let pages_fts_trigger = pages_fts_trigger.to_lowercase();
        assert!(pages_fts_trigger.contains("update of content on pages"));
        assert!(pages_fts_trigger.contains("when old.content is not new.content"));
        let terms_fts_trigger: String = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type = 'trigger' AND name = 'terms_fts_au'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(terms_fts_trigger.to_lowercase().contains("when old.text_lc is not new.text_lc"));

        // Reading-progress updates must not touch the page FTS index. SQLite's
        // total_changes includes trigger changes, so a single row update must
        // report exactly one change.
        let before_changes = conn.total_changes();
        conn.execute(
            "UPDATE pages SET seconds_viewed = seconds_viewed + 1 WHERE id = 1",
            [],
        )
        .unwrap();
        assert_eq!(
            conn.total_changes() - before_changes,
            1,
            "progress-only page updates triggered an FTS write"
        );
        let fts_content: String = conn
            .query_row(
                "SELECT content FROM pages_fts WHERE rowid = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(fts_content, "Haus Baum");

        // Parent deletion clears parent_source through the new trigger.
        conn.execute("DELETE FROM terms WHERE id = 1", []).unwrap();
        let form_source: Option<String> = conn
            .query_row(
                "SELECT parent_source FROM terms WHERE id = 2",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(form_source, None);

        // FTS indexes remain rebuilt and functional.
        let term_matches: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM terms_fts WHERE terms_fts MATCH '\"form\"'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(term_matches, 1);
        let page_matches: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pages_fts WHERE pages_fts MATCH 'Baum'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(page_matches, 1);
    }

    #[test]
    fn file_db_uses_wal_and_foreign_keys() {
        let dir = tempfile::tempdir().unwrap();
        let pool = init_pool(&dir.path().join("test.db")).unwrap();
        let conn = pool.get().unwrap();
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        let fk: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
        assert_eq!(fk, 1);
    }

    #[test]
    fn legacy_stamp_without_token_counts_table_is_healed() {
        let pool = init_memory_pool().unwrap();
        let mut conn = pool.get().unwrap();
        run_migrations(&mut conn).unwrap();
        // Simulate the legacy database: version 11 stamped as applied by an
        // older build, but the token-counts table was never created by it.
        // Migration 13 must heal this on the next startup.
        conn.execute_batch(
            "DROP TABLE text_token_counts; DELETE FROM schema_migrations WHERE version = 13;",
        )
        .unwrap();
        run_migrations(&mut conn).unwrap();
        let exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'text_token_counts')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(exists, "migration 13 must recreate text_token_counts");
        conn.execute(
            "INSERT INTO texts (title, source, created_at, current_page) VALUES ('T', 'paste', '2026-01-01T00:00:00Z', 1)",
            [],
        )
        .unwrap();
        let text_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO text_token_counts (text_id, key, display, hits) VALUES (?1, 'haus', 'Haus', 3)",
            [text_id],
        )
        .unwrap();
    }

    #[test]
    fn migration_14_clears_frequency_ranks_on_forms_only() {
        let pool = init_memory_pool().unwrap();
        let mut conn = pool.get().unwrap();
        run_migrations(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO terms (text, text_lc, meaning, example_sentence, frequency_rank, status, created_at, updated_at) VALUES ('Haus', 'haus', '', '', 10, 0, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        let base_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO terms (text, text_lc, meaning, example_sentence, frequency_rank, status, parent_id, created_at, updated_at) VALUES ('Häuser', 'häuser', '', '', 999, 0, ?1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [base_id],
        )
        .unwrap();
        conn.execute("DELETE FROM schema_migrations WHERE version = 14", [])
            .unwrap();
        run_migrations(&mut conn).unwrap();
        let form_rank: Option<i64> = conn
            .query_row(
                "SELECT frequency_rank FROM terms WHERE text_lc = 'häuser'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let base_rank: Option<i64> = conn
            .query_row(
                "SELECT frequency_rank FROM terms WHERE text_lc = 'haus'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(form_rank, None);
        assert_eq!(base_rank, Some(10));
    }

    #[test]
    fn migration_19_flattens_family_chains_and_blocks_new_ones() {
        let pool = init_memory_pool().unwrap();
        let mut conn = pool.get().unwrap();
        run_migrations(&mut conn).unwrap();
        // Simulate a legacy database that still has a chain and no triggers.
        conn.execute_batch(
            "DROP TRIGGER IF EXISTS trg_terms_parent_one_level_insert;
             DROP TRIGGER IF EXISTS trg_terms_parent_one_level_update;
             DELETE FROM schema_migrations WHERE version = 19;
             INSERT INTO terms (text, text_lc, pos, meaning, example_sentence, status, parent_id, created_at, updated_at)
             VALUES ('A', 'a', '', '', '', 0, NULL, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
             INSERT INTO terms (text, text_lc, pos, meaning, example_sentence, status, parent_id, created_at, updated_at)
             VALUES ('B', 'b', '', '', '', 0, 1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
             INSERT INTO terms (text, text_lc, pos, meaning, example_sentence, status, parent_id, created_at, updated_at)
             VALUES ('C', 'c', '', '', '', 0, 2, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
             INSERT INTO terms (text, text_lc, pos, meaning, example_sentence, status, parent_id, created_at, updated_at)
             VALUES ('D', 'd', '', '', '', 0, 3, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');",
        )
        .unwrap();
        run_migrations(&mut conn).unwrap();
        let parent_of = |key: &str| -> Option<i64> {
            conn.query_row(
                "SELECT parent_id FROM terms WHERE text_lc = ?1",
                [key],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(parent_of("a"), None);
        assert_eq!(parent_of("b"), Some(1));
        assert_eq!(parent_of("c"), Some(1), "deep leaf flattened to the root");
        assert_eq!(parent_of("d"), Some(1), "chain leaf flattened to the root");

        // Once the chain is flattened, a form cannot become a base again.
        let blocked = conn.execute("UPDATE terms SET parent_id = 2 WHERE text_lc = 'x'", []);
        assert!(blocked.is_ok(), "no x row is simply a zero-row update");
        let blocked = conn.execute(
            "INSERT INTO terms (text, text_lc, pos, meaning, example_sentence, status, parent_id, created_at, updated_at)
             VALUES ('E', 'e', '', '', '', 0, 2, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        );
        assert!(blocked.is_err(), "a form must not become a parent");
        let blocked = conn.execute(
            "UPDATE terms SET parent_id = 2 WHERE text_lc = 'a'",
            [],
        );
        assert!(blocked.is_err(), "a base with children must not become a form");
    }

    #[test]
    fn migration_16_phrase_index_is_used_by_phrase_lookup() {
        let pool = init_memory_pool().unwrap();
        let mut conn = pool.get().unwrap();
        run_migrations(&mut conn).unwrap();
        let mut stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN SELECT id FROM terms \
                 WHERE instr(text_lc, ' ') > 0 ORDER BY LENGTH(text_lc) DESC LIMIT 1000",
            )
            .unwrap();
        let details: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(3))
            .unwrap()
            .map(std::result::Result::unwrap)
            .collect();
        assert!(
            details
                .iter()
                .any(|detail| detail.contains("idx_terms_phrases")),
            "phrase lookup does not use the partial index: {details:?}"
        );
    }

    #[tokio::test]
    async fn with_conn_roundtrips() {
        let pool = init_memory_pool().unwrap();
        with_conn(&pool, |c| {
            run_migrations(c)?;
            Ok(42)
        })
        .await
        .unwrap();
    }
}
