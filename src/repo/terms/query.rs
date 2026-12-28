//! Vocabulary list queries: filtering, sorting and counting.

use rusqlite::params_from_iter;
use rusqlite::types::Value;

use crate::db::Result;
use crate::repo::escape_like;
use crate::models::{Pos, Status, Term, TermKind, TermQuery, TermSort};
use crate::text::normalize_key;

use super::{map_term, TermRepo, TERM_COLUMNS};

impl TermRepo<'_> {
    /// Returns a filtered, sorted and paginated vocabulary list.
    pub fn list(&self, q: &TermQuery) -> Result<Vec<Term>> {
        let (filter, mut values) = filter_clause(q);
        let per_page = q.per_page.max(1);
        let offset = q.page.max(1).saturating_sub(1) * per_page;
        values.push(Value::Integer(per_page));
        values.push(Value::Integer(offset));

        let sql = format!(
            "SELECT {TERM_COLUMNS} FROM terms{filter}{} LIMIT ? OFFSET ?",
            order_clause(q.sort, q.descending)
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(values.iter()), map_term)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Returns all vocabulary items matching the filter, without pagination.
    /// Needed for the complete CSV export.
    pub fn list_all(&self, q: &TermQuery) -> Result<Vec<Term>> {
        let (filter, values) = filter_clause(q);
        let sql = format!(
            "SELECT {TERM_COLUMNS} FROM terms{filter}{}",
            order_clause(q.sort, q.descending)
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(values.iter()), map_term)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Returns the IDs of all vocabulary items matching the filter. Unlike
    /// [`TermRepo::list`], it is not paginated; this is needed for "all
    /// filtered" bulk changes.
    pub fn list_ids(&self, q: &TermQuery) -> Result<Vec<i64>> {
        let (filter, values) = filter_clause(q);
        let sql = format!(
            "SELECT id FROM terms{filter}{}",
            order_clause(q.sort, q.descending)
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(values.iter()), |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Counts the vocabulary items matching the query's filter.
    pub fn count(&self, q: &TermQuery) -> Result<i64> {
        let (filter, values) = filter_clause(q);
        let sql = format!("SELECT COUNT(*) FROM terms{filter}");
        let count = self
            .conn
            .query_row(&sql, params_from_iter(values.iter()), |row| row.get(0))?;
        Ok(count)
    }

    /// Counts known base words (one per family, ignoring linked forms).
    /// Used as the basis for the violet next-words reader band.
    pub fn count_known_base_words(&self) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM terms WHERE parent_id IS NULL AND status = ?1",
            [Status::Known.as_i32()],
            |row| row.get(0),
        )?)
    }
}

/// Wraps a search term in an FTS5 phrase so punctuation and operators are
/// treated literally. The term is normalized like `text_lc`; the trigram
/// tokenizer folds case while matching substrings.
fn normalized_fts_phrase(search: &str) -> String {
    let normalized = normalize_key(search);
    format!("\"{}\"", normalized.replace('"', "\"\""))
}

/// Builds the WHERE clause together with the values for `list` and `count`.
fn filter_clause(q: &TermQuery) -> (String, Vec<Value>) {
    let mut clauses = Vec::new();
    let mut values = Vec::new();

    if let Some(search) = q.search.as_deref() {
        let search = search.trim();
        if !search.is_empty() {
            if search.chars().count() >= 3 {
                // FTS5 trigram supports substring matching for terms of
                // three or more characters and stays index-backed at scale.
                clauses.push("id IN (SELECT rowid FROM terms_fts WHERE terms_fts MATCH ?)");
                let phrase = normalized_fts_phrase(search);
                values.push(Value::Text(phrase));
            } else {
                clauses.push(
                    "(text_lc LIKE '%' || ? || '%' ESCAPE '\\' \
                  OR meaning LIKE '%' || ? || '%' ESCAPE '\\' \
                  OR example_sentence LIKE '%' || ? || '%' ESCAPE '\\')",
                );
                // `text_lc` is NFC + Unicode-lowercased; LIKE only folds
                // ASCII. That is why the search term is normalized for this column.
                values.push(Value::Text(escape_like(&normalize_key(search))));
                let raw = Value::Text(escape_like(search));
                values.push(raw.clone());
                values.push(raw);
            }
        }
    }

    if let Some(status) = q.status {
        clauses.push("status = ?");
        values.push(Value::Integer(status.as_i32() as i64));
    }

    if let Some(pos) = q.pos {
        if pos == Pos::Noun {
            // Proper nouns count as nouns for this filter.
            clauses.push("(pos IN ('noun', 'proper_noun'))");
        } else {
            clauses.push("pos = ?");
            values.push(Value::Text(pos.key().to_string()));
        }
    }

    match q.kind {
        TermKind::All => {}
        TermKind::Base => clauses.push("parent_id IS NULL"),
        TermKind::Form => clauses.push("parent_id IS NOT NULL"),
    }

    if let Some(base) = q
        .base
        .as_deref()
        .map(str::trim)
        .filter(|base| !base.is_empty())
    {
        clauses.push(
            "parent_id = (SELECT id FROM terms WHERE text_lc = ? \
             ORDER BY (COALESCE(pos, '') = '') ASC, id ASC LIMIT 1)",
        );
        values.push(Value::Text(normalize_key(base)));
    }

    let filter = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };
    (filter, values)
}

/// Returns the ORDER BY clause for a sort order. Vocabulary items without
/// a frequency rank come last in the frequency sort.
fn order_clause(sort: TermSort, descending: bool) -> String {
    let dir = if descending { "DESC" } else { "ASC" };
    match sort {
    // Forms inherit their base word's rank (their own is always NULL),
    // so sort by the inherited rank where there is a base word. Rankless
    // rows always come last, whichever direction was chosen.
    TermSort::Frequency => format!(" ORDER BY COALESCE(terms.frequency_rank, (SELECT p.frequency_rank FROM terms p WHERE p.id = terms.parent_id)) IS NULL, COALESCE(terms.frequency_rank, (SELECT p.frequency_rank FROM terms p WHERE p.id = terms.parent_id)) {dir}, text_lc ASC"),
    TermSort::Alphabetical => format!(" ORDER BY text_lc {dir}"),
    TermSort::RecentlyUpdated => " ORDER BY updated_at DESC, id DESC".to_string(),
    TermSort::Status => format!(" ORDER BY status {dir}, text_lc ASC"),
    TermSort::PartOfSpeech => format!(" ORDER BY (pos IS NULL OR pos = '') ASC, pos {dir}, text_lc ASC"),
    // Meanings follow the same inheritance as the displayed text:
    // a form without its own meaning sorts by its base word's.
    TermSort::Meaning => format!(" ORDER BY COALESCE((SELECT NULLIF(p.meaning, '') FROM terms p WHERE p.id = terms.parent_id), NULLIF(terms.meaning, '')) IS NULL, COALESCE((SELECT NULLIF(p.meaning, '') FROM terms p WHERE p.id = terms.parent_id), NULLIF(terms.meaning, '')) {dir}, text_lc ASC"),
}
}


