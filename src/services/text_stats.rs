//! Calculates a text's word status distribution for the library.

use std::collections::HashMap;

use anyhow::Result;

use crate::models::Status;
use crate::repo::{TermRepo, TextRepo, TextWordStats};

/// Scans all pages of a text, counts each distinct word exactly
/// once and stores the distribution. Words without a vocabulary row count as
/// unknown. Likely names are left out of the unknown count when the book has
/// been lemmatized. Returns `None` if the text does not exist.
pub fn calculate_text_stats(
    conn: &mut rusqlite::Connection,
    text_id: i64,
) -> Result<Option<TextWordStats>> {
    let total_words = {
        let texts = TextRepo::new(&*conn);
        if texts.get(text_id)?.is_none() {
            return Ok(None);
        }
        texts.total_words(text_id)?
    };

    crate::services::text_import::ensure_token_counts(conn, text_id)?;
    let texts = TextRepo::new(conn);
    let keys: Vec<String> = texts
        .token_counts(text_id)?
        .into_iter()
        .map(|row| row.key)
        .collect();
    let unique_words = keys.len() as i64;

    let likely_names = crate::repo::LemmaRepo::new(conn).likely_name_surfaces(text_id)?;
    let grouped = crate::services::senses::group_by_key(TermRepo::new(conn).find_by_lcs(&keys)?);
    let hints = crate::repo::LemmaRepo::new(conn).dominant_pos_by_surface(text_id)?;
    let terms = crate::services::senses::resolve_all(&grouped, &hints);
    let status_by_key: HashMap<&str, Status> = terms
        .iter()
        .map(|(key, term)| (key.as_str(), term.status))
        .collect();

    let mut counts = [0i64; 4];
    let mut likely_names_excluded = 0i64;
    for key in &keys {
        match status_by_key.get(key.as_str()).copied() {
            Some(Status::Unknown) | None => {
                if likely_names.contains(key) {
                    likely_names_excluded += 1;
                } else {
                    counts[Status::Unknown.as_i32() as usize] += 1;
                }
            }
            Some(status) => {
                if let Some(slot) = counts.get_mut(status.as_i32() as usize) {
                    *slot += 1;
                }
            }
        }
    }

    let stats = TextWordStats {
        total_words,
        unique_words,
        unknown: counts[0],
        learning: counts[1],
        known: counts[2],
        ignored: counts[3],
        likely_names: likely_names_excluded,
        calculated_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    };
    texts.save_word_stats(text_id, &stats)?;
    Ok(Some(stats))
}

/// Recalculates only texts that already have a stored snapshot. Used for the
/// one-time likely-name backfill after the schema update.
pub fn refresh_stored_text_stats(conn: &mut rusqlite::Connection) -> Result<usize> {
    let ids: Vec<i64> = TextRepo::new(conn).stored_stat_text_ids()?;
    let mut refreshed = 0;
    for text_id in ids {
        if calculate_text_stats(conn, text_id)?.is_some() {
            refreshed += 1;
        }
    }
    Ok(refreshed)
}

/// Calculates the distribution for all existing texts.
pub fn calculate_all_text_stats(conn: &mut rusqlite::Connection) -> Result<usize> {
    let ids: Vec<i64> = TextRepo::new(conn)
        .list()?
        .into_iter()
        .map(|text| text.id)
        .collect();
    let mut calculated = 0;
    for text_id in ids {
        if calculate_text_stats(conn, text_id)?.is_some() {
            calculated += 1;
        }
    }
    Ok(calculated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Status;
    use crate::repo::TermRepo;

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    #[test]
    fn counts_distinct_words_and_missing_terms_as_unknown() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let summary =
            crate::services::import_text(&mut conn, "Test", "Haus Haus Baum. Katze Hund.", 150)
                .unwrap();
        TermRepo::new(&conn)
            .upsert_seed("Haus", "house", "", None, Status::Known, &[])
            .unwrap();
        TermRepo::new(&conn)
            .upsert_seed("Baum", "tree", "", None, Status::Learning, &[])
            .unwrap();
        TermRepo::new(&conn)
            .upsert_seed("Katze", "", "", None, Status::Unknown, &[])
            .unwrap();

        let stats = calculate_text_stats(&mut conn, summary.text_id)
            .unwrap()
            .unwrap();
        assert_eq!(stats.total_words, 5);
        assert_eq!(stats.unique_words, 4);
        assert_eq!(stats.known, 1);
        assert_eq!(stats.learning, 1);
        assert_eq!(stats.unknown, 2);
        assert_eq!(stats.ignored, 0);
        assert_eq!(stats.likely_names, 0);
        assert_eq!(stats.counted_words(), 4);
        assert!(!stats.calculated_at.is_empty());

        let stored = TextRepo::new(&conn)
            .word_stats(summary.text_id)
            .unwrap()
            .unwrap();
        assert_eq!(stored, stats);
    }

    #[test]
    fn excludes_likely_names_from_unknown() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let summary =
            crate::services::import_text(&mut conn, "Test", "Anna Haus Baum.", 150).unwrap();
        conn.execute(
            "INSERT INTO lemma_text_index
                 (text_id, surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES (?1, 'anna', 'anna', 'Anna', 'PROPN', 1, '2026-12-08T00:00:00Z')",
            [summary.text_id],
        )
        .unwrap();

        let stats = calculate_text_stats(&mut conn, summary.text_id)
            .unwrap()
            .unwrap();
        assert_eq!(stats.unique_words, 3);
        assert_eq!(stats.unknown, 2);
        assert_eq!(stats.likely_names, 1);
        assert_eq!(stats.counted_words(), 2);

        TermRepo::new(&conn)
            .upsert_seed("Anna", "", "", None, Status::Known, &[])
            .unwrap();
        let stats = calculate_text_stats(&mut conn, summary.text_id)
            .unwrap()
            .unwrap();
        assert_eq!(stats.known, 1);
        assert_eq!(stats.unknown, 2);
        assert_eq!(
            stats.likely_names, 0,
            "a likely name that is already Known must not be excluded again"
        );
        assert_eq!(stats.counted_words(), 3);
    }

    #[test]
    fn refresh_only_recalculates_existing_snapshots() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let first = crate::services::import_text(&mut conn, "Eins", "Haus Baum.", 150).unwrap();
        let second = crate::services::import_text(&mut conn, "Zwei", "Katze Hund.", 150).unwrap();
        calculate_text_stats(&mut conn, first.text_id).unwrap();

        let refreshed = refresh_stored_text_stats(&mut conn).unwrap();
        assert_eq!(refreshed, 1);
        let repo = TextRepo::new(&conn);
        assert!(repo.word_stats(first.text_id).unwrap().is_some());
        assert!(repo.word_stats(second.text_id).unwrap().is_none());
    }

    #[test]
    fn recalculation_reflects_changed_statuses() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let summary = crate::services::import_text(&mut conn, "Test", "Haus Baum.", 150).unwrap();
        let first = calculate_text_stats(&mut conn, summary.text_id)
            .unwrap()
            .unwrap();
        assert_eq!(first.unknown, 2);

        TermRepo::new(&conn)
            .upsert_seed("Haus", "", "", None, Status::Known, &[])
            .unwrap();
        let second = calculate_text_stats(&mut conn, summary.text_id)
            .unwrap()
            .unwrap();
        assert_eq!(second.known, 1);
        assert_eq!(second.unknown, 1);
    }

    #[test]
    fn missing_text_returns_none() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        assert!(calculate_text_stats(&mut conn, 999).unwrap().is_none());
    }

    #[test]
    fn all_texts_are_calculated() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        crate::services::import_text(&mut conn, "Eins", "Haus Baum.", 150).unwrap();
        crate::services::import_text(&mut conn, "Zwei", "Katze Hund.", 150).unwrap();
        assert_eq!(calculate_all_text_stats(&mut conn).unwrap(), 2);
        assert_eq!(TextRepo::new(&conn).all_word_stats().unwrap().len(), 2);
    }
}
