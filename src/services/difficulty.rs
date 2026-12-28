//! Objective vocabulary difficulty for texts.
//!
//! The rank map is loaded once per calculation run. Text tokens come from the
//! per-text lemma index when it exists; otherwise the page text is segmented
//! and surface forms are used. Inflected forms resolve to their base word's
//! rank through `terms.parent_id`.

use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use rusqlite::Connection;

use crate::repo::{DifficultyRepo, TextDifficulty, TextRepo};

/// Words above this rank count as rare.
const TOP_RANK: i64 = 5_000;

/// In-memory mapping of normalized word to rank and base word.
pub struct DifficultyContext {
    ranks: HashMap<String, crate::domain::RankEntry>,
}

impl DifficultyContext {
    /// Loads all vocabulary in one go. That is currently well under
    /// 100,000 rows and thus a few megabytes.
    pub fn load(conn: &Connection) -> Result<Self> {
        let rank_entries = DifficultyRepo::new(conn).rank_entries()?;
        Ok(Self {
            ranks: crate::domain::rank_map_from_entries(rank_entries),
        })
    }

    /// Resolves a key via base words. At most three steps
    /// prevent infinite loops on faulty links.
    fn resolve(&self, key: &str) -> Option<i64> {
        crate::domain::resolve_rank(&self.ranks, key)
    }

    /// Calculates and stores the difficulty of a text.
    pub fn calculate(&self, conn: &Connection, text_id: i64) -> Result<Option<TextDifficulty>> {
        let texts = TextRepo::new(conn);
        if texts.get(text_id)?.is_none() {
            return Ok(None);
        }

        let mut weights: BTreeMap<i64, i64> = BTreeMap::new();
        let mut total_hits = 0i64;
        let mut unlisted_hits = 0i64;
        let mut outside_top_hits = 0i64;

        let lemma_entries = crate::repo::LemmaRepo::new(conn).entries_for_text(text_id)?;
        let used_lemma_index = !lemma_entries.is_empty();
        for row in lemma_entries {
            let entry = &row.entry;
            let hits = entry.hits.max(1);
            total_hits += hits;
            let rank = self
                .resolve(&entry.lemma_key)
                .or_else(|| self.resolve(&entry.surface_key));
            match rank {
                Some(rank) => {
                    *weights.entry(rank).or_default() += hits;
                    if rank > TOP_RANK {
                        outside_top_hits += hits;
                    }
                }
                None => unlisted_hits += hits,
            }
        }

        if !used_lemma_index {
            // Prefer the persisted token counts; segmenting page contents is
            // only the fallback for texts imported before that table existed
            // (Calculate backfills them via `ensure_token_counts`).
            let stored = texts.token_counts(text_id)?;
            let hit_sources: Vec<(String, i64)> = if !stored.is_empty() {
                stored.into_iter().map(|row| (row.key, row.hits)).collect()
            } else {
                let mut sources = Vec::new();
                for content in texts.page_contents(text_id)? {
                    for key in crate::text::segment_keys(&content) {
                        sources.push((key, 1));
                    }
                }
                sources
            };
            for (key, hits) in &hit_sources {
                total_hits += hits;
                match self.resolve(key) {
                    Some(rank) => {
                        *weights.entry(rank).or_default() += hits;
                        if rank > TOP_RANK {
                            outside_top_hits += hits;
                        }
                    }
                    None => unlisted_hits += hits,
                }
            }
        }

        let difficulty = TextDifficulty {
            text_id,
            p90_rank: crate::domain::weighted_percentile(&weights, 90),
            p95_rank: crate::domain::weighted_percentile(&weights, 95),
            total_hits,
            ranked_hits: total_hits - unlisted_hits,
            unlisted_hits,
            outside_top_5000_hits: outside_top_hits,
            calculated_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        };
        DifficultyRepo::new(conn).save(&difficulty)?;
        Ok(Some(difficulty))
    }
}

/// Calculates the difficulty of a single text.
pub fn calculate_text_difficulty(
    conn: &Connection,
    text_id: i64,
) -> Result<Option<TextDifficulty>> {
    DifficultyContext::load(conn)?.calculate(conn, text_id)
}

/// Calculates the difficulty of all texts with only one rank load.
pub fn calculate_all_difficulties(conn: &Connection) -> Result<usize> {
    let ids: Vec<i64> = TextRepo::new(conn)
        .list()?
        .into_iter()
        .map(|text| text.id)
        .collect();
    calculate_difficulties_for_ids(conn, &ids)
}

/// Recalculates the difficulty of the given texts with one rank load.
pub fn calculate_difficulties_for_ids(conn: &Connection, ids: &[i64]) -> Result<usize> {
    if ids.is_empty() {
        return Ok(0);
    }
    let context = DifficultyContext::load(conn)?;
    let mut calculated = 0;
    for text_id in ids {
        if context.calculate(conn, *text_id)?.is_some() {
            calculated += 1;
        }
    }
    Ok(calculated)
}

/// Recalculates missing rows after a migration or an import.
pub fn ensure_all_difficulties(conn: &Connection) -> Result<usize> {
    let texts = TextRepo::new(conn).text_count()?;
    let stored = DifficultyRepo::new(conn).count()?;
    if stored >= texts {
        return Ok(0);
    }
    calculate_all_difficulties(conn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{DifficultyLevel, ParentSource, Status};
    use crate::repo::{lemmas, TermRepo, TextRepo};
    use crate::services::{families, import_text};

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    fn seed(conn: &Connection, text: &str, rank: Option<i64>) -> i64 {
        let repo = TermRepo::new(conn);
        repo.upsert_seed(text, "", "", rank, Status::Unknown, &[])
            .unwrap();
        repo.find_by_lc(text).unwrap().unwrap().id
    }

    #[test]
    fn weighted_percentile_handles_weights_and_small_samples() {
        let mut weights = BTreeMap::new();
        weights.insert(10, 9);
        weights.insert(500, 1);
        assert_eq!(crate::domain::weighted_percentile(&weights, 90), Some(10));
        assert_eq!(crate::domain::weighted_percentile(&weights, 95), Some(500));
        assert_eq!(
            crate::domain::weighted_percentile(&BTreeMap::new(), 90),
            None
        );
    }

    #[test]
    fn surface_forms_use_their_base_rank() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let text = import_text(&mut conn, "T", "Häuser Häuser Häuser.", 150).unwrap();
        let haus = seed(&conn, "Haus", Some(10));
        let haeuser = seed(&conn, "Häuser", None);
        families::link_parent(&conn, haeuser, haus, ParentSource::Manual).unwrap();

        let difficulty = calculate_text_difficulty(&conn, text.text_id)
            .unwrap()
            .unwrap();
        assert_eq!(difficulty.total_hits, 3);
        assert_eq!(difficulty.ranked_hits, 3);
        assert_eq!(difficulty.unlisted_hits, 0);
        assert_eq!(difficulty.p90_rank, Some(10));
        assert_eq!(difficulty.level(), Some(DifficultyLevel::A1Low));
    }

    #[test]
    fn lemma_index_takes_precedence_over_surface_rank() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let text = TextRepo::new(&conn)
            .create_with_pages("T", "paste", &[("Häuser".into(), 1)])
            .unwrap();
        let haus = seed(&conn, "Haus", Some(50));
        let haeuser = seed(&conn, "Häuser", Some(9_000));
        families::link_parent(&conn, haeuser, haus, ParentSource::Manual).unwrap();
        lemmas::replace_for_text(
            &conn,
            text,
            &[crate::repo::LemmaIndexEntry {
                surface_key: "häuser".into(),
                lemma_key: "haus".into(),
                lemma_display: "Haus".into(),
                pos: Some("NOUN".into()),
                hits: 4,
            }],
        )
        .unwrap();

        let difficulty = calculate_text_difficulty(&conn, text).unwrap().unwrap();
        assert_eq!(difficulty.p90_rank, Some(50));
        assert_eq!(difficulty.p95_rank, Some(50));
        assert_eq!(difficulty.total_hits, 4);
    }

    #[test]
    fn unlisted_words_are_reported_but_not_in_the_percentile() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let text = TextRepo::new(&conn)
            .create_with_pages("T", "paste", &[("Haus fremdwort".into(), 2)])
            .unwrap();
        seed(&conn, "Haus", Some(10));

        let difficulty = calculate_text_difficulty(&conn, text).unwrap().unwrap();
        assert_eq!(difficulty.total_hits, 2);
        assert_eq!(difficulty.ranked_hits, 1);
        assert_eq!(difficulty.unlisted_hits, 1);
        assert_eq!(difficulty.p90_rank, Some(10));
        assert!((difficulty.unlisted_share() - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn empty_text_has_no_level_but_still_caches_a_row() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let text = TextRepo::new(&conn)
            .create_with_pages("Leer", "paste", &[])
            .unwrap();

        let difficulty = calculate_text_difficulty(&conn, text).unwrap().unwrap();
        assert_eq!(difficulty.total_hits, 0);
        assert_eq!(difficulty.p90_rank, None);
        assert_eq!(difficulty.level(), None);
        assert!(DifficultyRepo::new(&conn).get(text).unwrap().is_some());
    }

    #[test]
    fn all_texts_are_calculated_and_missing_rows_are_filled() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(&mut conn, "Eins", "Haus Baum.", 150).unwrap();
        import_text(&mut conn, "Zwei", "Katze Hund.", 150).unwrap();
        seed(&conn, "Haus", Some(10));
        seed(&conn, "Baum", Some(20));
        assert_eq!(calculate_all_difficulties(&conn).unwrap(), 2);
        assert_eq!(DifficultyRepo::new(&conn).count().unwrap(), 2);
        assert_eq!(ensure_all_difficulties(&conn).unwrap(), 0);

        let text = TextRepo::new(&conn).list().unwrap()[0].id;
        conn.execute("DELETE FROM text_difficulty WHERE text_id = ?1", [text])
            .unwrap();
        assert_eq!(ensure_all_difficulties(&conn).unwrap(), 2);
        assert_eq!(DifficultyRepo::new(&conn).count().unwrap(), 2);
    }

    #[test]
    fn level_boundaries_are_stable() {
        assert_eq!(DifficultyLevel::from_rank(250), DifficultyLevel::A1Low);
        assert_eq!(DifficultyLevel::from_rank(251), DifficultyLevel::A1High);
        assert_eq!(DifficultyLevel::from_rank(500), DifficultyLevel::A1High);
        assert_eq!(DifficultyLevel::from_rank(501), DifficultyLevel::A2Low);
        assert_eq!(DifficultyLevel::from_rank(1_500), DifficultyLevel::B1Low);
        assert_eq!(DifficultyLevel::from_rank(1_501), DifficultyLevel::B1High);
        assert_eq!(DifficultyLevel::from_rank(3_000), DifficultyLevel::B2Low);
        assert_eq!(DifficultyLevel::from_rank(3_001), DifficultyLevel::B2High);
        assert_eq!(DifficultyLevel::from_rank(12_001), DifficultyLevel::C2High);
    }
}
