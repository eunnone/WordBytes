//! Repository for the cached lexical difficulty.

use std::collections::HashMap;

use crate::db::Result;
use rusqlite::{params, OptionalExtension, Row};

use crate::models::DifficultyLevel;

/// One vocabulary key with its own rank and its base word's key:
/// (text_lc, frequency_rank, parent text_lc).
pub type RankEntry = (String, Option<i64>, Option<String>);

/// Raw values of a text's difficulty calculation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextDifficulty {
    pub text_id: i64,
    /// 90th percentile of the frequency ranks; `None` when no word is listed.
    pub p90_rank: Option<i64>,
    /// 95th percentile of the frequency ranks; only for tooltip/diagnostics.
    pub p95_rank: Option<i64>,
    pub total_hits: i64,
    pub ranked_hits: i64,
    pub unlisted_hits: i64,
    pub outside_top_5000_hits: i64,
    pub calculated_at: String,
}

impl TextDifficulty {
    /// Derived half CEFR level.
    pub fn level(&self) -> Option<DifficultyLevel> {
        self.p90_rank.map(DifficultyLevel::from_rank)
    }

    /// Share of words that do not appear in the ranking.
    pub fn unlisted_share(&self) -> f64 {
        share(self.unlisted_hits, self.total_hits)
    }

    /// Share of all words outside the 5,000 most common (including
    /// unlisted words).
    pub fn rare_share(&self) -> f64 {
        share(
            self.outside_top_5000_hits + self.unlisted_hits,
            self.total_hits,
        )
    }
}

fn share(part: i64, total: i64) -> f64 {
    if total <= 0 {
        0.0
    } else {
        part as f64 / total as f64
    }
}

/// Repository for `text_difficulty`.
pub struct DifficultyRepo<'a> {
    conn: &'a rusqlite::Connection,
}

impl<'a> DifficultyRepo<'a> {
    /// Binds the repository to a borrowed connection (or a transaction).
    pub fn new(conn: &'a rusqlite::Connection) -> Self {
        Self { conn }
    }
}

impl DifficultyRepo<'_> {
    /// Loads the stored values of a text.
    pub fn get(&self, text_id: i64) -> Result<Option<TextDifficulty>> {
        Ok(self
            .conn
            .query_row(
                "SELECT text_id, p90_rank, p95_rank, total_hits, ranked_hits,
                        unlisted_hits, outside_top_5000_hits, calculated_at
                   FROM text_difficulty
                  WHERE text_id = ?1",
                [text_id],
                map_difficulty,
            )
            .optional()?)
    }

    /// Loads the values of all texts as a map.
    pub fn all(&self) -> Result<HashMap<i64, TextDifficulty>> {
        let mut stmt = self.conn.prepare(
            "SELECT text_id, p90_rank, p95_rank, total_hits, ranked_hits,
                    unlisted_hits, outside_top_5000_hits, calculated_at
               FROM text_difficulty",
        )?;
        let rows = stmt.query_map([], map_difficulty)?;
        let mut difficulties = HashMap::new();
        for row in rows {
            let difficulty = row?;
            difficulties.insert(difficulty.text_id, difficulty);
        }
        Ok(difficulties)
    }

    /// Stores or replaces a text's values.
    pub fn save(&self, difficulty: &TextDifficulty) -> Result<()> {
        self.conn.execute(
            "INSERT INTO text_difficulty
                (text_id, p90_rank, p95_rank, total_hits, ranked_hits,
                 unlisted_hits, outside_top_5000_hits, calculated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(text_id) DO UPDATE SET
                p90_rank = excluded.p90_rank,
                p95_rank = excluded.p95_rank,
                total_hits = excluded.total_hits,
                ranked_hits = excluded.ranked_hits,
                unlisted_hits = excluded.unlisted_hits,
                outside_top_5000_hits = excluded.outside_top_5000_hits,
                calculated_at = excluded.calculated_at",
            params![
                difficulty.text_id,
                difficulty.p90_rank,
                difficulty.p95_rank,
                difficulty.total_hits,
                difficulty.ranked_hits,
                difficulty.unlisted_hits,
                difficulty.outside_top_5000_hits,
                difficulty.calculated_at,
            ],
        )?;
        Ok(())
    }

    /// Every vocabulary key with its own rank and its base word's key:
    /// (text_lc, frequency_rank, parent text_lc). Builds the in-memory
    /// rank map for difficulty calculation.
    pub fn rank_entries(&self) -> Result<Vec<RankEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT t.text_lc, t.frequency_rank, p.text_lc
               FROM terms t
               LEFT JOIN terms p ON p.id = t.parent_id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<i64>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Number of stored rows.
    pub fn count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM text_difficulty", [], |row| row.get(0))?)
    }
}

fn map_difficulty(row: &Row<'_>) -> rusqlite::Result<TextDifficulty> {
    Ok(TextDifficulty {
        text_id: row.get(0)?,
        p90_rank: row.get(1)?,
        p95_rank: row.get(2)?,
        total_hits: row.get(3)?,
        ranked_hits: row.get(4)?,
        unlisted_hits: row.get(5)?,
        outside_top_5000_hits: row.get(6)?,
        calculated_at: row.get(7)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    #[test]
    fn saves_and_loads_roundtrip() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        crate::repo::TextRepo::new(&conn)
            .create_with_pages("T", "paste", &[("Hallo Welt.".into(), 2)])
            .unwrap();
        let repo = DifficultyRepo::new(&conn);
        let difficulty = TextDifficulty {
            text_id: 1,
            p90_rank: Some(1_500),
            p95_rank: Some(2_000),
            total_hits: 100,
            ranked_hits: 90,
            unlisted_hits: 10,
            outside_top_5000_hits: 4,
            calculated_at: "2026-01-01T00:00:00Z".into(),
        };
        repo.save(&difficulty).unwrap();
        assert_eq!(repo.get(1).unwrap(), Some(difficulty.clone()));
        assert_eq!(repo.all().unwrap().len(), 1);
        assert_eq!(repo.count().unwrap(), 1);
        assert_eq!(difficulty.level(), Some(DifficultyLevel::B1Low));
        assert!((difficulty.unlisted_share() - 0.1).abs() < f64::EPSILON);
        assert!((difficulty.rare_share() - 0.14).abs() < f64::EPSILON);
    }
}
