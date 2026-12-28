//! Whole-book vocabulary analysis for the Analyze page.
//!
//! Counts are recomputed from the book's pages on every request. No cache
//! table is needed: one segmentation pass plus a batched term lookup is enough.

use std::cmp::Ordering;
use std::collections::HashMap;

use anyhow::Result;

use crate::models::{Status, Term};
use crate::repo::{TermRepo, TextRepo};
use crate::services::row_view;

/// Rows shown by the Analyze table.
pub const ANALYZE_LIMIT: usize = 100;

/// Status filter of the Analyze page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalyzeStatus {
    Unknown,
    Learning,
    Known,
    Ignored,
    All,
}

impl AnalyzeStatus {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("learning") => Self::Learning,
            Some("known") => Self::Known,
            Some("ignored") => Self::Ignored,
            Some("all") => Self::All,
            _ => Self::Unknown,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Learning => "learning",
            Self::Known => "known",
            Self::Ignored => "ignored",
            Self::All => "all",
        }
    }

    pub fn status(self) -> Option<Status> {
        match self {
            Self::Unknown => Some(Status::Unknown),
            Self::Learning => Some(Status::Learning),
            Self::Known => Some(Status::Known),
            Self::Ignored => Some(Status::Ignored),
            Self::All => None,
        }
    }
}

/// Minimum occurrence filter of the Analyze page: a word must occur at
/// least this many times. Any positive number is accepted (the form is a
/// number input); the old preset spellings still parse, and the default
/// is 5.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MinCount(pub i64);

impl MinCount {
    pub const FIVE: Self = Self(5);
    pub const ALL: Self = Self(1);

    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("all") => Self::ALL,
            Some(value) => value
                .parse::<i64>()
                .map(|count| Self(count.max(1)))
                .unwrap_or(Self::FIVE),
            None => Self::FIVE,
        }
    }

    pub fn key(self) -> String {
        self.0.to_string()
    }

    pub fn threshold(self) -> i64 {
        self.0
    }
}

/// Name filter of the Analyze page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameFilter {
    All,
    Hide,
    Only,
}

impl NameFilter {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("all") => Self::All,
            Some("only") => Self::Only,
            // Names usually crowd out vocabulary at the top of the list,
            // so they are hidden unless explicitly requested.
            _ => Self::Hide,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Hide => "hide",
            Self::Only => "only",
        }
    }
}

/// Sortable column of the Analyze table, chosen by clicking a header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalyzeSort {
    Count,
    Word,
    Base,
    Meaning,
}

impl AnalyzeSort {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("word") => Self::Word,
            Some("base") => Self::Base,
            Some("meaning") => Self::Meaning,
            _ => Self::Count,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Count => "count",
            Self::Word => "word",
            Self::Base => "base",
            Self::Meaning => "meaning",
        }
    }

    /// Default direction when a header is clicked for the first time:
    /// counts read naturally high-to-low, everything else A-to-Z.
    pub fn default_descending(self) -> bool {
        matches!(self, Self::Count)
    }
}

/// Column plus direction for the Analyze table sort.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnalyzeSortSpec {
    pub column: AnalyzeSort,
    pub descending: bool,
}

impl AnalyzeSortSpec {
    pub fn parse(sort: Option<&str>, dir: Option<&str>) -> Self {
        let column = AnalyzeSort::parse(sort);
        let descending = match dir.map(str::trim) {
            Some("desc") => true,
            Some("asc") => false,
            _ => column.default_descending(),
        };
        Self { column, descending }
    }

    pub fn key(self) -> &'static str {
        self.column.key()
    }

    pub fn dir_key(self) -> &'static str {
        if self.descending {
            "desc"
        } else {
            "asc"
        }
    }
}

impl Default for AnalyzeSortSpec {
    fn default() -> Self {
        Self {
            column: AnalyzeSort::Count,
            descending: true,
        }
    }
}

/// One row of the Analyze table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalyzeWord {
    pub key: String,
    pub text: String,
    pub hits: i64,
    pub term_id: i64,
    pub status: Status,
    pub status_class: String,
    pub status_label: String,
    pub frequency_rank: Option<i64>,
    pub frequency_rank_is_base: bool,
    pub frequency_rank_class: String,
    pub base_word: String,
    pub base_panel_url: String,
    pub meaning: String,
    pub meaning_inherited: bool,
    pub meaning_missing: bool,
    pub lookup_url: String,
    pub likely_name: bool,
    pub panel_url: String,
}

/// The filtered result of one book scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalyzeBook {
    pub words: Vec<AnalyzeWord>,
    /// Number of matching words before the limit cap.
    pub total_matching: usize,
    /// Likely-name rows excluded by the Hide names filter (0 otherwise),
    /// so the UI can say how many were hidden.
    pub hidden_names: usize,
    /// Whether spaCy has indexed this book (enables the Names filter).
    pub has_name_data: bool,
}

fn scan_counts(
    conn: &mut rusqlite::Connection,
    text_id: i64,
) -> Result<Option<HashMap<String, (String, i64)>>> {
    if TextRepo::new(&*conn).get(text_id)?.is_none() {
        return Ok(None);
    }
    // Legacy texts (imported before the token-count table) are backfilled
    // on first use; afterwards this is one indexed table read.
    crate::services::text_import::ensure_token_counts(conn, text_id)?;
    let mut counts: HashMap<String, (String, i64)> = HashMap::new();
    for row in TextRepo::new(&*conn).token_counts(text_id)? {
        counts.insert(row.key, (row.display, row.hits));
    }
    Ok(Some(counts))
}

fn has_name_data(conn: &rusqlite::Connection, text_id: i64) -> Result<bool> {
    Ok(crate::repo::LemmaRepo::new(conn).has_text_scan(text_id)?)
}

/// Returns display forms for every key in a book. Used by the bulk action so
/// newly created vocabulary rows keep the source casing.
pub fn display_forms(
    conn: &mut rusqlite::Connection,
    text_id: i64,
) -> Result<Option<HashMap<String, String>>> {
    Ok(scan_counts(conn, text_id)?.map(|counts| {
        counts
            .into_iter()
            .map(|(key, (display, _))| (key, display))
            .collect()
    }))
}

/// Scans a book, joins statuses, applies the three filters, and returns the
/// most frequent rows. `limit` is usually [`ANALYZE_LIMIT`]; 0 means no cap.
pub fn analyze_book(
    conn: &mut rusqlite::Connection,
    text_id: i64,
    status_filter: AnalyzeStatus,
    min_count: MinCount,
    name_filter: NameFilter,
    limit: usize,
    sort: AnalyzeSortSpec,
) -> Result<Option<AnalyzeBook>> {
    let Some(counts) = scan_counts(conn, text_id)? else {
        return Ok(None);
    };

    let threshold = min_count.threshold();
    let candidates: Vec<(String, (String, i64))> = counts
        .into_iter()
        .filter(|(_, (_, hits))| *hits >= threshold)
        .collect();
    let keys: Vec<String> = candidates.iter().map(|(key, _)| key.clone()).collect();
    let grouped = crate::services::senses::group_by_key(TermRepo::new(conn).find_by_lcs(&keys)?);
    let hints = crate::repo::LemmaRepo::new(conn).dominant_pos_by_surface(text_id)?;
    let terms: HashMap<String, Term> = crate::services::senses::resolve_all(&grouped, &hints);
    let name_surfaces = crate::repo::LemmaRepo::new(conn).likely_name_surfaces(text_id)?;
    let parent_ids: Vec<i64> = terms.values().filter_map(|term| term.parent_id).collect();
    let parents: HashMap<i64, Term> = TermRepo::new(conn)
        .find_by_ids(&parent_ids)?
        .into_iter()
        .map(|term| (term.id, term))
        .collect();
    let wanted_status = status_filter.status();

    let mut words = Vec::new();
    let mut hidden_names = 0usize;
    for (key, (display, hits)) in candidates {
        let term = terms.get(&key);
        let status = term.map(|term| term.status).unwrap_or(Status::Unknown);
        if wanted_status.is_some_and(|wanted| wanted != status) {
            continue;
        }
        let likely_name = name_surfaces.contains(&key);
        if name_filter == NameFilter::Hide && likely_name {
            hidden_names += 1;
        }
        if (name_filter == NameFilter::Hide && likely_name)
            || (name_filter == NameFilter::Only && !likely_name)
        {
            continue;
        }
        words.push(match term {
            Some(term) => {
                let parent = term.parent_id.and_then(|parent_id| parents.get(&parent_id));
                let enrichment = row_view::enrich_term(term, parent, Some(text_id));
                AnalyzeWord {
                    text: term.text.clone(),
                    key,
                    hits,
                    term_id: term.id,
                    status,
                    status_class: status.css_class().to_string(),
                    status_label: String::new(),
                    frequency_rank: enrichment.frequency_rank,
                    frequency_rank_is_base: enrichment.frequency_rank_is_base,
                    frequency_rank_class: enrichment.frequency_rank_class,
                    base_word: enrichment.base_word,
                    base_panel_url: enrichment.base_panel_url,
                    meaning: enrichment.meaning,
                    meaning_inherited: enrichment.meaning_inherited,
                    meaning_missing: enrichment.meaning_missing,
                    lookup_url: String::new(),
                    likely_name,
                    panel_url: row_view::panel_url_existing(term.id, Some(text_id)),
                }
            }
            None => AnalyzeWord {
                panel_url: row_view::panel_url_new(&key, &display, Some(text_id)),
                text: display,
                key,
                hits,
                term_id: 0,
                status,
                status_class: status.css_class().to_string(),
                status_label: String::new(),
                frequency_rank: None,
                frequency_rank_is_base: false,
                frequency_rank_class: String::new(),
                base_word: String::new(),
                base_panel_url: String::new(),
                meaning: row_view::MISSING_MEANING.to_string(),
                meaning_inherited: false,
                meaning_missing: true,
                lookup_url: String::new(),
                likely_name,
            },
        });
    }

    words.sort_by(|left, right| {
        let primary = match sort.column {
            AnalyzeSort::Count => {
                if sort.descending {
                    right.hits.cmp(&left.hits)
                } else {
                    left.hits.cmp(&right.hits)
                }
            }
            AnalyzeSort::Word => {
                let ordering = left.text.to_lowercase().cmp(&right.text.to_lowercase());
                if sort.descending {
                    ordering.reverse()
                } else {
                    ordering
                }
            }
            AnalyzeSort::Base => {
                ordering_empty_last(&left.base_word, &right.base_word, sort.descending)
            }
            AnalyzeSort::Meaning => ordering_empty_last(
                &meaning_sort_value(left),
                &meaning_sort_value(right),
                sort.descending,
            ),
        };
        primary
            .then_with(|| right.hits.cmp(&left.hits))
            .then_with(|| left.text.to_lowercase().cmp(&right.text.to_lowercase()))
            .then_with(|| left.key.cmp(&right.key))
    });
    let total_matching = words.len();
    if limit > 0 {
        words.truncate(limit);
    }

    Ok(Some(AnalyzeBook {
        words,
        total_matching,
        has_name_data: has_name_data(conn, text_id)?,
        hidden_names,
    }))
}

/// Empty values (no base word, or the "–" placeholder for a missing
/// meaning) always sort last, in both directions.
fn ordering_empty_last(left: &str, right: &str, descending: bool) -> Ordering {
    match (left.is_empty(), right.is_empty()) {
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        _ => {
            let ordering = left.to_lowercase().cmp(&right.to_lowercase());
            if descending {
                ordering.reverse()
            } else {
                ordering
            }
        }
    }
}

fn meaning_sort_value(word: &AnalyzeWord) -> String {
    if word.meaning == "–" {
        String::new()
    } else {
        word.meaning.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ParentSource;
    use crate::services::{families, import_text};

    #[test]
    fn min_count_parses_numbers_and_defaults_to_five() {
        assert_eq!(MinCount::parse(None), MinCount::FIVE);
        assert_eq!(MinCount::parse(Some("7")), MinCount(7));
        assert_eq!(MinCount::parse(Some("all")), MinCount::ALL);
        assert_eq!(MinCount::parse(Some("0")), MinCount(1));
        assert_eq!(MinCount::parse(Some("bogus")), MinCount::FIVE);
        assert_eq!(NameFilter::parse(None), NameFilter::Hide);
        assert_eq!(NameFilter::parse(Some("all")), NameFilter::All);
    }

    #[test]
    fn sort_spec_defaults_to_count_descending() {
        assert_eq!(AnalyzeSortSpec::default().column, AnalyzeSort::Count);
        assert!(AnalyzeSortSpec::default().descending);
        assert!(!AnalyzeSortSpec::parse(Some("word"), None).descending);
        assert!(AnalyzeSortSpec::parse(Some("word"), Some("desc")).descending);
    }

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    #[test]
    fn legacy_text_without_token_counts_is_backfilled_on_analyze() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        // Bypass import_text: create the text at repo level like a
        // pre-token-count-table legacy row.
        TextRepo::new(&conn)
            .create_with_pages(
                "Legacy",
                "paste",
                &[("Haus Haus Baum. Baum.".to_string(), 4)],
            )
            .unwrap();
        assert!(!TextRepo::new(&conn).has_token_counts(1).unwrap());
        let analysis = analyze_book(
            &mut conn,
            1,
            AnalyzeStatus::All,
            MinCount::ALL,
            NameFilter::All,
            ANALYZE_LIMIT,
            AnalyzeSortSpec::default(),
        )
        .unwrap()
        .unwrap();
        let haus = analysis
            .words
            .iter()
            .find(|word| word.key == "haus")
            .expect("haus in analysis");
        assert_eq!(haus.hits, 2);
        assert!(TextRepo::new(&conn).has_token_counts(1).unwrap());
    }

    #[test]
    fn filters_status_count_and_names() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        {
            let repo = TermRepo::new(&conn);
            repo.upsert_seed("Haus", "", "", Some(10), Status::Known, &[])
                .unwrap();
            repo.upsert_seed("gehen", "", "", Some(5), Status::Learning, &[])
                .unwrap();
            repo.upsert_seed("Keks", "", "", Some(500), Status::Known, &[])
                .unwrap();
        }
        import_text(
            &mut conn,
            "T",
            "Haus Haus Haus Haus Haus. gehen gehen gehen gehen gehen. Baum Baum Baum Baum Baum. Viola Viola Viola Viola Viola. Keks Keks Keks Keks Keks.",
            150,
        )
        .unwrap();
        conn.execute(
            "INSERT INTO lemma_text_scans (text_id, fingerprint, model, scanned_at)
             VALUES (1, 'fp', 'model', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO lemma_text_index
                (text_id, surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES (1, 'viola', 'viola', 'Viola', 'PROPN', 5, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO lemma_text_entities (text_id, surface_key, ent_type, hits)
             VALUES (1, 'viola', 'PER', 5)",
            [],
        )
        .unwrap();

        let unknown = analyze_book(
            &mut conn,
            1,
            AnalyzeStatus::Unknown,
            MinCount::FIVE,
            NameFilter::All,
            100,
            AnalyzeSortSpec::default(),
        )
        .unwrap()
        .unwrap();
        assert!(unknown.has_name_data);
        assert_eq!(unknown.words[0].text, "Baum");
        assert!(unknown.words.iter().any(|word| word.text == "Viola"));
        assert!(!unknown.words.iter().any(|word| word.text == "Haus"));

        let hidden = analyze_book(
            &mut conn,
            1,
            AnalyzeStatus::Unknown,
            MinCount::FIVE,
            NameFilter::Hide,
            100,
            AnalyzeSortSpec::default(),
        )
        .unwrap()
        .unwrap();
        assert!(!hidden.words.iter().any(|word| word.text == "Viola"));
        assert!(hidden.words.iter().any(|word| word.text == "Baum"));

        let only_names = analyze_book(
            &mut conn,
            1,
            AnalyzeStatus::Unknown,
            MinCount::FIVE,
            NameFilter::Only,
            100,
            AnalyzeSortSpec::default(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(only_names.words.len(), 1);
        assert_eq!(only_names.words[0].text, "Viola");

        let all_status = analyze_book(
            &mut conn,
            1,
            AnalyzeStatus::All,
            MinCount::FIVE,
            NameFilter::All,
            100,
            AnalyzeSortSpec::default(),
        )
        .unwrap()
        .unwrap();
        assert!(all_status.words.iter().any(|word| word.text == "Haus"));
        assert!(all_status.words.iter().any(|word| word.text == "gehen"));
    }

    #[test]
    fn min_count_and_limit_work() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(&mut conn, "T", "eins eins eins zwei zwei drei.", 150).unwrap();
        let all = analyze_book(
            &mut conn,
            1,
            AnalyzeStatus::Unknown,
            MinCount::ALL,
            NameFilter::All,
            2,
            AnalyzeSortSpec::default(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(all.words.len(), 2);
        assert_eq!(all.total_matching, 3);
        assert_eq!(all.words[0].text, "eins");
        assert_eq!(all.words[0].hits, 3);
    }

    #[test]
    fn display_forms_keep_source_casing() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(&mut conn, "T", "Haus steht. Haus fällt.", 150).unwrap();
        let forms = display_forms(&mut conn, 1).unwrap().unwrap();
        assert_eq!(forms.get("haus").map(String::as_str), Some("Haus"));
    }

    #[test]
    fn carries_frequency_rank_and_inherits_the_base_rank() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        {
            let repo = TermRepo::new(&conn);
            repo.upsert_seed("Haus", "house", "", Some(10), Status::Unknown, &[])
                .unwrap();
            repo.upsert_seed("Häuser", "", "", None, Status::Unknown, &[])
                .unwrap();
        }
        import_text(&mut conn, "T", "Haus Häuser", 150).unwrap();
        let haus = TermRepo::new(&conn).find_by_lc("haus").unwrap().unwrap();
        let haeuser = TermRepo::new(&conn).find_by_lc("häuser").unwrap().unwrap();
        families::link_parent(&conn, haeuser.id, haus.id, ParentSource::Manual).unwrap();
        // Legacy state: a rank stored on the form itself must be ignored
        // in favour of the base word's rank.
        conn.execute(
            "UPDATE terms SET frequency_rank = 999 WHERE id = ?1",
            [haeuser.id],
        )
        .unwrap();

        let analysis = analyze_book(
            &mut conn,
            1,
            AnalyzeStatus::All,
            MinCount::ALL,
            NameFilter::All,
            100,
            AnalyzeSortSpec::default(),
        )
        .unwrap()
        .unwrap();
        let haus_word = analysis
            .words
            .iter()
            .find(|word| word.key == "haus")
            .unwrap();
        assert_eq!(haus_word.frequency_rank, Some(10));
        assert!(!haus_word.frequency_rank_is_base);
        assert!(haus_word.base_word.is_empty());
        assert_eq!(haus_word.meaning, "house");
        assert!(!haus_word.meaning_inherited);
        let haeuser_word = analysis
            .words
            .iter()
            .find(|word| word.key == "häuser")
            .unwrap();
        assert_eq!(haeuser_word.frequency_rank, Some(10));
        assert!(haeuser_word.frequency_rank_is_base);
        assert_eq!(haeuser_word.base_word, "Haus");
        assert!(haeuser_word.base_panel_url.contains("/panel"));
        assert_eq!(haeuser_word.meaning, "house");
        assert!(haeuser_word.meaning_inherited);
    }
}
