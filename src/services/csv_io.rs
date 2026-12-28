//! CSV import and export for vocabulary.
//!
//! The import detects encoding and delimiter on its own, accepts
//! German and English column names and merges rows via the
//! normalized key. The preview runs in a
//! rolled-back transaction; the export writes the current selection
//! entirely into memory (a deliberate deviation from the streamed
//! variant, see the plan).

use std::collections::{BTreeSet, HashMap};

use anyhow::{Context, Result};
use csv::{ReaderBuilder, StringRecord, WriterBuilder};
use rusqlite::params;

use crate::i18n::Lang;
use crate::models::{Status, TermQuery};
use crate::repo::{TermRepo, UpsertOutcome};
use crate::text::{is_single_word, normalize_key, normalize_text};

/// Maximum number of sample rows in an import preview.
const SAMPLE_LIMIT: usize = 5;

/// Summary of a CSV import or a preview.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CsvPreview {
    pub total_rows: usize,
    pub inserted: usize,
    pub updated: usize,
    pub skipped: usize,
    pub non_single_token: usize,
    pub warnings: Vec<String>,
    pub sample: Vec<SampleRow>,
}

/// A sample row for the import preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SampleRow {
    pub word: String,
    pub meaning: String,
    pub frequency_rank: Option<i64>,
}

/// Runs a read-only dry run of the import without changing the database.
pub fn preview_csv(conn: &mut rusqlite::Connection, bytes: &[u8]) -> Result<CsvPreview> {
    preview_csv_with_lang(conn, bytes, Lang::En)
}

/// Like [`preview_csv`], but with warnings in the requested language.
pub fn preview_csv_with_lang(
    conn: &mut rusqlite::Connection,
    bytes: &[u8],
    lang: Lang,
) -> Result<CsvPreview> {
    apply_csv(conn, bytes, lang, true)
}

/// Imports the CSV file atomically and returns the summary.
pub fn import_csv(conn: &mut rusqlite::Connection, bytes: &[u8]) -> Result<CsvPreview> {
    import_csv_with_lang(conn, bytes, Lang::En)
}

/// Like [`import_csv`], but with warnings in the requested language.
pub fn import_csv_with_lang(
    conn: &mut rusqlite::Connection,
    bytes: &[u8],
    lang: Lang,
) -> Result<CsvPreview> {
    let tx = conn.transaction()?;
    let bulk = should_suspend_maintenance_triggers(&tx, bytes)?;
    let suspended = if bulk {
        suspend_maintenance_triggers(&tx)?
    } else {
        Vec::new()
    };
    let preview = apply_csv(&tx, bytes, lang, false)?;
    let _ = crate::services::lemmas::apply_index(&tx)?;
    crate::services::families::normalize_families(&tx)?;
    crate::services::library_stats::mark_all_texts_dirty(&tx, true, true)?;
    if bulk {
        // Rebuild the FTS index once for the whole transaction instead of
        // paying per-row trigram trigger work on a large import.
        tx.execute_batch("INSERT INTO terms_fts(terms_fts) VALUES('rebuild');")?;
        restore_triggers(&tx, &suspended)?;
        tx.execute("UPDATE vocabulary_stats SET dirty = 1 WHERE id = 1", [])?;
    }
    tx.commit()?;
    crate::services::sync_term_positions(conn)?;
    Ok(preview)
}

/// Exports all vocabulary matching the query as CSV with a UTF-8 BOM.
///
/// The output is built in memory. Status appears as a
/// lowercase name, each existing attribute key as its own
/// column, so that a re-import preserves status and extra fields.
pub fn export_csv(conn: &rusqlite::Connection, query: &TermQuery) -> Result<Vec<u8>> {
    let repo = TermRepo::new(conn);
    let terms = repo.list_all(query)?;
    let ids: Vec<i64> = terms.iter().map(|term| term.id).collect();
    let attributes_by_term = repo.attributes_for_ids(&ids)?;

    let mut attribute_keys = BTreeSet::new();
    for attributes in attributes_by_term.values() {
        for (key, _) in attributes {
            if !key.eq_ignore_ascii_case("pos") {
                attribute_keys.insert(key.clone());
            }
        }
    }

    let mut headers = vec![
        "word".to_string(),
        "meaning".to_string(),
        "example_sentence".to_string(),
        "frequency_rank".to_string(),
        "status".to_string(),
        "pos".to_string(),
    ];
    headers.extend(attribute_keys.iter().cloned());

    let mut writer = WriterBuilder::new().from_writer(Vec::new());
    writer.write_record(&headers)?;
    for term in &terms {
        let attributes = attributes_by_term.get(&term.id);
        let pos = term
            .pos
            .clone()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                attributes.and_then(|attrs| {
                    attrs
                        .iter()
                        .find(|(key, _)| key == "pos")
                        .map(|(_, value)| value.clone())
                })
            })
            .unwrap_or_default();
        let mut record = vec![
            term.text.clone(),
            term.meaning.clone(),
            term.example_sentence.clone(),
            term.frequency_rank
                .map(|rank| rank.to_string())
                .unwrap_or_default(),
            term.status.key().to_string(),
            pos,
        ];
        for key in &attribute_keys {
            let value = attributes
                .and_then(|attrs| attrs.iter().find(|(name, _)| name == key))
                .map(|(_, value)| value.as_str())
                .unwrap_or("");
            record.push(value.to_string());
        }
        writer.write_record(&record)?;
    }
    let body = writer.into_inner()?;

    let mut output = Vec::with_capacity(body.len() + 3);
    output.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    output.extend_from_slice(&body);
    Ok(output)
}

/// In-memory lookup of existing vocabulary rows for the CSV import. Keeping
/// one row per (key, pos) avoids a SELECT per CSV line and lets the preview
/// run through the exact same matching rules without writing to SQLite.
#[derive(Default)]
struct TermIndex {
    /// normalized key -> [(stored pos, term id, parent id)], in id order
    entries: HashMap<String, Vec<(String, i64, Option<i64>)>>,
    next_id: i64,
}

impl TermIndex {
    fn load(conn: &rusqlite::Connection) -> Result<Self> {
        let mut stmt = conn.prepare_cached(
            "SELECT id, text_lc, COALESCE(pos, ''), parent_id FROM terms ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<i64>>(3)?,
            ))
        })?;
        let mut index = Self {
            entries: HashMap::new(),
            next_id: 1,
        };
        for row in rows {
            let (id, key, pos, parent_id) = row?;
            index
                .entries
                .entry(key)
                .or_default()
                .push((pos, id, parent_id));
            index.next_id = index.next_id.max(id.saturating_add(1));
        }
        Ok(index)
    }

    fn find(&self, key: &str, pos: &str) -> Option<(i64, Option<i64>)> {
        let entries = self.entries.get(key)?;
        if pos.is_empty() {
            // `find_by_lc`: a known POS wins over the legacy unknown-POS row,
            // then the lowest id decides.
            return entries
                .iter()
                .min_by_key(|(stored_pos, id, _)| (stored_pos.is_empty(), *id))
                .map(|(_, id, parent_id)| (*id, *parent_id));
        }
        entries
            .iter()
            .find(|(stored_pos, _, _)| stored_pos == pos)
            .or_else(|| entries.iter().find(|(stored_pos, _, _)| stored_pos.is_empty()))
            .map(|(_, id, parent_id)| (*id, *parent_id))
    }

    fn insert(&mut self, key: &str, pos: &str, id: i64) {
        self.entries
            .entry(key.to_string())
            .or_default()
            .push((pos.to_string(), id, None));
    }

    fn adopt_pos(&mut self, key: &str, id: i64, pos: &str) {
        if let Some(entry) = self
            .entries
            .get_mut(key)
            .and_then(|entries| entries.iter_mut().find(|(_, entry_id, _)| *entry_id == id))
        {
            if entry.0.is_empty() {
                entry.0 = pos.to_string();
            }
        }
    }
}

/// Large imports suspend the FTS and cached-count maintenance triggers and
/// rebuild the search index once afterwards. Small imports keep the triggers
/// so they do not pay for a full index rebuild on a huge existing library.
fn should_suspend_maintenance_triggers(
    conn: &rusqlite::Connection,
    bytes: &[u8],
) -> Result<bool> {
    let estimated_rows = bytes.iter().filter(|byte| **byte == b'\n').count();
    if estimated_rows < 500 {
        return Ok(false);
    }
    let existing: i64 =
        conn.query_row("SELECT COUNT(*) FROM terms", [], |row| row.get(0))?;
    Ok(existing < (estimated_rows as i64).saturating_mul(8))
}

fn suspend_maintenance_triggers(conn: &rusqlite::Connection) -> Result<Vec<String>> {
    let triggers: Vec<(String, String)> = {
        let mut stmt = conn.prepare(
            "SELECT name, sql FROM sqlite_master
              WHERE type = 'trigger'
                AND sql IS NOT NULL
                AND (name LIKE 'terms_fts_%' OR name LIKE 'vocabulary_stats_%')
              ORDER BY name",
        )?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut sql = Vec::with_capacity(triggers.len());
    for (name, statement) in triggers {
        conn.execute_batch(&format!("DROP TRIGGER IF EXISTS {name};"))?;
        sql.push(statement);
    }
    Ok(sql)
}

fn restore_triggers(conn: &rusqlite::Connection, statements: &[String]) -> Result<()> {
    for statement in statements {
        conn.execute_batch(statement)?;
    }
    Ok(())
}

/// Performs the actual import on the given connection. With `dry_run` true,
/// rows are matched and counted exactly but no SQL writes are executed.
fn apply_csv(
    conn: &rusqlite::Connection,
    bytes: &[u8],
    lang: Lang,
    dry_run: bool,
) -> Result<CsvPreview> {
    let text = decode(bytes);
    let delimiter = sniff_delimiter(&text);
    let mut reader = ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(true)
        .flexible(true)
        .from_reader(text.as_bytes());

    let headers = reader.headers()?.clone();
    let mapping = HeaderMapping::new(&headers);
    let mut index = TermIndex::load(conn)?;
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let mut update_stmt = conn.prepare_cached(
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
    let mut insert_stmt = conn.prepare_cached(
        "INSERT INTO terms
            (text, text_lc, pos, meaning, example_sentence, frequency_rank, status, created_at, updated_at)
         VALUES (?1, ?2, ?8, ?3, ?4, ?5, ?6, ?7, ?7)",
    )?;
    let mut attribute_stmt = conn.prepare_cached(
        "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, ?2, ?3)
         ON CONFLICT(term_id, key) DO UPDATE SET value = excluded.value",
    )?;
    let mut status_stmt = conn.prepare_cached(
        "UPDATE terms SET status = ?2, updated_at = ?3
          WHERE id = ?1 OR parent_id = ?1",
    )?;
    let mut preview = CsvPreview::default();
    let mut warnings: Vec<CsvWarning> = Vec::new();

    for (index_in_file, record) in reader.records().enumerate() {
        let line = index_in_file + 2;
        let record =
            record.with_context(|| format!("CSV-Zeile {line} konnte nicht gelesen werden"))?;
        preview.total_rows += 1;

        let word = mapping.field(&record, mapping.word).trim();
        if word.is_empty() {
            preview.skipped += 1;
            continue;
        }

        let meaning = mapping.field(&record, mapping.meaning).trim();
        let sentence = mapping.field(&record, mapping.sentence).trim();
        let rank = parse_rank(mapping.field(&record, mapping.rank), line, &mut warnings);
        let status = mapping.status.and_then(|_| {
            parse_status(mapping.field(&record, mapping.status), line, &mut warnings)
        });
        let attributes = mapping.attributes(&record);

        if !is_single_word(word) {
            preview.non_single_token += 1;
        }

        // A `pos` column (or attribute) identifies the sense, so rows for
        // Essen/NOUN and essen/VERB become two vocabulary entries.
        let pos = attributes
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case("pos"))
            .and_then(|(_, value)| {
                crate::models::Pos::from_attribute(value)
                    .or_else(|| crate::models::Pos::from_key(value))
                    .or_else(|| crate::models::Pos::from_tag(value))
            })
            .map(|pos| pos.key().to_string())
            .unwrap_or_default();
        let display = normalize_text(word);
        let key = normalize_key(word);

        let (term_id, outcome, parent_id) = match index.find(&key, &pos) {
            Some((id, parent_id)) => {
                if !dry_run {
                    update_stmt.execute(params![
                        id,
                        &display,
                        meaning,
                        sentence,
                        rank,
                        &now,
                        parent_id,
                        &pos
                    ])?;
                }
                if !pos.is_empty() {
                    index.adopt_pos(&key, id, &pos);
                }
                (id, UpsertOutcome::Updated, parent_id)
            }
            None => {
                let id = if dry_run {
                    let id = index.next_id;
                    index.next_id += 1;
                    id
                } else {
                    insert_stmt.execute(params![
                        &display,
                        &key,
                        meaning,
                        sentence,
                        rank,
                        status.unwrap_or(Status::Unknown).as_i32(),
                        &now,
                        &pos
                    ])?;
                    let id = conn.last_insert_rowid();
                    index.next_id = index.next_id.max(id.saturating_add(1));
                    id
                };
                index.insert(&key, &pos, id);
                (id, UpsertOutcome::Inserted, None)
            }
        };
        if !dry_run {
            for (attribute_key, value) in &attributes {
                attribute_stmt.execute(params![term_id, attribute_key, value])?;
            }
        }
        match outcome {
            UpsertOutcome::Inserted => preview.inserted += 1,
            UpsertOutcome::Updated => {
                preview.updated += 1;
                if let Some(status) = status {
                    if !dry_run {
                        let root_id = parent_id.unwrap_or(term_id);
                        status_stmt.execute(params![root_id, status.as_i32(), &now])?;
                    }
                }
            }
        }

        if preview.sample.len() < SAMPLE_LIMIT {
            preview.sample.push(SampleRow {
                word: word.to_string(),
                meaning: meaning.to_string(),
                frequency_rank: rank,
            });
        }
    }

    preview.warnings = warnings
        .iter()
        .map(|warning| warning.message(lang))
        .collect();
    Ok(preview)
}

/// Maps the header rows to the known fields. Unknown, non-empty
/// headers become attribute keys (original text, trimmed only).
#[derive(Debug, Default)]
struct HeaderMapping {
    word: Option<usize>,
    meaning: Option<usize>,
    sentence: Option<usize>,
    rank: Option<usize>,
    status: Option<usize>,
    attributes: Vec<(usize, String)>,
}

impl HeaderMapping {
    fn new(headers: &StringRecord) -> Self {
        let mut mapping = Self::default();
        for (index, header) in headers.iter().enumerate() {
            let trimmed = header.trim();
            if trimmed.is_empty() {
                continue;
            }
            match normalize_header(trimmed).as_str() {
                "word" | "term" | "german" => set_first(&mut mapping.word, index),
                "meaning" | "translation" | "definition" => set_first(&mut mapping.meaning, index),
                "sentence" | "example" | "example_sentence" => {
                    set_first(&mut mapping.sentence, index)
                }
                "frequency_rank" | "frequency" | "rank" | "freq" => {
                    set_first(&mut mapping.rank, index)
                }
                "status" | "familiarity" => set_first(&mut mapping.status, index),
                _ => mapping.attributes.push((index, trimmed.to_string())),
            }
        }
        mapping
    }

    fn field<'a>(&self, record: &'a StringRecord, column: Option<usize>) -> &'a str {
        column.and_then(|index| record.get(index)).unwrap_or("")
    }

    fn attributes(&self, record: &StringRecord) -> Vec<(String, String)> {
        self.attributes
            .iter()
            .filter_map(|(index, key)| {
                let value = record.get(*index).unwrap_or("").trim();
                (!value.is_empty()).then(|| (key.clone(), value.to_string()))
            })
            .collect()
    }
}

fn set_first(slot: &mut Option<usize>, index: usize) {
    if slot.is_none() {
        *slot = Some(index);
    }
}

/// Trims, lowercases and replaces spaces and hyphens with
/// underscores so aliases match regardless of spelling.
fn normalize_header(header: &str) -> String {
    header.trim().to_lowercase().replace([' ', '-'], "_")
}

/// Strips a UTF-8 BOM and decodes as UTF-8; if that fails,
/// Windows-1252 is assumed (typical German Excel exports).
fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xEFu8, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
    }
}

/// Detects the delimiter based on the first line. On a tie or
/// when none occurs, the comma wins.
fn sniff_delimiter(text: &str) -> u8 {
    let first_line = text.split('\n').next().unwrap_or("");
    let mut delimiter = b',';
    let mut best = first_line.matches(',').count();
    for candidate in *b";\t" {
        let count = first_line.matches(candidate as char).count();
        if count > best {
            best = count;
            delimiter = candidate;
        }
    }
    delimiter
}

/// Reads the frequency rank. Empty cells stay empty; invalid values are
/// warned about and taken as “no rank”, without discarding the word.
/// Kind of a non-fatal CSV cell problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsvWarningKind {
    InvalidRank,
    InvalidStatus,
}

/// A non-fatal CSV cell problem, localized only at the preview boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvWarning {
    pub line: usize,
    pub value: String,
    pub kind: CsvWarningKind,
}

impl CsvWarning {
    /// Localized display text (the preview shows these strings).
    pub fn message(&self, lang: Lang) -> String {
        match (self.kind, lang) {
            (CsvWarningKind::InvalidRank, Lang::En) => {
                format!(
                    "Line {}: invalid frequency rank \"{}\" – ignored.",
                    self.line, self.value
                )
            }
            (CsvWarningKind::InvalidRank, Lang::De) => {
                format!(
                    "Zeile {}: ungültiger Frequenzrang \"{}\" – wird ignoriert.",
                    self.line, self.value
                )
            }
            (CsvWarningKind::InvalidStatus, Lang::En) => {
                format!(
                    "Line {}: unknown status \"{}\" – ignored.",
                    self.line, self.value
                )
            }
            (CsvWarningKind::InvalidStatus, Lang::De) => {
                format!(
                    "Zeile {}: unbekannter Status \"{}\" – wird ignoriert.",
                    self.line, self.value
                )
            }
        }
    }
}

fn parse_rank(raw: &str, line: usize, warnings: &mut Vec<CsvWarning>) -> Option<i64> {
    let value = raw.trim();
    if value.is_empty() {
        return None;
    }
    match value.parse::<i64>() {
        Ok(rank) if rank > 0 => Some(rank),
        _ => {
            warnings.push(CsvWarning {
                line,
                value: value.to_string(),
                kind: CsvWarningKind::InvalidRank,
            });
            None
        }
    }
}

/// Reads the status from a name or a Lute number.
///
/// Lute maps `0` to Unknown, `1`–`5` to Learning, `98` to Ignored and
/// `99` to Known. Empty cells and unknown values return `None`
/// (“no status given”), so existing vocabulary keeps its status;
/// unknown values are additionally warned about.
fn parse_status(raw: &str, line: usize, warnings: &mut Vec<CsvWarning>) -> Option<Status> {
    let value = raw.trim().to_lowercase();
    if value.is_empty() {
        return None;
    }
    if let Some(status) = Status::from_key(&value) {
        return Some(status);
    }
    match value.parse::<i64>() {
        Ok(0) => Some(Status::Unknown),
        Ok(1..=5) => Some(Status::Learning),
        Ok(98) => Some(Status::Ignored),
        Ok(99) => Some(Status::Known),
        _ => {
            warnings.push(CsvWarning {
                line,
                value: raw.trim().to_string(),
                kind: CsvWarningKind::InvalidStatus,
            });
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::TermKind;
    use crate::models::{Status, TermQuery, TermSort};
    use crate::repo::TermRepo;

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    fn all_terms_query() -> TermQuery {
        TermQuery {
            search: None,
            status: None,
            pos: None,
            sort: TermSort::Alphabetical,
            descending: false,
            kind: TermKind::All,
            base: None,
            page: 1,
            per_page: 100,
        }
    }

    #[test]
    fn detects_semicolon_and_windows_1252() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        // "word;meaning;frequency_rank\r\nStraße;street;3\r\n" encoded as Windows-1252
        let (bytes, _, _) =
            encoding_rs::WINDOWS_1252.encode("word;meaning;frequency_rank\r\nStraße;street;3\r\n");
        let p = import_csv(&mut conn, &bytes).unwrap();
        assert_eq!(p.inserted, 1);
        let t = TermRepo::new(&conn).find_by_lc("straße").unwrap().unwrap();
        assert_eq!(t.meaning, "street");
        assert_eq!(t.frequency_rank, Some(3));
    }

    #[test]
    fn utf8_bom_and_comma_work() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(b"word,meaning\r\ngehen,to go\r\n");
        let p = import_csv(&mut conn, &bytes).unwrap();
        assert_eq!(p.inserted, 1);
    }

    #[test]
    fn detects_tab_delimiter() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let p = import_csv(&mut conn, b"word\tmeaning\r\nHaus\thouse\r\n").unwrap();
        assert_eq!(p.inserted, 1);
        assert_eq!(
            TermRepo::new(&conn)
                .find_by_lc("haus")
                .unwrap()
                .unwrap()
                .meaning,
            "house"
        );
    }

    #[test]
    fn aliases_and_extra_columns_become_attributes() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let csv = "German;Translation;Example;Rank;Gender\r\nHaus;house;Das Haus;10;das\r\n";
        let p = import_csv(&mut conn, csv.as_bytes()).unwrap();
        assert_eq!(p.inserted, 1);
        let repo = TermRepo::new(&conn);
        let t = repo.find_by_lc("haus").unwrap().unwrap();
        assert_eq!(t.meaning, "house");
        assert_eq!(t.example_sentence, "Das Haus");
        assert_eq!(t.frequency_rank, Some(10));
        assert_eq!(
            repo.attributes(t.id).unwrap(),
            vec![("Gender".to_string(), "das".to_string())]
        );
    }

    #[test]
    fn status_column_names_and_lute_numbers() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let csv = "word,meaning,status\r\na,,known\r\nb,,98\r\nc,,3\r\n";
        import_csv(&mut conn, csv.as_bytes()).unwrap();
        let repo = TermRepo::new(&conn);
        assert_eq!(repo.find_by_lc("a").unwrap().unwrap().status, Status::Known);
        assert_eq!(
            repo.find_by_lc("b").unwrap().unwrap().status,
            Status::Ignored
        );
        assert_eq!(
            repo.find_by_lc("c").unwrap().unwrap().status,
            Status::Learning
        );
    }

    #[test]
    fn duplicates_merge_and_blank_words_skip_and_non_single_token_is_counted_but_kept() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let csv = "word,meaning\r\nHaus,house\r\nhaus,home\r\n,blank\r\nE-Mail,e-mail\r\nzwei Wörter,phrase\r\n";
        let p = import_csv(&mut conn, csv.as_bytes()).unwrap();
        assert_eq!(p.inserted, 3); // Haus, E-Mail, and the kept phrase "zwei Wörter"
        assert_eq!(p.updated, 1); // haus merges into Haus
        assert_eq!(p.skipped, 1); // blank word
        assert_eq!(p.non_single_token, 1);
        let t = TermRepo::new(&conn).find_by_lc("haus").unwrap().unwrap();
        assert_eq!(t.meaning, "home");
        assert_eq!(
            TermRepo::new(&conn)
                .find_by_lc("e-mail")
                .unwrap()
                .unwrap()
                .text,
            "E-Mail"
        );
    }

    #[test]
    fn preview_does_not_commit() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let p = preview_csv(&mut conn, b"word,meaning\r\nHaus,house\r\n").unwrap();
        assert_eq!(p.inserted, 1);
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM terms", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn export_roundtrips_status_and_attributes() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        TermRepo::new(&conn)
            .upsert_seed(
                "Haus",
                "house",
                "Das Haus",
                Some(10),
                Status::Known,
                &[("gender".into(), "das".into())],
            )
            .unwrap();
        let q = TermQuery {
            search: None,
            status: None,
            pos: None,
            sort: TermSort::Alphabetical,
            descending: false,
            kind: TermKind::All,
            base: None,
            page: 1,
            per_page: 100,
        };
        let bytes = export_csv(&conn, &q).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("word"));
        assert!(text.contains("known"));
        assert!(text.contains("gender"));
        // import into a fresh DB
        let (_d2, pool2) = setup();
        let mut conn2 = pool2.get().unwrap();
        import_csv(&mut conn2, text.as_bytes()).unwrap();
        let repo = TermRepo::new(&conn2);
        let t = repo.find_by_lc("haus").unwrap().unwrap();
        assert_eq!(t.status, Status::Known);
        assert_eq!(t.example_sentence, "Das Haus");
        assert_eq!(
            repo.attributes(t.id).unwrap(),
            vec![("gender".to_string(), "das".to_string())]
        );
    }

    #[test]
    fn status_column_absent_preserves_existing_status() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        TermRepo::new(&conn)
            .upsert_seed("Haus", "house", "", None, Status::Known, &[])
            .unwrap();
        let p = import_csv(&mut conn, b"word,meaning\r\nhaus,home\r\n").unwrap();
        assert_eq!(p.updated, 1);
        let t = TermRepo::new(&conn).find_by_lc("haus").unwrap().unwrap();
        assert_eq!(t.status, Status::Known);
        assert_eq!(t.meaning, "home");
    }

    #[test]
    fn status_column_applies_on_update() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        TermRepo::new(&conn)
            .upsert_seed("Haus", "house", "", None, Status::Unknown, &[])
            .unwrap();
        let p = import_csv(&mut conn, b"word,status\r\nhaus,known\r\n").unwrap();
        assert_eq!(p.updated, 1);
        assert_eq!(
            TermRepo::new(&conn)
                .find_by_lc("haus")
                .unwrap()
                .unwrap()
                .status,
            Status::Known
        );
    }

    #[test]
    fn blank_status_cell_preserves_existing_status_and_defaults_new_rows() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        TermRepo::new(&conn)
            .upsert_seed("Haus", "house", "", None, Status::Known, &[])
            .unwrap();
        let p = import_csv(&mut conn, b"word,status\r\nhaus,\r\nneu,\r\n").unwrap();
        assert_eq!(p.updated, 1);
        assert_eq!(p.inserted, 1);
        let repo = TermRepo::new(&conn);
        assert_eq!(
            repo.find_by_lc("haus").unwrap().unwrap().status,
            Status::Known
        );
        assert_eq!(
            repo.find_by_lc("neu").unwrap().unwrap().status,
            Status::Unknown
        );
    }

    #[test]
    fn explicit_learning_status_applies_on_update() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        TermRepo::new(&conn)
            .upsert_seed("Haus", "house", "", None, Status::Unknown, &[])
            .unwrap();
        let p = import_csv(&mut conn, b"word,status\r\nhaus,learning\r\n").unwrap();
        assert_eq!(p.updated, 1);
        assert_eq!(
            TermRepo::new(&conn)
                .find_by_lc("haus")
                .unwrap()
                .unwrap()
                .status,
            Status::Learning
        );
    }

    #[test]
    fn warnings_use_selected_language() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let german =
            import_csv_with_lang(&mut conn, b"word,frequency_rank\r\nHaus,abc\r\n", Lang::De)
                .unwrap();
        assert!(german.warnings[0].contains("Zeile 2"));
        let english =
            import_csv_with_lang(&mut conn, b"word,status\r\nHaus,irgendwas\r\n", Lang::En)
                .unwrap();
        assert!(english.warnings[0].contains("Line 2"));
    }

    #[test]
    fn unrecognized_status_cell_preserves_existing_status_and_warns() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        TermRepo::new(&conn)
            .upsert_seed("Haus", "house", "", None, Status::Known, &[])
            .unwrap();
        let p = import_csv(&mut conn, b"word,status\r\nhaus,irgendwas\r\n").unwrap();
        assert_eq!(p.updated, 1);
        assert!(!p.warnings.is_empty());
        assert_eq!(
            TermRepo::new(&conn)
                .find_by_lc("haus")
                .unwrap()
                .unwrap()
                .status,
            Status::Known
        );
    }

    #[test]
    fn invalid_rank_warns_and_keeps_word() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        for invalid in ["abc", "0", "-3"] {
            let p = import_csv(
                &mut conn,
                format!("word,frequency_rank\r\nHaus{invalid},{invalid}\r\n").as_bytes(),
            )
            .unwrap();
            assert_eq!(p.inserted, 1);
            assert!(!p.warnings.is_empty(), "{invalid} must warn");
            assert_eq!(
                TermRepo::new(&conn)
                    .find_by_lc(&format!("haus{invalid}"))
                    .unwrap()
                    .unwrap()
                    .frequency_rank,
                None
            );
        }
    }

    #[test]
    fn warnings_are_all_kept_by_the_service() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let mut csv = String::from("word,frequency_rank\r\n");
        for i in 0..60 {
            csv.push_str(&format!("wort{i},abc\r\n"));
        }
        let preview = import_csv(&mut conn, csv.as_bytes()).unwrap();
        assert_eq!(preview.inserted, 60);
        assert_eq!(preview.warnings.len(), 60);
    }

    #[test]
    fn header_normalization_accepts_spaces_and_hyphens() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let csv = "Word;Meaning;Frequency Rank;Example-Sentence\r\nHaus;house;7;Das Haus\r\n";
        let p = import_csv(&mut conn, csv.as_bytes()).unwrap();
        assert_eq!(p.inserted, 1);
        let t = TermRepo::new(&conn).find_by_lc("haus").unwrap().unwrap();
        assert_eq!(t.meaning, "house");
        assert_eq!(t.frequency_rank, Some(7));
        assert_eq!(t.example_sentence, "Das Haus");
    }

    #[test]
    fn export_escapes_quotes_and_commas_roundtrip() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let meaning = "house, building";
        let sentence = "Er sagt \"Hallo\"";
        TermRepo::new(&conn)
            .upsert_seed(
                "Haus",
                meaning,
                sentence,
                Some(4),
                Status::Known,
                &[("gender".into(), "das".into())],
            )
            .unwrap();
        let bytes = export_csv(&conn, &all_terms_query()).unwrap();

        let (_d2, pool2) = setup();
        let mut conn2 = pool2.get().unwrap();
        import_csv(&mut conn2, &bytes).unwrap();
        let repo = TermRepo::new(&conn2);
        let t = repo.find_by_lc("haus").unwrap().unwrap();
        assert_eq!(t.meaning, meaning);
        assert_eq!(t.example_sentence, sentence);
        assert_eq!(t.status, Status::Known);
        assert_eq!(
            repo.attributes(t.id).unwrap(),
            vec![("gender".to_string(), "das".to_string())]
        );
    }

    #[test]
    fn export_respects_status_filter() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "", "", None, Status::Known, &[])
            .unwrap();
        repo.upsert_seed("Baum", "", "", None, Status::Unknown, &[])
            .unwrap();

        let q = TermQuery {
            search: None,
            status: Some(Status::Known),
            pos: None,
            sort: TermSort::Alphabetical,
            descending: false,
            kind: TermKind::All,
            base: None,
            page: 1,
            per_page: 100,
        };
        let text = String::from_utf8(export_csv(&conn, &q).unwrap()).unwrap();
        assert!(text.contains("Haus"));
        assert!(!text.contains("Baum"));
    }

    #[test]
    fn large_import_preview_is_read_only_and_import_restores_triggers_and_fts() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let mut csv = String::from("word,meaning,status\n");
        for i in 0..600 {
            csv.push_str(&format!("Wort{i},Bedeutung{i},learning\n"));
        }
        let preview = preview_csv(&mut conn, csv.as_bytes()).unwrap();
        assert_eq!(preview.inserted, 600);
        assert_eq!(preview.updated, 0);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM terms", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0, "preview must not write rows");

        let imported = import_csv(&mut conn, csv.as_bytes()).unwrap();
        assert_eq!(imported.inserted, 600);
        let triggers: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master
                  WHERE type = 'trigger'
                    AND (name LIKE 'terms_fts_%' OR name LIKE 'vocabulary_stats_%')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(triggers, 9, "bulk import must restore all triggers");

        let repo = TermRepo::new(&conn);
        let word = repo.find_by_lc("wort42").unwrap().unwrap();
        repo.update(
            word.id,
            &crate::models::TermUpdate {
                meaning: "frisch".into(),
                example_sentence: "".into(),
                frequency_rank: None,
                status: Status::Learning,
            },
        )
        .unwrap();
        let search = TermQuery {
            search: Some("frisch".into()),
            status: None,
            pos: None,
            sort: TermSort::Alphabetical,
            descending: false,
            kind: TermKind::All,
            base: None,
            page: 1,
            per_page: 10,
        };
        assert_eq!(repo.count(&search).unwrap(), 1);
        repo.upsert_seed("Neu", "", "", None, Status::Unknown, &[])
            .unwrap();
        assert_eq!(repo.count_untouched_unknowns().unwrap(), 1);
    }

    #[test]
    fn export_import_roundtrips_pos_identity_for_homographs() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed_pos("Essen", "noun", "food", "", None, Status::Known, &[])
            .unwrap();
        repo.upsert_seed_pos("essen", "verb", "to eat", "", None, Status::Learning, &[])
            .unwrap();
        let bytes = export_csv(&conn, &all_terms_query()).unwrap();

        let (_d2, pool2) = setup();
        let mut conn2 = pool2.get().unwrap();
        import_csv(&mut conn2, &bytes).unwrap();
        let imported = TermRepo::new(&conn2);
        let noun = imported.find_by_lc_pos("essen", "noun").unwrap().unwrap();
        let verb = imported.find_by_lc_pos("essen", "verb").unwrap().unwrap();
        assert_eq!(noun.meaning, "food");
        assert_eq!(noun.status, Status::Known);
        assert_eq!(verb.meaning, "to eat");
        assert_eq!(verb.status, Status::Learning);
    }
}
