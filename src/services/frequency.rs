//! Ranked vocabulary list for the Vocabulary Frequency page.
//!
//! Reads the first 10,000 ranked base words from `terms` in a single indexed
//! query. Ranks with missing entries are skipped naturally, so the highest
//! rank may be slightly above 10,000.

use anyhow::Result;
use rusqlite::Connection;

use crate::models::Status;

/// Number of ranked words displayed on the Frequency page.
pub const FREQUENCY_WORD_LIMIT: usize = 10_000;

/// Words per visual group (headers appear before each 500-word block).
pub const FREQUENCY_GROUP_SIZE: usize = 500;

/// One ranked word from the vocabulary table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrequencyWord {
    pub id: i64,
    pub text: String,
    pub key: String,
    pub rank: i64,
    pub status: Status,
    pub meaning: String,
}

/// Number of visual blocks in the ranked frequency grid.
pub const FREQUENCY_BLOCK_COUNT: usize =
    FREQUENCY_WORD_LIMIT.div_ceil(FREQUENCY_GROUP_SIZE);

/// A range on the Frequency page to mark Unknown base words as Known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkKnownScope {
    /// Base words whose frequency rank is at most this value.
    Cutoff(i64),
    /// One 500-word visual block (0-based, in frequency-rank order).
    Block { block_index: usize },
}

/// Exact number of Unknown base words (and their linked forms) that a mark
/// action would update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkKnownPreview {
    pub base_words: usize,
    pub linked_forms: usize,
}

/// Result of marking a frequency range as Known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkKnownResult {
    pub base_words: usize,
    pub linked_forms: usize,
    /// Base-word keys whose status changed, for updating the grid client-side.
    pub keys: Vec<String>,
}

/// Loaded ranked words plus status counts for the filter buttons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrequencyList {
    pub words: Vec<FrequencyWord>,
    pub unknown: usize,
    pub learning: usize,
    pub known: usize,
    pub ignored: usize,
}

/// Loads the first `limit` ranked base words ordered by frequency rank.
pub fn frequency_words(conn: &Connection, limit: usize) -> Result<FrequencyList> {
    let mut stmt = conn.prepare(
        "SELECT id, text, text_lc, frequency_rank, status, meaning
           FROM terms INDEXED BY idx_terms_frequency
          WHERE frequency_rank IS NOT NULL
            AND parent_id IS NULL
          ORDER BY frequency_rank ASC, id ASC
          LIMIT ?1",
    )?;
    let rows = stmt.query_map([limit as i64], |row| {
        let status_value: i32 = row.get(4)?;
        let status = Status::from_i32(status_value).unwrap_or(Status::Unknown);
        Ok(FrequencyWord {
            id: row.get(0)?,
            text: row.get(1)?,
            key: row.get(2)?,
            rank: row.get(3)?,
            status,
            meaning: row.get::<_, String>(5)?.trim().to_string(),
        })
    })?;
    let mut words = Vec::with_capacity(limit.min(1024));
    let mut unknown = 0usize;
    let mut learning = 0usize;
    let mut known = 0usize;
    let mut ignored = 0usize;
    for row in rows {
        let word = row?;
        match word.status {
            Status::Unknown => unknown += 1,
            Status::Learning => learning += 1,
            Status::Known => known += 1,
            Status::Ignored => ignored += 1,
        }
        words.push(word);
    }
    Ok(FrequencyList {
        words,
        unknown,
        learning,
        known,
        ignored,
    })
}

/// SQL CTE selecting eligible Unknown families for a scope. A family is
/// eligible only when the base row and every linked form are Unknown, so
/// Learning / Known / Ignored rows are never overwritten and families stay
/// in sync.
fn eligible_cte(scope: MarkKnownScope) -> String {
    let roots = match scope {
        MarkKnownScope::Cutoff(cutoff) => {
            let cutoff = cutoff.max(1);
            format!(
                "SELECT t.id
                   FROM terms AS t INDEXED BY idx_terms_frequency
                  WHERE t.frequency_rank IS NOT NULL
                    AND t.parent_id IS NULL
                    AND t.frequency_rank <= {cutoff}"
            )
        }
        MarkKnownScope::Block { block_index } => {
            let offset = block_index.saturating_mul(FREQUENCY_GROUP_SIZE) as i64;
            let limit = FREQUENCY_GROUP_SIZE as i64;
            format!(
                "SELECT t.id
                   FROM terms AS t INDEXED BY idx_terms_frequency
                  WHERE t.frequency_rank IS NOT NULL
                    AND t.parent_id IS NULL
                  ORDER BY t.frequency_rank ASC, t.id ASC
                  LIMIT {limit} OFFSET {offset}"
            )
        }
    };
    format!(
        "WITH roots AS ({roots}),
         eligible AS (
             SELECT t.id
               FROM roots AS r
               JOIN terms AS t ON t.id = r.id
              WHERE t.status = {unknown}
                AND NOT EXISTS (
                    SELECT 1
                      FROM terms AS c
                     WHERE c.parent_id = t.id
                       AND c.status <> {unknown}
                )
         )",
        unknown = Status::Unknown.as_i32()
    )
}

/// Counts the eligible Unknown base words and linked forms for a scope
/// without changing anything.
pub fn preview_mark_known(
    conn: &Connection,
    scope: MarkKnownScope,
) -> Result<MarkKnownPreview> {
    let sql = format!(
        "{} SELECT
             (SELECT COUNT(*) FROM eligible),
             (SELECT COUNT(*) FROM terms WHERE parent_id IN (SELECT id FROM eligible))",
        eligible_cte(scope)
    );
    let (base_words, linked_forms): (i64, i64) = conn.query_row(&sql, [], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?;
    Ok(MarkKnownPreview {
        base_words: base_words.max(0) as usize,
        linked_forms: linked_forms.max(0) as usize,
    })
}

/// Marks every eligible Unknown family in a scope as Known in one
/// transaction. Only rows whose current status is Unknown are updated.
pub fn mark_known(conn: &mut Connection, scope: MarkKnownScope) -> Result<MarkKnownResult> {
    let tx = conn.transaction()?;
    let cte = eligible_cte(scope);
    let select_sql = format!(
        "{cte} SELECT t.text_lc
              FROM eligible AS e
              JOIN terms AS t ON t.id = e.id
             ORDER BY t.frequency_rank ASC, t.id ASC"
    );
    let keys: Vec<String> = {
        let mut stmt = tx.prepare(&select_sql)?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        rows.collect::<rusqlite::Result<Vec<String>>>()?
    };
    if keys.is_empty() {
        tx.commit()?;
        return Ok(MarkKnownResult {
            base_words: 0,
            linked_forms: 0,
            keys,
        });
    }

    // Collect the base and linked-form keys before the update makes the
    // eligible CTE empty, so affected books can be marked dirty afterwards.
    let mut changed_keys = keys.clone();
    {
        let sql = format!(
            "{cte} SELECT t.text_lc
                  FROM terms AS t
                 WHERE t.parent_id IN (SELECT id FROM eligible)"
        );
        let mut stmt = tx.prepare(&sql)?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        for row in rows {
            changed_keys.push(row?);
        }
    }

    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let update_sql = format!(
        "{cte} UPDATE terms
            SET status = {known}, updated_at = ?1
          WHERE status = {unknown}
            AND (
                id IN (SELECT id FROM eligible)
                OR parent_id IN (SELECT id FROM eligible)
            )",
        known = Status::Known.as_i32(),
        unknown = Status::Unknown.as_i32()
    );
    let changed = tx.execute(&update_sql, [&now])?;
    crate::services::library_stats::mark_texts_for_keys(&tx, &changed_keys, true, false)?;
    tx.commit()?;
    let base_words = keys.len();
    Ok(MarkKnownResult {
        base_words,
        linked_forms: changed.saturating_sub(base_words),
        keys,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::TermRepo;
    use crate::services::import_text;

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    #[test]
    fn returns_ranked_terms_in_order_and_skips_missing_ranks() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "house", "", Some(3), Status::Known, &[])
            .unwrap();
        repo.upsert_seed("Baum", "tree", "", Some(1), Status::Unknown, &[])
            .unwrap();
        repo.upsert_seed("Katze", "cat", "", Some(7), Status::Learning, &[])
            .unwrap();
        repo.upsert_seed("Unranked", "", "", None, Status::Unknown, &[])
            .unwrap();
        let list = frequency_words(&conn, FREQUENCY_WORD_LIMIT).unwrap();
        assert_eq!(list.words.len(), 3);
        assert_eq!(list.words[0].text, "Baum");
        assert_eq!(list.words[0].rank, 1);
        assert_eq!(list.words[1].rank, 3);
        assert_eq!(list.words[2].rank, 7);
        assert_eq!(list.unknown, 1);
        assert_eq!(list.learning, 1);
        assert_eq!(list.known, 1);
        assert_eq!(list.ignored, 0);
    }

    #[test]
    fn takes_first_limit_words_even_if_rank_exceeds_limit() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(&mut conn, "Buch", "Haus Baum Katze", 150).unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "", "", Some(1), Status::Known, &[])
            .unwrap();
        repo.upsert_seed("Baum", "", "", Some(2), Status::Unknown, &[])
            .unwrap();
        repo.upsert_seed("Katze", "", "", Some(20), Status::Unknown, &[])
            .unwrap();
        let list = frequency_words(&conn, 3).unwrap();
        assert_eq!(list.words.len(), 3);
        assert_eq!(list.words.last().unwrap().rank, 20);
    }

    #[test]
    fn preview_and_mark_keep_non_unknown_and_sync_families() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "house", "", Some(1), Status::Unknown, &[])
            .unwrap();
        repo.upsert_seed("Häuser", "", "", None, Status::Unknown, &[])
            .unwrap();
        let haus_id = repo.find_by_lc("haus").unwrap().unwrap().id;
        let haeuser_id = repo.find_by_lc("häuser").unwrap().unwrap().id;
        crate::services::families::link_parent(
            &conn,
            haeuser_id,
            haus_id,
            crate::models::ParentSource::Manual,
        )
        .unwrap();
        repo.upsert_seed("Baum", "", "", Some(2), Status::Learning, &[])
            .unwrap();
        repo.upsert_seed("Katze", "", "", Some(3), Status::Unknown, &[])
            .unwrap();
        repo.upsert_seed("Katzen", "", "", None, Status::Unknown, &[])
            .unwrap();
        // Stale family with a Known form while the base is still Unknown:
        // the family must be skipped, never overwritten.
        let repo = TermRepo::new(&conn);
        let katze_id = repo.find_by_lc("katze").unwrap().unwrap().id;
        let katzen_id = repo.find_by_lc("katzen").unwrap().unwrap().id;
        conn.execute(
            "UPDATE terms SET parent_id = ?1 WHERE id = ?2",
            rusqlite::params![katze_id, katzen_id],
        )
        .unwrap();
        conn.execute(
            "UPDATE terms SET status = ?1 WHERE id = ?2",
            rusqlite::params![Status::Known.as_i32(), katzen_id],
        )
        .unwrap();
        repo.upsert_seed("Mond", "", "", Some(4), Status::Ignored, &[])
            .unwrap();
        repo.upsert_seed("Hund", "dog", "", Some(5), Status::Unknown, &[])
            .unwrap();

        let scope = MarkKnownScope::Cutoff(10);
        let preview = preview_mark_known(&conn, scope).unwrap();
        assert_eq!(preview, MarkKnownPreview { base_words: 2, linked_forms: 1 });

        let result = mark_known(&mut conn, scope).unwrap();
        assert_eq!(result.base_words, 2);
        assert_eq!(result.linked_forms, 1);
        assert_eq!(result.keys, vec!["haus".to_string(), "hund".to_string()]);

        let repo = TermRepo::new(&conn);
        assert_eq!(repo.find_by_lc("haus").unwrap().unwrap().status, Status::Known);
        assert_eq!(repo.find_by_lc("häuser").unwrap().unwrap().status, Status::Known);
        assert_eq!(repo.find_by_lc("hund").unwrap().unwrap().status, Status::Known);
        assert_eq!(repo.find_by_lc("baum").unwrap().unwrap().status, Status::Learning);
        assert_eq!(repo.find_by_lc("mond").unwrap().unwrap().status, Status::Ignored);
        // Katze's Unknown base was not promoted because its family has a Known form.
        assert_eq!(repo.find_by_lc("katze").unwrap().unwrap().status, Status::Unknown);
        assert_eq!(repo.find_by_lc("katzen").unwrap().unwrap().status, Status::Known);

        assert_eq!(
            preview_mark_known(&conn, scope).unwrap(),
            MarkKnownPreview { base_words: 0, linked_forms: 0 }
        );
    }

    #[test]
    fn block_scope_covers_exactly_500_words_in_rank_order() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        {
            let repo = TermRepo::new(&conn);
            for rank in 1..=501 {
                repo.upsert_seed(
                    &format!("Wort{rank}"),
                    "",
                    "",
                    Some(rank),
                    Status::Unknown,
                    &[],
                )
                .unwrap();
            }
        }
        assert_eq!(
            preview_mark_known(&conn, MarkKnownScope::Block { block_index: 0 }).unwrap(),
            MarkKnownPreview { base_words: 500, linked_forms: 0 }
        );
        assert_eq!(
            preview_mark_known(&conn, MarkKnownScope::Block { block_index: 1 }).unwrap(),
            MarkKnownPreview { base_words: 1, linked_forms: 0 }
        );
        let result = mark_known(&mut conn, MarkKnownScope::Block { block_index: 0 }).unwrap();
        assert_eq!(result.base_words, 500);
        let known: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM terms WHERE status = ?1",
                [Status::Known.as_i32()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(known, 500);
        let last_unknown: i64 = conn
            .query_row(
                "SELECT status FROM terms WHERE text_lc = 'wort501'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(last_unknown, Status::Unknown.as_i32() as i64);
    }
}
