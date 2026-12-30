//! Cross-book unknown-word study list for the Lab.
//!
//! Aggregates the persisted per-text token counts (`text_token_counts`) by
//! normalized key so the most frequent unknown words across the whole library
//! can be studied first.

use std::cmp::Ordering;
use std::collections::HashMap;

use anyhow::Result;

use crate::models::Status;
use crate::repo::TermRepo;
use crate::services::row_view;
use crate::services::text_import::ensure_token_counts;
use crate::text::normalize_key;

use super::analyze::NameFilter;

/// Default cap for the study-list table. The response still reports the full
/// number of matching rows.
pub const STUDY_LIST_LIMIT: usize = 200;

/// Default minimum cross-book hit count.
pub const STUDY_LIST_DEFAULT_MIN_HITS: i64 = 10;

/// Status filter of the study list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudyStatusFilter {
    Unknown,
    Learning,
    Open,
    Ignored,
    All,
}

impl StudyStatusFilter {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("learning") => Self::Learning,
            Some("open") => Self::Open,
            Some("ignored") => Self::Ignored,
            Some("all") => Self::All,
            _ => Self::Unknown,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Learning => "learning",
            Self::Open => "open",
            Self::Ignored => "ignored",
            Self::All => "all",
        }
    }

    fn matches(self, status: Status) -> bool {
        match self {
            Self::Unknown => status == Status::Unknown,
            Self::Learning => status == Status::Learning,
            Self::Open => matches!(status, Status::Unknown | Status::Learning),
            Self::Ignored => status == Status::Ignored,
            Self::All => true,
        }
    }
}

/// Sort order of the study list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudySort {
    Hits,
    Books,
    Word,
    Rank,
}

impl StudySort {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("books") => Self::Books,
            Some("word") => Self::Word,
            Some("rank") => Self::Rank,
            _ => Self::Hits,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Hits => "hits",
            Self::Books => "books",
            Self::Word => "word",
            Self::Rank => "rank",
        }
    }
}

/// Query parameters of the study list.
#[derive(Debug, Clone)]
pub struct StudyListParams {
    pub status: StudyStatusFilter,
    pub names: NameFilter,
    pub min_hits: i64,
    pub min_books: i64,
    pub search: String,
    pub sort: StudySort,
    pub limit: usize,
}

impl Default for StudyListParams {
    fn default() -> Self {
        Self {
            status: StudyStatusFilter::Unknown,
            names: NameFilter::Hide,
            min_hits: STUDY_LIST_DEFAULT_MIN_HITS,
            min_books: 1,
            search: String::new(),
            sort: StudySort::Hits,
            limit: STUDY_LIST_LIMIT,
        }
    }
}

/// One row of the cross-book study list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudyListRow {
    pub key: String,
    pub text: String,
    pub hits: i64,
    pub book_count: i64,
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
    pub panel_url: String,
    pub likely_name: bool,
}

/// Result of one study-list query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudyListResult {
    pub rows: Vec<StudyListRow>,
    pub total_matching: usize,
    pub total_distinct_words: usize,
    pub hidden_names: usize,
}

struct Aggregate {
    key: String,
    display: String,
    hits: i64,
    book_count: i64,
}

/// Backfills legacy texts that have pages but no token counts yet, then
/// aggregates all token counts in SQL using the covering key index.
fn collect_aggregates(
    conn: &mut rusqlite::Connection,
    min_hits: i64,
    min_books: i64,
) -> Result<(Vec<Aggregate>, usize)> {
    let missing_text_ids: Vec<i64> = {
        let mut stmt = conn.prepare(
            "SELECT t.id
               FROM texts t
              WHERE NOT EXISTS (
                    SELECT 1 FROM text_token_counts c WHERE c.text_id = t.id
              )
              ORDER BY t.id",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, i64>(0))?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row?);
        }
        ids
    };
    for text_id in missing_text_ids {
        ensure_token_counts(conn, text_id)?;
    }

    let total_distinct_words: i64 = conn.query_row(
        "SELECT COUNT(DISTINCT key) FROM text_token_counts",
        [],
        |row| row.get(0),
    )?;
    // SQLite's documented bare-column rule with a single MAX(hits) picks the
    // display form from the row with the highest hits for each key.
    let mut stmt = conn.prepare(
        "SELECT key,
                SUM(hits) AS total_hits,
                COUNT(*) AS book_count,
                display,
                MAX(hits) AS max_hits
           FROM text_token_counts
          GROUP BY key
         HAVING total_hits >= ?1 AND book_count >= ?2",
    )?;
    let rows = stmt.query_map([min_hits, min_books], |row| {
        Ok(Aggregate {
            key: row.get(0)?,
            hits: row.get(1)?,
            book_count: row.get(2)?,
            display: row.get(3)?,
        })
    })?;
    let mut aggregates = Vec::new();
    for row in rows {
        aggregates.push(row?);
    }
    Ok((aggregates, total_distinct_words.max(0) as usize))
}

/// Builds the cross-book study list.
pub fn study_list(
    conn: &mut rusqlite::Connection,
    params: &StudyListParams,
) -> Result<StudyListResult> {
    let min_hits = params.min_hits.max(1);
    let min_books = params.min_books.max(1);
    let (all, total_distinct_words) = collect_aggregates(conn, min_hits, min_books)?;
    let search_key = normalize_key(params.search.trim());

    let candidates: Vec<Aggregate> = all
        .into_iter()
        .filter(|entry| {
            search_key.is_empty()
                || entry.key.contains(&search_key)
                || normalize_key(&entry.display).contains(&search_key)
        })
        .collect();
    let likely_names = if candidates.is_empty() {
        std::collections::HashSet::new()
    } else {
        crate::repo::lemmas::all_likely_name_surfaces(conn)?
    };

    let keys: Vec<String> = candidates.iter().map(|entry| entry.key.clone()).collect();
    let grouped = crate::services::senses::group_by_key(TermRepo::new(conn).find_by_lcs(&keys)?);
    let terms: HashMap<String, crate::models::Term> =
        crate::services::senses::resolve_all(&grouped, &HashMap::new());
    let parent_ids: Vec<i64> = terms.values().filter_map(|term| term.parent_id).collect();
    let parents: HashMap<i64, crate::models::Term> = TermRepo::new(conn)
        .find_by_ids(&parent_ids)?
        .into_iter()
        .map(|term| (term.id, term))
        .collect();

    let mut rows = Vec::new();
    let mut hidden_names = 0usize;
    for entry in candidates {
        let term = terms.get(&entry.key);
        // Families share one status; use the strongest status of a form and
        // its base so stale form rows can never show as Unknown while the
        // base word is Known/Learning.
        let status = match term {
            Some(term) => {
                let parent_status = term
                    .parent_id
                    .and_then(|id| parents.get(&id))
                    .map(|parent| parent.status);
                match parent_status {
                    Some(parent_status) => term.status.merge(parent_status),
                    None => term.status,
                }
            }
            None => Status::Unknown,
        };
        if !params.status.matches(status) {
            continue;
        }
        let likely_name = likely_names.contains(&entry.key);
        if params.names == NameFilter::Hide && likely_name {
            hidden_names += 1;
            continue;
        }
        if params.names == NameFilter::Only && !likely_name {
            continue;
        }
        let text = term
            .map(|term| term.text.clone())
            .filter(|text| !text.trim().is_empty())
            .unwrap_or_else(|| entry.display.clone());
        rows.push(match term {
            Some(term) => {
                let parent = term.parent_id.and_then(|id| parents.get(&id));
                let enrichment = row_view::enrich_term(term, parent, None);
                StudyListRow {
                    key: entry.key,
                    text,
                    hits: entry.hits,
                    book_count: entry.book_count,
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
                    panel_url: row_view::panel_url_existing(term.id, None),
                    likely_name,
                }
            }
            None => StudyListRow {
                key: entry.key.clone(),
                text,
                hits: entry.hits,
                book_count: entry.book_count,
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
                panel_url: row_view::panel_url_new(&entry.key, &entry.display, None),
                likely_name,
            },
        });
    }

    rows.sort_by(|left, right| {
        let primary = match params.sort {
            StudySort::Hits => right.hits.cmp(&left.hits),
            StudySort::Books => right.book_count.cmp(&left.book_count),
            StudySort::Word => left.text.to_lowercase().cmp(&right.text.to_lowercase()),
            StudySort::Rank => match (left.frequency_rank, right.frequency_rank) {
                (Some(a), Some(b)) => a.cmp(&b),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            },
        };
        primary
            .then_with(|| right.hits.cmp(&left.hits))
            .then_with(|| left.text.to_lowercase().cmp(&right.text.to_lowercase()))
            .then_with(|| left.key.cmp(&right.key))
    });

    let total_matching = rows.len();
    if params.limit > 0 {
        rows.truncate(params.limit);
    }

    Ok(StudyListResult {
        rows,
        total_matching,
        total_distinct_words,
        hidden_names,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Status;
    use crate::services::import_text;

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    #[test]
    fn aggregates_hits_and_books_across_texts_and_filters_unknown() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(&mut conn, "A", "Haus Haus Baum", 150).unwrap();
        import_text(&mut conn, "B", "Haus Katze", 150).unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "house", "", None, Status::Known, &[])
            .unwrap();

        // The default minimum is 10 hits, so these tiny counts are hidden.
        let default_result = study_list(&mut conn, &StudyListParams::default()).unwrap();
        assert_eq!(default_result.total_matching, 0);
        assert_eq!(default_result.total_distinct_words, 3);

        let params = StudyListParams {
            min_hits: 1,
            ..StudyListParams::default()
        };
        let result = study_list(&mut conn, &params).unwrap();
        assert_eq!(result.total_distinct_words, 3);
        // Haus is known so it is filtered out; Baum has 1 hit, Katze 1 hit.
        let keys: Vec<&str> = result.rows.iter().map(|row| row.key.as_str()).collect();
        assert!(!keys.contains(&"haus"));
        assert_eq!(result.total_matching, 2);

        let params = StudyListParams {
            status: StudyStatusFilter::All,
            min_hits: 1,
            ..StudyListParams::default()
        };
        let all = study_list(&mut conn, &params).unwrap();
        let haus = all.rows.iter().find(|row| row.key == "haus").unwrap();
        assert_eq!(haus.hits, 3);
        assert_eq!(haus.book_count, 2);
    }

    #[test]
    fn min_hits_min_books_and_search_filter_rows() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(&mut conn, "A", "Haus Haus Baum", 150).unwrap();
        import_text(&mut conn, "B", "Haus Katze", 150).unwrap();

        let params = StudyListParams {
            min_hits: 2,
            ..StudyListParams::default()
        };
        let result = study_list(&mut conn, &params).unwrap();
        assert_eq!(result.rows.len(), 1);
        assert_eq!(result.rows[0].key, "haus");

        let params = StudyListParams {
            min_hits: 1,
            min_books: 2,
            status: StudyStatusFilter::Open,
            ..StudyListParams::default()
        };
        let result = study_list(&mut conn, &params).unwrap();
        assert_eq!(result.rows.len(), 1);
        assert_eq!(result.rows[0].key, "haus");

        let params = StudyListParams {
            min_hits: 1,
            search: "katz".to_string(),
            ..StudyListParams::default()
        };
        let result = study_list(&mut conn, &params).unwrap();
        assert_eq!(result.rows.len(), 1);
        assert_eq!(result.rows[0].key, "katze");
    }

    #[test]
    fn study_list_forms_inherit_base_status_from_stale_rows() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(&mut conn, "Buch", "Du könntest das schaffen.", 150).unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("können", "can; to be able to", "", Some(22), Status::Known, &[])
            .unwrap();
        repo.upsert_seed("könntest", "", "", None, Status::Unknown, &[])
            .unwrap();
        let base_id = repo.find_by_lc("können").unwrap().unwrap().id;
        let form_id = repo.find_by_lc("könntest").unwrap().unwrap().id;
        // Simulate a stale legacy row diverged from its known base.
        conn.execute(
            "UPDATE terms SET parent_id = ?1, status = 0 WHERE id = ?2",
            [base_id, form_id],
        )
        .unwrap();

        let params = StudyListParams {
            min_hits: 1,
            ..StudyListParams::default()
        };
        let unknown = study_list(&mut conn, &params).unwrap();
        assert!(unknown.rows.iter().all(|row| row.key != "könntest"));

        let all = study_list(
            &mut conn,
            &StudyListParams {
                status: StudyStatusFilter::All,
                min_hits: 1,
                ..StudyListParams::default()
            },
        )
        .unwrap();
        let row = all
            .rows
            .iter()
            .find(|row| row.key == "könntest")
            .unwrap();
        assert_eq!(row.status, Status::Known);
        assert_eq!(row.meaning, "can; to be able to");
        assert!(row.meaning_inherited);
    }

    #[test]
    fn likely_names_are_hidden_by_default_and_can_be_shown_or_isolated() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(&mut conn, "A", "Viola und Haus", 150).unwrap();
        conn.execute(
            "INSERT INTO lemma_text_index
                (text_id, surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES (1, 'viola', 'viola', 'Viola', 'PROPN', 1, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();

        let params = StudyListParams {
            min_hits: 1,
            ..StudyListParams::default()
        };
        let result = study_list(&mut conn, &params).unwrap();
        assert!(result.rows.iter().all(|row| row.key != "viola"));
        assert_eq!(result.hidden_names, 1);
        assert!(result.rows.iter().any(|row| row.key == "haus"));

        let params = StudyListParams {
            names: NameFilter::All,
            min_hits: 1,
            ..StudyListParams::default()
        };
        let result = study_list(&mut conn, &params).unwrap();
        let viola = result.rows.iter().find(|row| row.key == "viola").unwrap();
        assert!(viola.likely_name);

        let params = StudyListParams {
            names: NameFilter::Only,
            min_hits: 1,
            ..StudyListParams::default()
        };
        let result = study_list(&mut conn, &params).unwrap();
        assert_eq!(result.rows.len(), 1);
        assert_eq!(result.rows[0].key, "viola");
    }
}
