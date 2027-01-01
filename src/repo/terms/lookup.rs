//! Vocabulary lookups, phrase matching and attribute queries.

use std::collections::{HashMap, HashSet};

use rusqlite::{params, params_from_iter, OptionalExtension};

use crate::db::Result;
use crate::models::{CompoundPart, MatchedTerm, Pos, Status, Term};
use crate::text::normalize_key;

use super::{
    map_term, normalize_keys, normalize_pos_key, placeholders, unique_ids, TermRepo, TERM_COLUMNS,
};

/// Minimal term projection including the parent link:
/// `(id, normalized key, stored POS, parent_id)`.
pub type TermRefWithParent = (i64, String, Option<String>, Option<i64>);

const SUGGEST_FOLD_EXPR: &str = "replace(replace(replace(replace(replace(replace(replace(lower(text_lc), 'ä', 'a'), 'ö', 'o'), 'ü', 'u'), 'ß', 'ss'), 'ae', 'a'), 'oe', 'o'), 'ue', 'u')";

/// Folds a typed prefix the same way as the SQL expression index so users can
/// type plain letters (`uber`, `hauser`, `strasse`) for umlauts and ß.
fn fold_suggest_key(input: &str) -> String {
    normalize_key(input)
        .replace('ä', "a")
        .replace('ö', "o")
        .replace('ü', "u")
        .replace('ß', "ss")
        .replace("ae", "a")
        .replace("oe", "o")
        .replace("ue", "u")
}

impl TermRepo<'_> {
    /// Finds the default vocabulary item for a normalized key.
    ///
    /// A surface can have several senses with different parts of speech
    /// (Essen/NOUN, essen/VERB). Callers that have no POS information get a
    /// deterministic pick: a sense with a known POS first, then the lowest
    /// id. Use [`TermRepo::find_by_lc_pos`] or [`TermRepo::find_all_by_lc`]
    /// when the sense matters.
    pub fn find_by_lc(&self, key: &str) -> Result<Option<Term>> {
        let key = normalize_key(key);
        let sql = format!(
            "SELECT {TERM_COLUMNS} FROM terms
              WHERE text_lc = ?1
              ORDER BY (COALESCE(pos, '') = '') ASC, id ASC
              LIMIT 1"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let term = stmt.query_row([key], map_term).optional()?;
        Ok(term)
    }

    /// Finds the exact sense for a normalized key and POS key. An empty
    /// `pos` matches only rows with unknown POS.
    pub fn find_by_lc_pos(&self, key: &str, pos: &str) -> Result<Option<Term>> {
        let key = normalize_key(key);
        let pos = normalize_pos_key(pos);
        let sql = format!(
            "SELECT {TERM_COLUMNS} FROM terms
              WHERE text_lc = ?1 AND COALESCE(pos, '') = ?2
              LIMIT 1"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let term = stmt.query_row([key, pos], map_term).optional()?;
        Ok(term)
    }

    /// Finds the sense for a key and POS, falling back to the unknown-POS
    /// row and finally to the default lookup for the key.
    pub fn find_by_lc_pos_or_default(&self, key: &str, pos: &str) -> Result<Option<Term>> {
        if let Some(term) = self.find_by_lc_pos(key, pos)? {
            return Ok(Some(term));
        }
        let key = normalize_key(key);
        if let Some(term) =
            self.find_by_lc_pos(&key, "")?
        {
            return Ok(Some(term));
        }
        self.find_by_lc(&key)
    }

    /// Finds a base word (no parent) whose stored POS is strictly compatible
    /// with the lemma-index POS tag. Both sides must have a known POS.
    pub fn find_base_compatible(
        &self,
        key: &str,
        lemma_pos: Option<&str>,
    ) -> Result<Option<Term>> {
        let Some(lemma_pos) = lemma_pos.map(str::trim).filter(|value| !value.is_empty()) else {
            return Ok(None);
        };
        let terms = self.find_all_by_lc(key)?;
        Ok(terms.into_iter().find(|term| {
            term.parent_id.is_none()
                && crate::text::pos_matches_strict(term.pos.as_deref(), Some(lemma_pos))
        }))
    }

    /// Finds an existing base for an automatic link. A known base POS must be
    /// strictly compatible with the lemma tag; a known incompatible base is
    /// never returned. An unknown-POS base is accepted as a fallback so the
    /// caller can constrain it to the candidate's POS before linking.
    pub fn find_base_for_auto(
        &self,
        key: &str,
        lemma_pos: Option<&str>,
    ) -> Result<Option<Term>> {
        let lemma_pos = lemma_pos.map(str::trim).filter(|value| !value.is_empty());
        let terms = self.find_all_by_lc(key)?;
        let bases: Vec<Term> = terms
            .into_iter()
            .filter(|term| term.parent_id.is_none())
            .collect();
        if let Some(lemma_pos) = lemma_pos {
            if let Some(exact) = bases.iter().find(|term| {
                term.pos
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty())
                    && crate::text::pos_matches_strict(term.pos.as_deref(), Some(lemma_pos))
            }) {
                return Ok(Some(exact.clone()));
            }
        }
        Ok(bases.into_iter().find(|term| {
            term.pos
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
        }))
    }

    /// All senses of a normalized key, known POS first, then by id.
    pub fn find_all_by_lc(&self, key: &str) -> Result<Vec<Term>> {
        let key = normalize_key(key);
        let sql = format!(
            "SELECT {TERM_COLUMNS} FROM terms
              WHERE text_lc = ?1
              ORDER BY (COALESCE(pos, '') = '') ASC, id ASC"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map([key], map_term)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Loads several vocabulary items by their IDs. Large ID lists are
    /// queried in chunks so as not to exceed SQLite's parameter limit.
    pub fn find_by_ids(&self, ids: &[i64]) -> Result<Vec<Term>> {
        let ids = unique_ids(ids);
        let mut terms = Vec::new();
        for chunk in ids.chunks(500) {
            let sql = format!(
                "SELECT {TERM_COLUMNS} FROM terms WHERE id IN ({}) ORDER BY id",
                placeholders(chunk.len())
            );
            let mut stmt = self.conn.prepare_cached(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter().copied()), map_term)?;
            for row in rows {
                terms.push(row?);
            }
        }
        terms.sort_by_key(|term| term.id);
        Ok(terms)
    }

    /// Loads several vocabulary items via their normalized keys.
    pub fn find_by_lcs(&self, keys: &[String]) -> Result<Vec<Term>> {
        let keys = normalize_keys(keys);
        let mut terms = Vec::new();
        for chunk in keys.chunks(500) {
            let sql = format!(
                "SELECT {TERM_COLUMNS} FROM terms WHERE text_lc IN ({}) ORDER BY text_lc, id",
                placeholders(chunk.len())
            );
            let mut stmt = self.conn.prepare_cached(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter()), map_term)?;
            for row in rows {
                terms.push(row?);
            }
        }
        Ok(terms)
    }

    /// Finds base words whose folded normalized key starts with `prefix`,
    /// most useful first. Folding makes typing umlauts optional (`uber` and
    /// `ueber` match `über`, `hauser` matches `Häuser`, `strasse` matches
    /// `Straße`). Uses the `idx_terms_base_suggest_fold` expression index,
    /// excludes forms, and returns at most `limit` distinct keys.
    pub fn suggest_base_words(&self, prefix: &str, limit: usize) -> Result<Vec<Term>> {
        let folded = fold_suggest_key(prefix);
        if folded.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let upper = prefix_upper_bound(&folded)
            .unwrap_or_else(|| format!("{folded}\u{10ffff}"));
        let fetch_limit = (limit as i64).saturating_mul(4).clamp(1, 40);
        let sql = format!(
            "SELECT {TERM_COLUMNS} FROM terms INDEXED BY idx_terms_base_suggest_fold
              WHERE parent_id IS NULL
                AND {SUGGEST_FOLD_EXPR} >= ?1 AND {SUGGEST_FOLD_EXPR} < ?2
              ORDER BY ({SUGGEST_FOLD_EXPR} = ?1) DESC,
                       (frequency_rank IS NULL) ASC,
                       frequency_rank ASC,
                       length(text_lc) ASC,
                       text_lc ASC,
                       id ASC
              LIMIT ?3"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(params![folded, upper, fetch_limit], map_term)?;
        let mut seen = HashSet::new();
        let mut results = Vec::new();
        for term in rows {
            let term = term?;
            if seen.insert(term.text_lc.clone()) {
                results.push(term);
                if results.len() == limit {
                    break;
                }
            }
        }
        Ok(results)
    }

    /// Loads all multiword vocabulary entries (normalized keys containing a
    /// space), longest first. The reader matches these against consecutive
    /// word segments; the cap is defensive — phrases are a small minority.
    pub fn find_phrases(&self) -> Result<Vec<Term>> {
        let sql = format!(
            "SELECT {TERM_COLUMNS} FROM terms WHERE instr(text_lc, ' ') > 0 ORDER BY LENGTH(text_lc) DESC LIMIT 1000"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map([], map_term)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Loads compound parts with their inherited parent meaning and rank.
    ///
    /// The caller only passes keys that can actually occur in the word, so
    /// this stays a handful of indexed lookups even with large vocabulary.
    pub fn compound_parts(&self, keys: &[String]) -> Result<Vec<CompoundPart>> {
        let keys = normalize_keys(keys);
        let mut parts = Vec::new();
        for chunk in keys.chunks(500) {
            let sql = format!(
                "SELECT t.text_lc, t.text,
                        COALESCE(NULLIF(b.meaning, ''), NULLIF(t.meaning, ''), '') AS meaning,
                        t.status,
                        COALESCE(t.frequency_rank, b.frequency_rank) AS frequency_rank,
                        COALESCE(NULLIF(ga.value, ''), gb.value) AS gender,
                        COALESCE(NULLIF(t.pos, ''), NULLIF(b.pos, ''), NULLIF(pa.value, '')) AS pos
                   FROM terms t
                   LEFT JOIN terms b ON b.id = t.parent_id
                   LEFT JOIN term_attributes ga ON ga.term_id = t.id AND ga.key = 'gender'
                   LEFT JOIN term_attributes gb ON gb.term_id = b.id AND gb.key = 'gender'
                   LEFT JOIN term_attributes pa ON pa.term_id = t.id AND pa.key = 'pos'
                  WHERE t.text_lc IN ({})",
                placeholders(chunk.len())
            );
            let mut stmt = self.conn.prepare_cached(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter()), |row| {
                let status = Status::from_i32(row.get(3)?).unwrap_or(Status::Unknown);
                Ok(CompoundPart {
                    key: row.get(0)?,
                    text: row.get(1)?,
                    meaning: row.get(2)?,
                    status,
                    frequency_rank: row.get(4)?,
                    gender: row.get(5)?,
                    pos: row.get(6)?,
                })
            })?;
            for row in rows {
                parts.push(row?);
            }
        }
        Ok(parts)
    }

    /// Loads several vocabulary entries with their inherited parent data.
    pub fn find_matches(&self, keys: &[String]) -> Result<Vec<MatchedTerm>> {
        let keys = normalize_keys(keys);
        let mut matches = Vec::new();
        for chunk in keys.chunks(500) {
            let sql = format!(
                "SELECT t.id, t.text_lc, t.text,
                        COALESCE(NULLIF(b.meaning, ''), NULLIF(t.meaning, ''), '') AS meaning,
                        t.status,
                        COALESCE(t.frequency_rank, b.frequency_rank) AS frequency_rank,
                        COALESCE(NULLIF(t.pos, ''), NULLIF(b.pos, ''), NULLIF(pa.value, '')) AS pos
                   FROM terms t
                   LEFT JOIN terms b ON b.id = t.parent_id
                   LEFT JOIN term_attributes pa ON pa.term_id = t.id AND pa.key = 'pos'
                  WHERE t.text_lc IN ({})",
                placeholders(chunk.len())
            );
            let mut stmt = self.conn.prepare_cached(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter()), |row| {
                let status = Status::from_i32(row.get(4)?).unwrap_or(Status::Unknown);
                let raw_pos: Option<String> = row.get(6)?;
                let pos = raw_pos
                    .as_deref()
                    .and_then(|value| Pos::from_key(value).or_else(|| Pos::from_attribute(value)));
                Ok(MatchedTerm {
                    id: row.get(0)?,
                    key: row.get(1)?,
                    text: row.get(2)?,
                    meaning: row.get(3)?,
                    status,
                    frequency_rank: row.get(5)?,
                    pos,
                })
            })?;
            for row in rows {
                matches.push(row?);
            }
        }
        Ok(matches)
    }

    /// Number of forms for several base words.
    pub fn form_counts(&self, ids: &[i64]) -> Result<HashMap<i64, i64>> {
        let ids = unique_ids(ids);
        let mut counts = HashMap::new();
        for chunk in ids.chunks(500) {
            let sql = format!(
                "SELECT parent_id, COUNT(*) FROM terms
                  WHERE parent_id IN ({})
                  GROUP BY parent_id",
                placeholders(chunk.len())
            );
            let mut stmt = self.conn.prepare_cached(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter().copied()), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })?;
            for row in rows {
                let (parent_id, count) = row?;
                counts.insert(parent_id, count);
            }
        }
        Ok(counts)
    }

    /// Returns all extra attributes of a vocabulary item, sorted by key.
    pub fn attributes(&self, id: i64) -> Result<Vec<(String, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT key, value FROM term_attributes WHERE term_id = ?1 ORDER BY key")?;
        let rows = stmt.query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Returns the attributes of many vocabulary items in one go. Large ID lists
    /// are queried in chunks; vocabulary items without attributes are missing from the map.
    pub fn attributes_for_ids(&self, ids: &[i64]) -> Result<HashMap<i64, Vec<(String, String)>>> {
        let ids = unique_ids(ids);
        let mut attributes: HashMap<i64, Vec<(String, String)>> = HashMap::new();
        for chunk in ids.chunks(500) {
            let sql = format!(
                "SELECT term_id, key, value FROM term_attributes
                  WHERE term_id IN ({})
                  ORDER BY term_id, key",
                placeholders(chunk.len())
            );
            let mut stmt = self.conn.prepare_cached(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter().copied()), |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?;
            for row in rows {
                let (term_id, key, value) = row?;
                attributes.entry(term_id).or_default().push((key, value));
            }
        }
        Ok(attributes)
    }

    pub fn attribute_value(&self, term_id: i64, attribute_key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM term_attributes WHERE term_id = ?1 AND key = ?2",
                params![term_id, attribute_key],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// All (term_id, value) rows of one attribute key, e.g. the pos attribute.
    pub fn attribute_rows(&self, attribute_key: &str) -> Result<Vec<(i64, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT term_id, value FROM term_attributes WHERE key = ?1")?;
        let rows = stmt.query_map([attribute_key], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Minimal projection including the parent link, used to validate family
    /// POS consistency before writing a synced POS.
    pub fn all_term_refs_with_parent(&self) -> Result<Vec<TermRefWithParent>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, text_lc, NULLIF(pos, ''), parent_id FROM terms ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<i64>>(3)?,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Minimal projection of every vocabulary item: (id, normalized key, stored POS key).
    pub fn all_term_refs(&self) -> Result<Vec<(i64, String, Option<String>)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, text_lc, NULLIF(pos, '') FROM terms")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Loads all base vocabulary items (rows without a parent).
    pub fn all_base_terms(&self) -> Result<Vec<Term>> {
        let sql = format!("SELECT {TERM_COLUMNS} FROM terms WHERE parent_id IS NULL");
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map([], map_term)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Maps (normalized form key, POS key) to the parent base ID, so the
    /// same surface form can be linked once as a noun and once as a verb.
    pub fn form_parent_ids_by_pos(&self) -> Result<HashMap<(String, String), i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT text_lc, COALESCE(pos, ''), parent_id
               FROM terms WHERE parent_id IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(((row.get(0)?, row.get(1)?), row.get(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<HashMap<_, _>>>()?)
    }

    /// Returns all occurring attribute keys, sorted alphabetically.
    pub fn attribute_keys(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT key FROM term_attributes ORDER BY key")?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

/// Smallest string greater than every string starting with `prefix`.
fn prefix_upper_bound(prefix: &str) -> Option<String> {
    let mut chars: Vec<char> = prefix.chars().collect();
    while let Some(last) = chars.pop() {
        if let Some(next) = char::from_u32(last as u32 + 1) {
            chars.push(next);
            return Some(chars.into_iter().collect());
        }
    }
    None
}
