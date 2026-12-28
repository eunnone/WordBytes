//! Vocabulary mutations: families, status, upsert and cleanup.

use std::collections::{HashMap, HashSet};

use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, OptionalExtension};

use crate::db::Result;
use crate::models::{Status, TermUpdate};
use crate::text::{normalize_key, normalize_text};

use super::{
    normalize_keys, normalize_pos_key, now_iso, placeholders, unique_ids, TermRepo,
    UpsertOutcome, UNTOUCHED_UNKNOWN_WHERE,
};

impl TermRepo<'_> {
    /// Returns the root of a word family: the base word, otherwise the
    /// vocabulary item itself. `None` if the vocabulary item does not exist.
    pub fn family_root(&self, term_id: i64) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT COALESCE(parent_id, id) FROM terms WHERE id = ?1",
                [term_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// All vocabulary items of a family including the base word.
    pub fn family_ids(&self, root_id: i64) -> Result<Vec<i64>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM terms WHERE id = ?1 OR parent_id = ?1 ORDER BY id")?;
        let rows = stmt.query_map([root_id], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<i64>>>()?)
    }

    /// Highest stored status of a family.
    pub fn family_max_status(&self, root_id: i64) -> Result<Option<Status>> {
        let mut stmt = self
            .conn
            .prepare("SELECT status FROM terms WHERE id = ?1 OR parent_id = ?1")?;
        let rows = stmt.query_map([root_id], |row| row.get::<_, i32>(0))?;
        let mut max: Option<Status> = None;
        for row in rows {
            let status = Status::from_i32(row?).unwrap_or(Status::Unknown);
            max = Some(match max {
                Some(current) => current.merge(status),
                None => status,
            });
        }
        Ok(max)
    }

    /// Sets a status for all members of a family.
    pub fn set_family_status(&self, root_id: i64, status: Status) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE terms SET status = ?2, updated_at = ?3
              WHERE id = ?1 OR parent_id = ?1",
            params![root_id, status.as_i32(), now_iso()],
        )?)
    }

    /// Sets a status for all members of several families in chunked statements.
    pub fn set_family_status_for_roots(&self, roots: &[i64], status: Status) -> Result<usize> {
        let roots = unique_ids(roots);
        let now = now_iso();
        let mut changed = 0usize;
        for chunk in roots.chunks(400) {
            let placeholders = placeholders(chunk.len());
            let sql = format!(
                "UPDATE terms SET status = ?1, updated_at = ?2
                  WHERE id IN ({placeholders}) OR parent_id IN ({placeholders})"
            );
            let mut values = vec![
                Value::Integer(status.as_i32() as i64),
                Value::Text(now.clone()),
            ];
            values.extend(chunk.iter().map(|id| Value::Integer(*id)));
            values.extend(chunk.iter().map(|id| Value::Integer(*id)));
            changed += self.conn.execute(&sql, params_from_iter(values.iter()))?;
        }
        Ok(changed)
    }

    /// Updates only members of one family whose status differs from `status`.
    pub fn sync_family_status(&self, root_id: i64, status: Status) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE terms SET status = ?2, updated_at = ?3
              WHERE (id = ?1 OR parent_id = ?1) AND status <> ?2",
            params![root_id, status.as_i32(), now_iso()],
        )?)
    }

    /// Maps existing term IDs to their family root (`COALESCE(parent_id, id)`).
    pub fn family_roots_for_ids(&self, ids: &[i64]) -> Result<HashMap<i64, i64>> {
        let ids = unique_ids(ids);
        let mut roots = HashMap::new();
        for chunk in ids.chunks(500) {
            let sql = format!(
                "SELECT id, COALESCE(parent_id, id) FROM terms WHERE id IN ({})",
                placeholders(chunk.len())
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter().copied()), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })?;
            for row in rows {
                let (id, root) = row?;
                roots.insert(id, root);
            }
        }
        Ok(roots)
    }

    /// Highest stored status per family root for several roots at once.
    pub fn family_max_statuses(&self, roots: &[i64]) -> Result<HashMap<i64, Status>> {
        let roots = unique_ids(roots);
        let mut statuses: HashMap<i64, Status> = HashMap::new();
        for chunk in roots.chunks(500) {
            let sql = format!(
                "SELECT COALESCE(parent_id, id) AS root, status FROM terms
                  WHERE COALESCE(parent_id, id) IN ({})",
                placeholders(chunk.len())
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter().copied()), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i32>(1)?))
            })?;
            for row in rows {
                let (root, value) = row?;
                let status = Status::from_i32(value).unwrap_or(Status::Unknown);
                statuses
                    .entry(root)
                    .and_modify(|current| *current = current.merge(status))
                    .or_insert(status);
            }
        }
        Ok(statuses)
    }

    /// Links a vocabulary item to a base word.
    pub fn set_parent(
        &self,
        term_id: i64,
        parent_id: i64,
        source: crate::models::ParentSource,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE terms
                SET parent_id = ?2, parent_source = ?3, frequency_rank = NULL, updated_at = ?4
              WHERE id = ?1",
            params![term_id, parent_id, source.as_str(), now_iso()],
        )?;
        Ok(())
    }

    /// Removes the base-word link.
    pub fn clear_parent(&self, term_id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE terms
                SET parent_id = NULL, parent_source = NULL, updated_at = ?2
              WHERE id = ?1",
            params![term_id, now_iso()],
        )?;
        Ok(())
    }

    /// Number of forms under a vocabulary item.
    pub fn child_count(&self, term_id: i64) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM terms WHERE parent_id = ?1",
            [term_id],
            |row| row.get(0),
        )?)
    }

    /// Creates or updates a vocabulary item with seed data, ignoring the
    /// part of speech. Existing keys resolve to their default sense; new
    /// rows start with unknown POS (`""`).
    ///
    /// On update, the status and existing non-empty
    /// fields are preserved; the display text is always taken over.
    pub fn upsert_seed(
        &self,
        text: &str,
        meaning: &str,
        sentence: &str,
        rank: Option<i64>,
        status: Status,
        attrs: &[(String, String)],
    ) -> Result<UpsertOutcome> {
        self.upsert_seed_pos(text, "", meaning, sentence, rank, status, attrs)
    }

    /// Creates or updates a vocabulary item for an explicit part of speech.
    ///
    /// `pos` is normalized to its storage key; an empty value means
    /// unknown. With an explicit POS the identity is `(text_lc, pos)`:
    /// Essen/NOUN and essen/VERB coexist as separate rows. A row with
    /// unknown POS for the same key is adopted when no exact row exists, so
    /// auto-created words gain their POS instead of duplicating. With an
    /// empty POS the default sense of the key is updated (or a new
    /// unknown-POS row created).
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_seed_pos(
        &self,
        text: &str,
        pos: &str,
        meaning: &str,
        sentence: &str,
        rank: Option<i64>,
        status: Status,
        attrs: &[(String, String)],
    ) -> Result<UpsertOutcome> {
        Ok(self
            .upsert_seed_pos_with_id(text, pos, meaning, sentence, rank, status, attrs)?
            .1)
    }

    /// Like [`upsert_seed_pos`], but also returns the row ID so callers that
    /// already know the target row (for example CSV import) can update it
    /// without another lookup.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_seed_pos_with_id(
        &self,
        text: &str,
        pos: &str,
        meaning: &str,
        sentence: &str,
        rank: Option<i64>,
        status: Status,
        attrs: &[(String, String)],
    ) -> Result<(i64, UpsertOutcome)> {
        let display = normalize_text(text);
        let key = normalize_key(text);
        let pos = normalize_pos_key(pos);
        let now = now_iso();

        let existing: Option<(i64, Option<i64>)> = if pos.is_empty() {
            self.find_by_lc(&key)?
                .map(|term| (term.id, term.parent_id))
        } else {
            match self.find_by_lc_pos(&key, &pos)? {
                Some(term) => Some((term.id, term.parent_id)),
                None => self
                    .find_by_lc_pos(&key, "")?
                    .map(|term| (term.id, term.parent_id)),
            }
        };

        let (id, outcome) = match existing {
            Some((id, parent_id)) => {
                let mut stmt = self.conn.prepare_cached(
                    "UPDATE terms
                        SET text = ?2,
                            pos = CASE WHEN ?8 <> '' THEN ?8 ELSE pos END,
                            meaning = CASE WHEN ?3 <> '' THEN ?3 ELSE meaning END,
                            example_sentence = CASE WHEN ?4 <> '' THEN ?4 ELSE example_sentence END,
                            frequency_rank = CASE WHEN ?7 IS NOT NULL THEN NULL
                                                  ELSE COALESCE(?5, frequency_rank) END,
                            updated_at = ?6
                      WHERE id = ?1",
                )?;
                stmt.execute(params![
                    id, &display, meaning, sentence, rank, &now, parent_id, &pos
                ])?;
                (id, UpsertOutcome::Updated)
            }
            None => {
                let mut stmt = self.conn.prepare_cached(
                    "INSERT INTO terms
                        (text, text_lc, pos, meaning, example_sentence, frequency_rank, status, created_at, updated_at)
                     VALUES (?1, ?2, ?8, ?3, ?4, ?5, ?6, ?7, ?7)",
                )?;
                stmt.execute(params![
                    &display,
                    &key,
                    meaning,
                    sentence,
                    rank,
                    status.as_i32(),
                    &now,
                    &pos
                ])?;
                (self.conn.last_insert_rowid(), UpsertOutcome::Inserted)
            }
        };

        if !attrs.is_empty() {
            let mut stmt = self.conn.prepare_cached(
                "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, ?2, ?3)
                 ON CONFLICT(term_id, key) DO UPDATE SET value = excluded.value",
            )?;
            for (attribute_key, value) in attrs {
                stmt.execute(params![id, attribute_key, value])?;
            }
        }

        Ok((id, outcome))
    }

    /// Inserts missing words with the given status and returns the number
    /// of newly created rows. Existing rows remain unchanged.
    /// Duplicate keys are merged beforehand.
    pub fn ensure_terms_with_status(
        &self,
        entries: &[(String, String)],
        status: Status,
    ) -> Result<usize> {
        let mut seen = HashSet::new();
        let mut inserted = 0usize;
        let now = now_iso();
        for (display, key) in entries {
            let key = normalize_key(key);
            if key.is_empty() || !seen.insert(key.clone()) {
                continue;
            }
            self.conn.execute(
                "INSERT INTO terms
                    (text, text_lc, pos, meaning, example_sentence, frequency_rank, status, created_at, updated_at)
                 SELECT ?1, ?2, '', '', '', NULL, ?3, ?4, ?4
                  WHERE NOT EXISTS (SELECT 1 FROM terms WHERE text_lc = ?2)",
                params![display, key, status.as_i32(), &now],
            )?;
            inserted += self.conn.changes() as usize;
        }
        Ok(inserted)
    }

    /// Overwrites the editable fields of a vocabulary item. Forms
    /// (items with a base word) never carry their own frequency rank:
    /// any submitted rank is discarded and the stored one cleared.
    pub fn update(&self, id: i64, u: &TermUpdate) -> Result<()> {
        self.conn.execute(
            "UPDATE terms
                SET meaning = ?2,
                    example_sentence = ?3,
                    frequency_rank = CASE WHEN parent_id IS NULL THEN ?4 ELSE NULL END,
                    status = ?5,
                    updated_at = ?6
              WHERE id = ?1",
            params![
                id,
                &u.meaning,
                &u.example_sentence,
                u.frequency_rank,
                u.status.as_i32(),
                now_iso()
            ],
        )?;
        Ok(())
    }

    /// Renames a vocabulary item: updates its display text and normalized key.
    pub fn set_text(&self, id: i64, text: &str) -> Result<()> {
        let display = normalize_text(text);
        let key = normalize_key(text);
        self.conn.execute(
            "UPDATE terms SET text = ?2, text_lc = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, &display, &key, now_iso()],
        )?;
        Ok(())
    }

    /// Changes the part of speech of one vocabulary row. Returns an error
    /// if another row already has the same word and POS.
    pub fn set_pos(&self, id: i64, pos: &str) -> Result<()> {
        let pos = normalize_pos_key(pos);
        self.conn.execute(
            "UPDATE terms SET pos = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, pos, now_iso()],
        )?;
        Ok(())
    }

    /// Stores the family's single meaning and example sentence on its base
    /// word (the root) and clears any form-level copies, so base and forms
    /// always share the same text.
    pub fn set_family_texts(
        &self,
        root_id: i64,
        meaning: &str,
        example_sentence: &str,
    ) -> Result<()> {
        let now = now_iso();
        self.conn.execute(
            "UPDATE terms SET meaning = ?2, example_sentence = ?3, updated_at = ?4 WHERE id = ?1",
            params![root_id, meaning, example_sentence, now],
        )?;
        self.conn.execute(
            "UPDATE terms SET meaning = '', example_sentence = '', updated_at = ?2 WHERE parent_id = ?1",
            params![root_id, now],
        )?;
        Ok(())
    }

    /// Sets the status of several vocabulary items. Large ID lists are
    /// updated in chunks; the changed rows are summed.
    pub fn set_status(&self, ids: &[i64], status: Status) -> Result<usize> {
        let ids = unique_ids(ids);
        let now = now_iso();
        let mut changed = 0usize;
        for chunk in ids.chunks(500) {
            let sql = format!(
                "UPDATE terms SET status = ?, updated_at = ? WHERE id IN ({})",
                placeholders(chunk.len())
            );
            let mut values = vec![
                Value::Integer(status.as_i32() as i64),
                Value::Text(now.clone()),
            ];
            values.extend(chunk.iter().map(|id| Value::Integer(*id)));
            changed += self.conn.execute(&sql, params_from_iter(values.iter()))?;
        }
        Ok(changed)
    }

    /// Marks unknown vocabulary items with the given keys as known.
    pub fn set_unknowns_known(&self, keys: &[String]) -> Result<usize> {
        let keys = normalize_keys(keys);
        if keys.is_empty() {
            return Ok(0);
        }
        let sql = format!(
            "UPDATE terms SET status = ?, updated_at = ? WHERE status = ? AND text_lc IN ({})",
            placeholders(keys.len())
        );
        let mut values = vec![
            Value::Integer(Status::Known.as_i32() as i64),
            Value::Text(now_iso()),
            Value::Integer(Status::Unknown.as_i32() as i64),
        ];
        values.extend(keys.iter().map(|key| Value::Text(key.clone())));
        let changed = self.conn.execute(&sql, params_from_iter(values.iter()))?;
        Ok(changed)
    }

    /// Counts unknown vocabulary items without meaning, example, rank or
    /// extra fields ? i.e. words that have never been worked on. The count is
    /// cached in `vocabulary_stats` and recomputed lazily after any write.
    pub fn count_untouched_unknowns(&self) -> Result<i64> {
        let (dirty, cached): (i64, i64) = self.conn.query_row(
            "SELECT dirty, untouched_unknowns FROM vocabulary_stats WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        if dirty == 0 {
            return Ok(cached);
        }
        let sql = "SELECT COUNT(*) FROM terms
              WHERE status = ?1
                AND meaning = ''
                AND example_sentence = ''
                AND frequency_rank IS NULL
                AND id NOT IN (SELECT term_id FROM term_attributes)
                AND id NOT IN (SELECT parent_id FROM terms WHERE parent_id IS NOT NULL)";
        let count: i64 = self
            .conn
            .query_row(sql, [Status::Unknown.as_i32()], |row| row.get(0))?;
        self.conn.execute(
            "UPDATE vocabulary_stats SET untouched_unknowns = ?1, dirty = 0 WHERE id = 1",
            [count],
        )?;
        Ok(count)
    }

    /// Deletes a single vocabulary entry. Forms of a deleted base word
    /// become base words themselves (ON DELETE SET NULL); the frequency
    /// ranks of all other entries are left untouched (never shifted).
    pub fn delete(&self, id: i64) -> Result<bool> {
        let deleted = self.conn.execute("DELETE FROM terms WHERE id = ?1", [id])?;
        Ok(deleted > 0)
    }

    /// Deletes unknown vocabulary items without meaning, example, rank or
    /// extra fields and returns the number of removed rows.
    pub fn delete_untouched_unknowns(&self) -> Result<usize> {
        let sql = format!("DELETE FROM terms WHERE {UNTOUCHED_UNKNOWN_WHERE}");
        Ok(self.conn.execute(&sql, [Status::Unknown.as_i32()])?)
    }

    /// Family roots (base-word IDs) that currently have more than one member.
    pub fn multi_member_family_roots(&self) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT COALESCE(parent_id, id) AS root
               FROM terms
              GROUP BY root
             HAVING COUNT(*) > 1",
        )?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Number of vocabulary items linked to a base word.
    pub fn count_linked(&self) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM terms WHERE parent_id IS NOT NULL",
            [],
            |row| row.get(0),
        )?)
    }
}

/// Applies POS updates (term_id, new POS key) in a single transaction and
/// returns the number of changed rows.
pub fn apply_position_updates(
    conn: &mut rusqlite::Connection,
    updates: &[(i64, Option<String>)],
) -> Result<usize> {
    let tx = conn.transaction()?;
    let mut changed = 0usize;
    {
        let mut stmt = tx.prepare("UPDATE terms SET pos = ?1 WHERE id = ?2")?;
        for (id, value) in updates {
            changed += stmt.execute(params![value, id])?;
        }
    }
    tx.commit()?;
    Ok(changed)
}
