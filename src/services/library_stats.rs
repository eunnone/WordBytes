//! Generation-based dirty tracking for automatic library status-bar and
//! difficulty snapshots.
//!
//! Mutations only bump generation counters in `text_stats_dirty`; no work is
//! done while the user is reading. When the Library page is requested, one
//! dirty text is refreshed inline and larger batches run in the background.

use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};

use crate::services::{calculate_text_difficulty, calculate_text_stats};

/// One dirty text row with generation snapshots read before recomputation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirtyText {
    pub text_id: i64,
    pub stats_gen: i64,
    pub difficulty_gen: i64,
}

/// Increments the dirty generation for one book. Zero means clean; any
/// positive value is a snapshot that the worker later clears with compare-and-clear.
pub fn mark_text_dirty(
    conn: &Connection,
    text_id: i64,
    stats: bool,
    difficulty: bool,
) -> Result<()> {
    if !stats && !difficulty {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO text_stats_dirty (text_id, stats_dirty_gen, difficulty_dirty_gen)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(text_id) DO UPDATE SET
             stats_dirty_gen = stats_dirty_gen + excluded.stats_dirty_gen,
             difficulty_dirty_gen = difficulty_dirty_gen + excluded.difficulty_dirty_gen",
        params![text_id, stats as i64, difficulty as i64],
    )?;
    Ok(())
}

/// Marks several books dirty, deduplicating IDs.
pub fn mark_texts_dirty(
    conn: &Connection,
    text_ids: &[i64],
    stats: bool,
    difficulty: bool,
) -> Result<()> {
    if !stats && !difficulty {
        return Ok(());
    }
    let unique: HashSet<i64> = text_ids.iter().copied().collect();
    for text_id in unique {
        mark_text_dirty(conn, text_id, stats, difficulty)?;
    }
    Ok(())
}

/// Marks only the books whose token counts contain one of `keys`.
pub fn mark_texts_for_keys(
    conn: &Connection,
    keys: &[String],
    stats: bool,
    difficulty: bool,
) -> Result<()> {
    if !stats && !difficulty || keys.is_empty() {
        return Ok(());
    }
    let unique: Vec<String> = keys
        .iter()
        .map(|key| key.trim())
        .filter(|key| !key.is_empty())
        .map(str::to_string)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut ids = HashSet::new();
    for chunk in unique.chunks(400) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT DISTINCT text_id FROM text_token_counts WHERE key IN ({placeholders})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(chunk.iter()), |row| row.get(0))?;
        for row in rows {
            ids.insert(row?);
        }
    }
    let ids: Vec<i64> = ids.into_iter().collect();
    mark_texts_dirty(conn, &ids, stats, difficulty)
}

/// Marks every text containing any member of the given family roots.
pub fn mark_families_dirty(
    conn: &Connection,
    roots: &[i64],
    stats: bool,
    difficulty: bool,
) -> Result<()> {
    if !stats && !difficulty || roots.is_empty() {
        return Ok(());
    }
    let roots: Vec<i64> = roots
        .iter()
        .copied()
        .filter(|id| *id > 0)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut keys = HashSet::new();
    for chunk in roots.chunks(400) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT text_lc FROM terms
              WHERE id IN ({placeholders}) OR parent_id IN ({placeholders})"
        );
        let mut values: Vec<i64> = Vec::with_capacity(chunk.len() * 2);
        values.extend_from_slice(chunk);
        values.extend_from_slice(chunk);
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(values.iter()), |row| {
            row.get::<_, String>(0)
        })?;
        for row in rows {
            keys.insert(row?);
        }
    }
    let keys: Vec<String> = keys.into_iter().collect();
    mark_texts_for_keys(conn, &keys, stats, difficulty)
}

/// Marks the family containing `term_id` dirty. Also works if `term_id` is a
/// linked form.
pub fn mark_family_dirty(
    conn: &Connection,
    term_id: i64,
    stats: bool,
    difficulty: bool,
) -> Result<()> {
    if term_id <= 0 || (!stats && !difficulty) {
        return Ok(());
    }
    let root: Option<i64> = conn
        .query_row(
            "SELECT COALESCE(parent_id, id) FROM terms WHERE id = ?1",
            [term_id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(root) = root {
        mark_families_dirty(conn, &[root], stats, difficulty)?;
    }
    Ok(())
}

/// Marks every existing text dirty (used for global vocabulary changes and
/// migration backfills).
pub fn mark_all_texts_dirty(conn: &Connection, stats: bool, difficulty: bool) -> Result<()> {
    if !stats && !difficulty {
        return Ok(());
    }
    conn.execute(
        "INSERT OR IGNORE INTO text_stats_dirty (text_id, stats_dirty_gen, difficulty_dirty_gen)
         SELECT id, 0, 0 FROM texts",
        [],
    )?;
    conn.execute(
        "UPDATE text_stats_dirty
            SET stats_dirty_gen = stats_dirty_gen + ?1,
                difficulty_dirty_gen = difficulty_dirty_gen + ?2
          WHERE text_id IN (SELECT id FROM texts)",
        params![stats as i64, difficulty as i64],
    )?;
    Ok(())
}

/// Returns all currently dirty rows, ordered deterministically.
pub fn dirty_rows(conn: &Connection) -> Result<Vec<DirtyText>> {
    let mut stmt = conn.prepare(
        "SELECT text_id, stats_dirty_gen, difficulty_dirty_gen
           FROM text_stats_dirty
          WHERE stats_dirty_gen <> 0 OR difficulty_dirty_gen <> 0
          ORDER BY text_id",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(DirtyText {
            text_id: row.get(0)?,
            stats_gen: row.get(1)?,
            difficulty_gen: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Recomputes one dirty row and clears each processed generation with a
/// compare-and-clear (`WHERE gen = snapshot_gen`). If another mutation bumped
/// a generation while we were computing, that flag stays dirty.
pub fn process_dirty_row(conn: &mut Connection, row: DirtyText) -> Result<()> {
    if row.stats_gen > 0 {
        let _ = calculate_text_stats(conn, row.text_id)?;
        conn.execute(
            "UPDATE text_stats_dirty
                SET stats_dirty_gen = 0
              WHERE text_id = ?1 AND stats_dirty_gen = ?2",
            params![row.text_id, row.stats_gen],
        )?;
    }
    if row.difficulty_gen > 0 {
        calculate_text_difficulty(conn, row.text_id)?;
        conn.execute(
            "UPDATE text_stats_dirty
                SET difficulty_dirty_gen = 0
              WHERE text_id = ?1 AND difficulty_dirty_gen = ?2",
            params![row.text_id, row.difficulty_gen],
        )?;
    }
    Ok(())
}

/// Processes all currently dirty rows once. Errors are logged and leave the
/// affected generation dirty for a later Library visit.
pub fn process_dirty_rows(conn: &mut Connection) -> usize {
    let rows = match dirty_rows(conn) {
        Ok(rows) => rows,
        Err(error) => {
            tracing::warn!("Dirty library stats could not be listed: {error:#}");
            return 0;
        }
    };
    let mut processed = 0;
    for row in rows {
        match process_dirty_row(conn, row) {
            Ok(()) => processed += 1,
            Err(error) => {
                tracing::warn!(
                    "Library snapshot refresh failed for text {}: {error:#}",
                    row.text_id
                );
            }
        }
    }
    processed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Status;
    use crate::repo::{TermRepo, TextRepo};
    use crate::services::import_text;

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    #[test]
    fn marking_and_processing_clears_generations() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let summary = import_text(&mut conn, "Buch", "Haus Baum Katze", 150).unwrap();
        let text_id = summary.text_id;

        // Import marks both flags dirty.
        let rows = dirty_rows(&conn).unwrap();
        assert_eq!(
            rows,
            vec![DirtyText {
                text_id,
                stats_gen: 1,
                difficulty_gen: 1
            }]
        );
        let processed = process_dirty_rows(&mut conn);
        assert_eq!(processed, 1);
        assert!(dirty_rows(&conn).unwrap().is_empty());
        assert!(TextRepo::new(&conn).word_stats(text_id).unwrap().is_some());
    }

    #[test]
    fn concurrent_mark_survives_compare_and_clear() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let summary = import_text(&mut conn, "Buch", "Haus Baum", 150).unwrap();
        let text_id = summary.text_id;
        let snapshot = dirty_rows(&conn).unwrap().remove(0);
        assert_eq!(snapshot.stats_gen, 1);

        // Simulate a status change arriving while the worker is computing.
        mark_text_dirty(&conn, text_id, true, false).unwrap();
        assert_eq!(
            dirty_rows(&conn).unwrap(),
            vec![DirtyText {
                text_id,
                stats_gen: 2,
                difficulty_gen: 1
            }]
        );
        process_dirty_row(&mut conn, snapshot).unwrap();
        // The bumped stats generation is not cleared; difficulty was not
        // bumped, so its snapshot generation clears independently.
        assert_eq!(
            dirty_rows(&conn).unwrap(),
            vec![DirtyText {
                text_id,
                stats_gen: 2,
                difficulty_gen: 0
            }]
        );
        // A fresh process clears the remaining dirty generation.
        process_dirty_rows(&mut conn);
        assert!(dirty_rows(&conn).unwrap().is_empty());
    }

    #[test]
    fn status_change_marks_only_books_containing_the_key() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let first = import_text(&mut conn, "A", "Haus Baum.", 150).unwrap();
        let second = import_text(&mut conn, "B", "Katze Hund.", 150).unwrap();
        process_dirty_rows(&mut conn);
        assert!(dirty_rows(&conn).unwrap().is_empty());

        // The family helper marks only books that contain the family key.
        TermRepo::new(&conn)
            .upsert_seed("Haus", "", "", None, Status::Unknown, &[])
            .unwrap();
        let term = TermRepo::new(&conn).find_by_lc("haus").unwrap().unwrap();
        mark_family_dirty(&conn, term.id, true, false).unwrap();
        assert_eq!(
            dirty_rows(&conn).unwrap(),
            vec![DirtyText {
                text_id: first.text_id,
                stats_gen: 1,
                difficulty_gen: 0
            }]
        );
        assert!(dirty_rows(&conn)
            .unwrap()
            .iter()
            .all(|row| row.text_id != second.text_id));
    }

    #[test]
    fn status_service_marks_only_matching_books_for_stats() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let first = import_text(&mut conn, "A", "Haus Baum.", 150).unwrap();
        let second = import_text(&mut conn, "B", "Katze Hund.", 150).unwrap();
        process_dirty_rows(&mut conn);
        assert!(dirty_rows(&conn).unwrap().is_empty());

        TermRepo::new(&conn)
            .upsert_seed("Haus", "", "", None, Status::Unknown, &[])
            .unwrap();
        let term = TermRepo::new(&conn).find_by_lc("haus").unwrap().unwrap();
        let changed =
            crate::services::families::set_status(&conn, term.id, Status::Known).unwrap();
        assert_eq!(changed, 1);

        let rows = dirty_rows(&conn).unwrap();
        assert_eq!(
            rows,
            vec![DirtyText {
                text_id: first.text_id,
                stats_gen: 1,
                difficulty_gen: 0
            }]
        );
        assert!(rows.iter().all(|row| row.text_id != second.text_id));
    }

    #[test]
    fn page_edit_marks_that_text_for_both_flags() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let summary = import_text(&mut conn, "T", "Haus Baum.", 150).unwrap();
        process_dirty_rows(&mut conn);
        assert!(dirty_rows(&conn).unwrap().is_empty());

        crate::services::update_page_text(&mut conn, summary.text_id, 1, "Haus Katze.")
            .unwrap();
        assert_eq!(
            dirty_rows(&conn).unwrap(),
            vec![DirtyText {
                text_id: summary.text_id,
                stats_gen: 1,
                difficulty_gen: 1
            }]
        );
    }

    #[test]
    fn mark_all_marks_every_existing_text() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let first = import_text(&mut conn, "A", "Haus.", 150).unwrap();
        let second = import_text(&mut conn, "B", "Baum.", 150).unwrap();
        process_dirty_rows(&mut conn);
        assert!(dirty_rows(&conn).unwrap().is_empty());

        mark_all_texts_dirty(&conn, true, true).unwrap();
        assert_eq!(
            dirty_rows(&conn).unwrap(),
            vec![
                DirtyText {
                    text_id: first.text_id,
                    stats_gen: 1,
                    difficulty_gen: 1
                },
                DirtyText {
                    text_id: second.text_id,
                    stats_gen: 1,
                    difficulty_gen: 1
                }
            ]
        );
    }
}
