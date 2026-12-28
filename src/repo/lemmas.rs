//! Access to the lemma index.

use std::collections::{HashMap, HashSet};

use crate::db::Result;
use crate::text::StableHasher;
use rusqlite::{params, params_from_iter, OptionalExtension};

/// A row of the lemma index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LemmaIndexEntry {
    pub surface_key: String,
    pub lemma_key: String,
    pub lemma_display: String,
    pub pos: Option<String>,
    pub hits: i64,
}

/// An index entry together with the text it comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextLemmaEntry {
    pub text_id: i64,
    pub entry: LemmaIndexEntry,
}

/// One lemma-index row reduced to what POS resolution needs:
/// (surface_key, lemma_key, spaCy POS tag, hits).
pub type PosRow = (String, String, Option<String>, i64);

/// A named-entity label stored for one surface form in one text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEntityEntry {
    pub text_id: i64,
    pub surface_key: String,
    pub ent_type: String,
    pub hits: i64,
}

/// Replaces the entire index. The caller controls the transaction.
/// Repository for the lemma index tables. The free functions below hold
/// the queries; this struct is the uniform entry point used by services
/// and handlers, matching the other repositories.
pub struct LemmaRepo<'a> {
    conn: &'a rusqlite::Connection,
}

impl<'a> LemmaRepo<'a> {
    /// Binds the repository to a borrowed connection (or a transaction).
    pub fn new(conn: &'a rusqlite::Connection) -> Self {
        Self { conn }
    }

    pub fn replace_all(&self, entries: &[LemmaIndexEntry]) -> Result<usize> {
        replace_all(self.conn, entries)
    }
    pub fn count(&self) -> Result<i64> {
        count(self.conn)
    }
    pub fn delete_orphans(&self) -> Result<()> {
        delete_orphans(self.conn)
    }
    pub fn replace_for_text(&self, text_id: i64, entries: &[LemmaIndexEntry]) -> Result<usize> {
        replace_for_text(self.conn, text_id, entries)
    }
    pub fn all_text_entries(&self) -> Result<Vec<TextLemmaEntry>> {
        all_text_entries(self.conn)
    }
    pub fn surfaces_for_text(&self, text_id: i64) -> Result<Vec<String>> {
        surfaces_for_text(self.conn, text_id)
    }
    pub fn text_entries_for_surfaces(&self, surfaces: &[String]) -> Result<Vec<TextLemmaEntry>> {
        text_entries_for_surfaces(self.conn, surfaces)
    }
    pub fn delete_index_surfaces(&self, surfaces: &[String]) -> Result<()> {
        delete_index_surfaces(self.conn, surfaces)
    }
    pub fn insert_entries(&self, entries: &[LemmaIndexEntry]) -> Result<usize> {
        insert_entries(self.conn, entries)
    }
    pub fn replace_entities_for_text(
        &self,
        text_id: i64,
        entries: &[TextEntityEntry],
    ) -> Result<usize> {
        replace_entities_for_text(self.conn, text_id, entries)
    }
    pub fn likely_name_surfaces(&self, text_id: i64) -> Result<HashSet<String>> {
        likely_name_surfaces(self.conn, text_id)
    }
    pub fn all_likely_name_surfaces(&self) -> Result<HashSet<String>> {
        all_likely_name_surfaces(self.conn)
    }
    pub fn is_likely_name(&self, text_id: i64, surface_key: &str) -> Result<bool> {
        is_likely_name(self.conn, text_id, surface_key)
    }
    pub fn verb_lemmas_for(&self, keys: &[String]) -> Result<HashMap<String, String>> {
        verb_lemmas_for(self.conn, keys)
    }
    pub fn text_fingerprints(&self) -> Result<HashMap<i64, String>> {
        text_fingerprints(self.conn)
    }
    pub fn record_text_scan(&self, text_id: i64, fingerprint: &str, model: &str) -> Result<()> {
        record_text_scan(self.conn, text_id, fingerprint, model)
    }
    pub fn last_built(&self) -> Result<Option<String>> {
        last_built(self.conn)
    }
    pub fn all_for_surface(&self, surface_key: &str) -> Result<Vec<LemmaIndexEntry>> {
        all_for_surface(self.conn, surface_key)
    }
    pub fn sample(&self, limit: i64) -> Result<Vec<LemmaIndexEntry>> {
        sample(self.conn, limit)
    }
    pub fn has_text_scan(&self, text_id: i64) -> Result<bool> {
        has_text_scan(self.conn, text_id)
    }
    pub fn entries_for_text(&self, text_id: i64) -> Result<Vec<TextLemmaEntry>> {
        entries_for_text(self.conn, text_id)
    }
    pub fn entries_for_text_surface(
        &self,
        text_id: i64,
        surface_key: &str,
    ) -> Result<Vec<LemmaIndexEntry>> {
        entries_for_text_surface(self.conn, text_id, surface_key)
    }
    pub fn pos_rows(&self) -> Result<Vec<PosRow>> {
        pos_rows(self.conn)
    }
    pub fn all_entries(&self) -> Result<Vec<LemmaIndexEntry>> {
        all_entries(self.conn)
    }
    pub fn index_stamp(&self) -> Result<String> {
        index_stamp(self.conn)
    }
    pub fn apply_candidates(&self) -> Result<Vec<IndexCandidateRow>> {
        apply_candidates(self.conn)
    }
    /// Dominant vocabulary POS key per surface form in one scanned text,
    /// derived from the per-text lemma index (e.g. `essen` -> `noun`).
    pub fn dominant_pos_by_surface(&self, text_id: i64) -> Result<HashMap<String, String>> {
        dominant_pos_by_surface(self.conn, text_id)
    }

    /// Like [`LemmaRepo::dominant_pos_by_surface`] but only for the given
    /// surfaces. The reader passes just its homograph keys, so the query
    /// touches a handful of index entries instead of the whole book.
    pub fn dominant_pos_for_surfaces(
        &self,
        text_id: i64,
        surfaces: &[String],
    ) -> Result<HashMap<String, String>> {
        dominant_pos_for_surfaces(self.conn, text_id, surfaces)
    }
}

/// For each surface form in one text, sums the lemma-index hits per
/// normalized part of speech and returns the strongest one. Surfaces with
/// no usable POS tag are absent. Used to pick the right sense of a
/// homograph when rendering that text.
pub fn dominant_pos_by_surface(
    conn: &rusqlite::Connection,
    text_id: i64,
) -> Result<HashMap<String, String>> {
    let mut stmt = conn.prepare(
        "SELECT surface_key, pos, SUM(hits)
           FROM lemma_text_index
          WHERE text_id = ?1 AND pos <> ''
          GROUP BY surface_key, pos",
    )?;
    let rows = stmt.query_map([text_id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
        ))
    })?;
    let mut totals: HashMap<String, HashMap<String, i64>> = HashMap::new();
    for row in rows {
        let (surface, tag, hits) = row?;
        let Some(pos) = crate::models::Pos::from_tag(&tag) else {
            continue;
        };
        *totals
            .entry(surface)
            .or_default()
            .entry(pos.key().to_string())
            .or_default() += hits;
    }
    Ok(totals
        .into_iter()
        .map(|(surface, counts)| {
            let (pos, _) = counts
                .into_iter()
                .max_by(|left, right| left.1.cmp(&right.1).then_with(|| right.0.cmp(&left.0)))
                .expect("non-empty group");
            (surface, pos)
        })
        .collect())
}

/// Dominant POS per surface, restricted to `surfaces`. See
/// [`dominant_pos_by_surface`].
pub fn dominant_pos_for_surfaces(
    conn: &rusqlite::Connection,
    text_id: i64,
    surfaces: &[String],
) -> Result<HashMap<String, String>> {
    if surfaces.is_empty() {
        return Ok(HashMap::new());
    }
    let placeholders = crate::repo::terms::placeholders(surfaces.len());
    let sql = format!(
        "SELECT surface_key, pos, SUM(hits)
           FROM lemma_text_index
          WHERE text_id = ? AND pos <> '' AND surface_key IN ({placeholders})
          GROUP BY surface_key, pos"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut values: Vec<rusqlite::types::Value> =
        Vec::with_capacity(surfaces.len().saturating_add(1));
    values.push(text_id.into());
    values.extend(surfaces.iter().cloned().map(Into::into));
    let rows = stmt.query_map(
        params_from_iter(values),
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        },
    )?;
    let mut totals: HashMap<String, HashMap<String, i64>> = HashMap::new();
    for row in rows {
        let (surface, tag, hits) = row?;
        let Some(pos) = crate::models::Pos::from_tag(&tag) else {
            continue;
        };
        *totals
            .entry(surface)
            .or_default()
            .entry(pos.key().to_string())
            .or_default() += hits;
    }
    Ok(totals
        .into_iter()
        .map(|(surface, counts)| {
            let (pos, _) = counts
                .into_iter()
                .max_by(|left, right| left.1.cmp(&right.1).then_with(|| right.0.cmp(&left.0)))
                .expect("non-empty group");
            (surface, pos)
        })
        .collect())
}

pub fn replace_all(conn: &rusqlite::Connection, entries: &[LemmaIndexEntry]) -> Result<usize> {
    conn.execute("DELETE FROM lemma_index", [])?;
    insert_entries(conn, entries)
}

/// Inserts aggregated rows into the overall lemma index without clearing it.
pub fn insert_entries(conn: &rusqlite::Connection, entries: &[LemmaIndexEntry]) -> Result<usize> {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let mut stmt = conn.prepare_cached(
        "INSERT INTO lemma_index
            (surface_key, lemma_key, lemma_display, pos, hits, built_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for entry in entries {
        stmt.execute(params![
            entry.surface_key,
            entry.lemma_key,
            entry.lemma_display,
            entry.pos.as_deref().unwrap_or(""),
            entry.hits,
            now,
        ])?;
    }
    Ok(entries.len())
}

/// Surface keys stored for one text before its index rows are replaced.
pub fn surfaces_for_text(conn: &rusqlite::Connection, text_id: i64) -> Result<Vec<String>> {
    let mut stmt = conn.prepare_cached(
        "SELECT DISTINCT surface_key FROM lemma_text_index
          WHERE text_id = ?1 ORDER BY surface_key",
    )?;
    let rows = stmt.query_map([text_id], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Per-text rows for a set of surface keys, in the same deterministic order
/// as [`all_text_entries`] so display-form tie breaking stays identical.
pub fn text_entries_for_surfaces(
    conn: &rusqlite::Connection,
    surfaces: &[String],
) -> Result<Vec<TextLemmaEntry>> {
    if surfaces.is_empty() {
        return Ok(Vec::new());
    }
    let mut entries = Vec::new();
    for chunk in surfaces.chunks(500) {
        let placeholders = crate::repo::terms::placeholders(chunk.len());
        let sql = format!(
            "SELECT text_id, surface_key, lemma_key, lemma_display, NULLIF(pos, ''), hits
               FROM lemma_text_index
              WHERE surface_key IN ({placeholders})
              ORDER BY text_id, surface_key, lemma_key, pos"
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(params_from_iter(chunk.iter()), |row| {
            Ok(TextLemmaEntry {
                text_id: row.get(0)?,
                entry: LemmaIndexEntry {
                    surface_key: row.get(1)?,
                    lemma_key: row.get(2)?,
                    lemma_display: row.get(3)?,
                    pos: row.get(4)?,
                    hits: row.get(5)?,
                },
            })
        })?;
        for row in rows {
            entries.push(row?);
        }
    }
    entries.sort_by(|left, right| {
        left.text_id
            .cmp(&right.text_id)
            .then_with(|| left.entry.surface_key.cmp(&right.entry.surface_key))
            .then_with(|| left.entry.lemma_key.cmp(&right.entry.lemma_key))
            .then_with(|| left.entry.pos.cmp(&right.entry.pos))
    });
    Ok(entries)
}

/// Removes overall-index rows for the given surface keys.
pub fn delete_index_surfaces(conn: &rusqlite::Connection, surfaces: &[String]) -> Result<()> {
    for chunk in surfaces.chunks(500) {
        let placeholders = crate::repo::terms::placeholders(chunk.len());
        let sql = format!("DELETE FROM lemma_index WHERE surface_key IN ({placeholders})");
        conn.execute(&sql, params_from_iter(chunk.iter()))?;
    }
    Ok(())
}

/// Number of entries in the index.
pub fn count(conn: &rusqlite::Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM lemma_index", [], |row| row.get(0))?)
}

/// Removes index rows and scan markers for texts that no longer exist.
/// Normally the foreign-key cascade handles this; this is an
/// extra safeguard for databases edited without `PRAGMA foreign_keys`.
pub fn delete_orphans(conn: &rusqlite::Connection) -> Result<()> {
    conn.execute(
        "DELETE FROM lemma_text_index WHERE text_id NOT IN (SELECT id FROM texts)",
        [],
    )?;
    conn.execute(
        "DELETE FROM lemma_text_entities WHERE text_id NOT IN (SELECT id FROM texts)",
        [],
    )?;
    conn.execute(
        "DELETE FROM lemma_text_scans WHERE text_id NOT IN (SELECT id FROM texts)",
        [],
    )?;
    Ok(())
}

/// Replaces the index rows of a single text. The caller controls
/// the transaction.
pub fn replace_for_text(
    conn: &rusqlite::Connection,
    text_id: i64,
    entries: &[LemmaIndexEntry],
) -> Result<usize> {
    conn.execute("DELETE FROM lemma_text_index WHERE text_id = ?1", [text_id])?;
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    {
        let mut stmt = conn.prepare(
            "INSERT INTO lemma_text_index
                (text_id, surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(text_id, surface_key, lemma_key, pos) DO UPDATE SET
                 hits = hits + excluded.hits",
        )?;
        for entry in entries {
            stmt.execute(params![
                text_id,
                entry.surface_key,
                entry.lemma_key,
                entry.lemma_display,
                entry.pos.as_deref().unwrap_or(""),
                entry.hits,
                now,
            ])?;
        }
    }
    Ok(entries.len())
}

/// Returns the lemma-index rows of one surface in one text, most frequent first.
pub fn entries_for_text_surface(
    conn: &rusqlite::Connection,
    text_id: i64,
    surface_key: &str,
) -> Result<Vec<LemmaIndexEntry>> {
    let mut stmt = conn.prepare(
        "SELECT surface_key, lemma_key, lemma_display, NULLIF(pos, ''), hits
           FROM lemma_text_index
          WHERE text_id = ?1 AND surface_key = ?2
          ORDER BY hits DESC, lemma_key",
    )?;
    let rows = stmt.query_map(params![text_id, surface_key], |row| {
        Ok(LemmaIndexEntry {
            surface_key: row.get(0)?,
            lemma_key: row.get(1)?,
            lemma_display: row.get(2)?,
            pos: row.get(3)?,
            hits: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Returns all per-text stored index rows.
pub fn all_text_entries(conn: &rusqlite::Connection) -> Result<Vec<TextLemmaEntry>> {
    let mut stmt = conn.prepare(
        "SELECT text_id, surface_key, lemma_key, lemma_display, NULLIF(pos, ''), hits
           FROM lemma_text_index
          ORDER BY text_id, surface_key, lemma_key, pos",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(TextLemmaEntry {
            text_id: row.get(0)?,
            entry: LemmaIndexEntry {
                surface_key: row.get(1)?,
                lemma_key: row.get(2)?,
                lemma_display: row.get(3)?,
                pos: row.get(4)?,
                hits: row.get(5)?,
            },
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Replaces the named-entity rows of a single text.
pub fn replace_entities_for_text(
    conn: &rusqlite::Connection,
    text_id: i64,
    entries: &[TextEntityEntry],
) -> Result<usize> {
    conn.execute(
        "DELETE FROM lemma_text_entities WHERE text_id = ?1",
        [text_id],
    )?;
    {
        let mut stmt = conn.prepare(
            "INSERT INTO lemma_text_entities (text_id, surface_key, ent_type, hits)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(text_id, surface_key, ent_type) DO UPDATE SET
                 hits = hits + excluded.hits",
        )?;
        for entry in entries {
            stmt.execute(params![
                text_id,
                entry.surface_key,
                entry.ent_type,
                entry.hits,
            ])?;
        }
    }
    Ok(entries.len())
}

/// Closed-class POS tags that are never treated as names on entity evidence
/// alone, even when the tagger emits a noisy MISC/PER span.
const CLOSED_CLASS_POS_SQL: &str =
    "('DET', 'PRON', 'ADP', 'CCONJ', 'SCONJ', 'PART', 'AUX', 'ADV', 'VERB')";

/// The shared likely-name condition for a per-text index row `i` (text_id,
/// surface_key correlated with `i`).
fn likely_name_condition() -> String {
    format!(
        "(i.pos = 'PROPN'
          OR EXISTS (
              SELECT 1
                FROM lemma_text_entities e
               WHERE e.text_id = i.text_id
                 AND e.surface_key = i.surface_key
                 -- MISC is too noisy to mark a word as a name on its own;
                 -- require a real named-entity class with repeated, dominant
                 -- entity evidence and at least one content-word POS reading.
                 AND e.ent_type IN ('PER', 'LOC', 'ORG')
                 AND e.hits >= 2
                 AND e.hits * 2 >= (
                     SELECT COALESCE(SUM(total.hits), 0)
                       FROM lemma_text_index total
                      WHERE total.text_id = e.text_id
                        AND total.surface_key = e.surface_key
                 )
                 AND EXISTS (
                     SELECT 1
                       FROM lemma_text_index content
                      WHERE content.text_id = e.text_id
                        AND content.surface_key = e.surface_key
                        AND content.pos NOT IN {CLOSED_CLASS_POS_SQL}
                 )
          ))"
    )
}

fn not_ranked_condition() -> &'static str {
    "NOT EXISTS (
         SELECT 1 FROM terms t
          WHERE t.text_lc = i.surface_key
            AND t.frequency_rank IS NOT NULL
     )
     AND NOT EXISTS (
         SELECT 1 FROM lemma_text_index i2
           JOIN terms t2 ON t2.text_lc = i2.lemma_key
          WHERE i2.text_id = i.text_id
            AND i2.surface_key = i.surface_key
            AND t2.frequency_rank IS NOT NULL
     )"
}

/// Surface forms in one text that look like names: spaCy's dominant POS is
/// PROPN, or a surface has strong PER/LOC/ORG entity evidence on a content
/// word, and neither the surface nor its lemma has a frequency rank. The
/// lemma check keeps inflected common nouns from being mistaken for names.
pub fn likely_name_surfaces(conn: &rusqlite::Connection, text_id: i64) -> Result<HashSet<String>> {
    let sql = format!(
        "SELECT DISTINCT i.surface_key
           FROM lemma_text_index i
          WHERE i.text_id = ?1
            AND {}
            AND {}",
        likely_name_condition(),
        not_ranked_condition()
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([text_id], |row| row.get::<_, String>(0))?;
    Ok(rows.collect::<rusqlite::Result<HashSet<_>>>()?)
}

/// Likely-name surfaces across every scanned text, using the same rules as
/// [`likely_name_surfaces`]. One query for the whole library avoids repeating
/// the name scan per book on aggregate pages like the Lab Study List.
pub fn all_likely_name_surfaces(conn: &rusqlite::Connection) -> Result<HashSet<String>> {
    let sql = format!(
        "SELECT DISTINCT i.surface_key
           FROM lemma_text_index i
          WHERE {}
            AND {}",
        likely_name_condition(),
        not_ranked_condition()
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    Ok(rows.collect::<rusqlite::Result<HashSet<_>>>()?)
}

/// Returns true when this surface in this text is a likely name under the same
/// rules as [`likely_name_surfaces`].
pub fn is_likely_name(
    conn: &rusqlite::Connection,
    text_id: i64,
    surface_key: &str,
) -> Result<bool> {
    let sql = format!(
        "SELECT EXISTS (
            SELECT 1
              FROM lemma_text_index i
             WHERE i.text_id = ?1
               AND i.surface_key = ?2
               AND {}
               AND {}
        )",
        likely_name_condition(),
        not_ranked_condition()
    );
    Ok(conn.query_row(&sql, params![text_id, surface_key], |row| row.get(0))?)
}

/// Resolves lemma keys for the given surface keys, preferring verb/aux lemmas.
pub fn verb_lemmas_for(
    conn: &rusqlite::Connection,
    keys: &[String],
) -> Result<HashMap<String, String>> {
    if keys.is_empty() {
        return Ok(HashMap::new());
    }
    let placeholders = crate::repo::terms::placeholders(keys.len());
    let sql = format!(
        "SELECT surface_key, lemma_key
           FROM lemma_index
          WHERE surface_key IN ({placeholders})
            AND (pos IN ('VERB', 'AUX') OR pos IS NULL OR pos = '')
          ORDER BY surface_key,
                   CASE
                       WHEN pos IN ('VERB', 'AUX') THEN 0
                       ELSE 1
                   END,
                   hits DESC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(keys.iter()), |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut lemmas = HashMap::new();
    for row in rows {
        let (surface, lemma) = row?;
        lemmas.entry(surface).or_insert(lemma);
    }

    let sql = format!(
        "SELECT t.text_lc, p.text_lc
           FROM terms t
           JOIN terms p ON p.id = t.parent_id
          WHERE t.text_lc IN ({placeholders})
            AND p.parent_id IS NULL
            AND LOWER(COALESCE(p.pos, '')) IN ('', 'verb')"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(keys.iter()), |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (surface, lemma) = row?;
        lemmas.entry(surface).or_insert(lemma);
    }
    Ok(lemmas)
}

/// Returns the fingerprint most recently stored for each text.
pub fn text_fingerprints(conn: &rusqlite::Connection) -> Result<HashMap<i64, String>> {
    let mut stmt = conn.prepare("SELECT text_id, fingerprint FROM lemma_text_scans")?;
    let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<HashMap<_, _>>>()?)
}

/// Records that a text was scanned with this fingerprint and model.
pub fn record_text_scan(
    conn: &rusqlite::Connection,
    text_id: i64,
    fingerprint: &str,
    model: &str,
) -> Result<()> {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    conn.execute(
        "INSERT INTO lemma_text_scans (text_id, fingerprint, model, scanned_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(text_id) DO UPDATE SET
             fingerprint = excluded.fingerprint,
             model = excluded.model,
             scanned_at = excluded.scanned_at",
        params![text_id, fingerprint, model, now],
    )?;
    Ok(())
}

/// Timestamp of the last build.
pub fn last_built(conn: &rusqlite::Connection) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT MAX(built_at) FROM lemma_index", [], |row| {
            row.get(0)
        })
        .optional()?
        .flatten())
}

/// Finds all candidates for a surface form.
pub fn all_for_surface(
    conn: &rusqlite::Connection,
    surface_key: &str,
) -> Result<Vec<LemmaIndexEntry>> {
    let mut stmt = conn.prepare(
        "SELECT surface_key, lemma_key, lemma_display, NULLIF(pos, ''), hits
           FROM lemma_index WHERE surface_key = ?1 ORDER BY hits DESC, lemma_key ASC, pos ASC",
    )?;
    let rows = stmt.query_map([surface_key], map_entry)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// A few examples for the lemmatize page. Only rows where the form differs
/// from its base word are sampled: identity mappings (stopwords such as
/// `und -> und`) show nothing about the lemmatizer's work.
pub fn sample(conn: &rusqlite::Connection, limit: i64) -> Result<Vec<LemmaIndexEntry>> {
    let mut stmt = conn.prepare(
        "SELECT surface_key, lemma_key, lemma_display, NULLIF(pos, ''), hits
           FROM lemma_index
          WHERE surface_key <> lemma_key
          ORDER BY hits DESC, surface_key ASC LIMIT ?1",
    )?;
    let rows = stmt.query_map([limit], map_entry)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Whether a text has already been scanned by the lemmatizer.
pub fn has_text_scan(conn: &rusqlite::Connection, text_id: i64) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM lemma_text_scans WHERE text_id = ?1)",
        [text_id],
        |row| row.get(0),
    )?)
}

/// All per-text index rows of one text.
pub fn entries_for_text(conn: &rusqlite::Connection, text_id: i64) -> Result<Vec<TextLemmaEntry>> {
    let mut stmt = conn.prepare(
        "SELECT text_id, surface_key, lemma_key, lemma_display, NULLIF(pos, ''), hits
           FROM lemma_text_index
          WHERE text_id = ?1
          ORDER BY surface_key, lemma_key, pos",
    )?;
    let rows = stmt.query_map([text_id], |row| {
        Ok(TextLemmaEntry {
            text_id: row.get(0)?,
            entry: LemmaIndexEntry {
                surface_key: row.get(1)?,
                lemma_key: row.get(2)?,
                lemma_display: row.get(3)?,
                pos: row.get(4)?,
                hits: row.get(5)?,
            },
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// All lemma-index rows reduced to what POS resolution needs:
/// (surface_key, lemma_key, spaCy POS tag, hits).
pub fn pos_rows(conn: &rusqlite::Connection) -> Result<Vec<PosRow>> {
    let mut stmt =
        conn.prepare("SELECT surface_key, lemma_key, NULLIF(pos, ''), hits FROM lemma_index")?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, i64>(3)?,
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// All rows of the overall lemma index.
pub fn all_entries(conn: &rusqlite::Connection) -> Result<Vec<LemmaIndexEntry>> {
    let mut stmt = conn.prepare(
        "SELECT surface_key, lemma_key, lemma_display, NULLIF(pos, ''), hits FROM lemma_index",
    )?;
    let rows = stmt.query_map([], map_entry)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// One (term, candidate) row of the apply-index join: an unlinked base-word
/// candidate term together with one lemma-index candidate for its surface.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexCandidateRow {
    pub term_id: i64,
    pub key: String,
    pub status: crate::models::Status,
    pub term_pos: Option<String>,
    pub entry: LemmaIndexEntry,
}

/// All (term, candidate) rows for terms that are bases without forms and
/// have at least one lemma-index candidate for their surface form.
pub fn apply_candidates(conn: &rusqlite::Connection) -> Result<Vec<IndexCandidateRow>> {
    let mut stmt = conn.prepare(
        "SELECT t.id, t.text_lc, t.status, COALESCE(NULLIF(t.pos, ''), a.value),
                i.surface_key, i.lemma_key, i.lemma_display, NULLIF(i.pos, ''), i.hits
           FROM terms t
           JOIN lemma_index i ON i.surface_key = t.text_lc
           LEFT JOIN term_attributes a ON a.term_id = t.id AND a.key = 'pos'
          WHERE t.parent_id IS NULL
            AND NOT EXISTS (SELECT 1 FROM terms c WHERE c.parent_id = t.id)
          ORDER BY t.id, i.surface_key, i.hits DESC, i.lemma_key ASC, COALESCE(i.pos, '') ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(IndexCandidateRow {
            term_id: row.get(0)?,
            key: row.get(1)?,
            status: crate::models::Status::from_i32(row.get::<_, i32>(2)?)
                .unwrap_or(crate::models::Status::Unknown),
            term_pos: row.get(3)?,
            entry: LemmaIndexEntry {
                surface_key: row.get(4)?,
                lemma_key: row.get(5)?,
                lemma_display: row.get(6)?,
                pos: row.get(7)?,
                hits: row.get(8)?,
            },
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Fingerprint of everything POS sync depends on: the actual lemma-index
/// rows and curated `pos` attribute values (not just counts), plus the
/// current vocabulary rows. Compared against the stored stamp to skip
/// unchanged full syncs at startup.
pub fn index_stamp(conn: &rusqlite::Connection) -> Result<String> {
    let mut hasher = StableHasher::new();
    hasher.write_str("lemma_index");
    {
        let mut stmt = conn.prepare(
            "SELECT surface_key, lemma_key, COALESCE(pos, ''), hits
               FROM lemma_index
              ORDER BY surface_key, lemma_key, pos",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?;
        for row in rows {
            let (surface, lemma, pos, hits) = row?;
            hasher.write_str(&surface);
            hasher.write_str(&lemma);
            hasher.write_str(&pos);
            hasher.write_str(&hits.to_string());
        }
    }
    hasher.write_str("pos_attributes");
    {
        let mut stmt = conn.prepare(
            "SELECT term_id, value FROM term_attributes
              WHERE key = 'pos' ORDER BY term_id, value",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (term_id, value) = row?;
            hasher.write_str(&term_id.to_string());
            hasher.write_str(&value);
        }
    }
    hasher.write_str("terms");
    {
        let mut stmt = conn.prepare(
            "SELECT id, text_lc, COALESCE(pos, '') FROM terms ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (id, key, pos) = row?;
            hasher.write_str(&id.to_string());
            hasher.write_str(&key);
            hasher.write_str(&pos);
        }
    }
    Ok(hasher.finish_hex())
}

fn map_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<LemmaIndexEntry> {
    Ok(LemmaIndexEntry {
        surface_key: row.get(0)?,
        lemma_key: row.get(1)?,
        lemma_display: row.get(2)?,
        pos: row.get(3)?,
        hits: row.get(4)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    fn setup_text(conn: &rusqlite::Connection) -> i64 {
        conn.execute(
            "INSERT INTO texts (title, source, created_at, current_page)
             VALUES ('T', 'paste', '2026-01-01T00:00:00Z', 1)",
            [],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn insert_index(
        conn: &rusqlite::Connection,
        text_id: i64,
        surface: &str,
        pos: &str,
        hits: i64,
    ) {
        conn.execute(
            "INSERT INTO lemma_text_index
                (text_id, surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES (?1, ?2, ?2, ?2, ?3, ?4, '2026-01-01T00:00:00Z')",
            params![text_id, surface, pos, hits],
        )
        .unwrap();
    }

    fn insert_entity(
        conn: &rusqlite::Connection,
        text_id: i64,
        surface: &str,
        ent_type: &str,
        hits: i64,
    ) {
        conn.execute(
            "INSERT INTO lemma_text_entities (text_id, surface_key, ent_type, hits)
             VALUES (?1, ?2, ?3, ?4)",
            params![text_id, surface, ent_type, hits],
        )
        .unwrap();
    }

    #[test]
    fn likely_names_reject_noisy_misc_and_weak_entity_evidence() {
        let (_d, pool) = test_pool();
        let conn = pool.get().unwrap();
        let text_id = setup_text(&conn);
        // Function word with noisy MISC and PRON tag.
        insert_index(&conn, text_id, "ich", "PRON", 50);
        insert_entity(&conn, text_id, "ich", "MISC", 50);
        // Single PER hit below the minimum evidence threshold.
        insert_index(&conn, text_id, "haus", "NOUN", 10);
        insert_entity(&conn, text_id, "haus", "PER", 1);
        // Entity span over a closed-class word even with full ratio.
        insert_index(&conn, text_id, "die", "DET", 40);
        insert_entity(&conn, text_id, "die", "PER", 40);
        // MISC alone on a content word is too noisy.
        insert_index(&conn, text_id, "baum", "NOUN", 15);
        insert_entity(&conn, text_id, "baum", "MISC", 15);
        // A real proper noun and a strong PER evidence case.
        insert_index(&conn, text_id, "viola", "PROPN", 1);
        insert_index(&conn, text_id, "berlin", "NOUN", 5);
        insert_entity(&conn, text_id, "berlin", "LOC", 3);

        let names = likely_name_surfaces(&conn, text_id).unwrap();
        assert!(names.contains("viola"));
        assert!(names.contains("berlin"));
        for word in ["ich", "haus", "die", "baum"] {
            assert!(!names.contains(word), "{word} must not be a likely name: {names:?}");
            assert!(!is_likely_name(&conn, text_id, word).unwrap(), "{word}");
        }
        assert!(is_likely_name(&conn, text_id, "viola").unwrap());
    }
}
