//! Study List: one hub for unknown-word lists, in two scopes.
//!
//! Without `?book=` it aggregates token counts across the whole library.
//! With `?book={id}` it shows the per-book analysis that used to live at
//! `/texts/{id}/analyze` (the old URL now redirects here). Both scopes share
//! the same services (`analyze_book` / `study_list`), term panel, and status
//! actions; only the aggregation scope and the defaults differ.

use askama::Template;
use axum::extract::{Query, RawForm, State};
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use serde::Deserialize;

use crate::i18n::Lang;
use crate::models::Status;
use crate::repo::TextRepo;
use crate::services::{
    analyze_book, display_forms, set_status_for_keys, AnalyzeSort, AnalyzeSortSpec, AnalyzeStatus,
    AnalyzeWord, MinCount, NameFilter, StudyListParams, StudyListRow, StudySort,
    StudyStatusFilter, ANALYZE_LIMIT, STUDY_LIST_DEFAULT_MIN_HITS, STUDY_LIST_LIMIT,
};
use crate::web::error::{render_with_lang as render, with_conn_lang, AppError};
use crate::web::forms::parse_form_pairs;
use crate::web::state::AppState;

#[derive(Debug, Deserialize)]
pub struct StudyListQuery {
    pub book: Option<String>,
    pub status: Option<String>,
    pub names: Option<String>,
    pub min: Option<String>,
    pub books: Option<String>,
    pub q: Option<String>,
    pub sort: Option<String>,
    pub limit: Option<String>,
    pub dir: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct StudyStatusForm {
    pub key: String,
    #[serde(default)]
    pub text: String,
    pub status: i32,
    #[serde(default)]
    pub book: Option<String>,
}

#[derive(Debug, Clone)]
struct BookOption {
    id: i64,
    title: String,
    selected: bool,
}

#[derive(Debug, Clone)]
struct AnalyzeOption {
    value: String,
    label: String,
    selected: bool,
}

#[derive(Template)]
#[template(path = "study_list.html")]
struct StudyListTemplate {
    // Scope switcher.
    books: Vec<BookOption>,
    book_scope: bool,
    selected_book_id: i64,
    text_id: i64,
    // Library scope.
    rows: Vec<StudyListRow>,
    total_matching: usize,
    total_matching_label: String,
    total_distinct_words_label: String,
    hidden_names: usize,
    hidden_names_label: String,
    status_value: String,
    names_value: String,
    min_hits: String,
    min_books: String,
    q: String,
    sort_value: String,
    limit: usize,
    // Book scope (Analyze).
    words: Vec<AnalyzeWord>,
    analyze_status_options: Vec<AnalyzeOption>,
    analyze_name_options: Vec<AnalyzeOption>,
    has_name_data: bool,
    min_value: String,
    limit_value: String,
    limit_label: String,
    analyze_limit_options: Vec<AnalyzeOption>,
    sort_dir: String,
    word_sort_url: String,
    base_sort_url: String,
    meaning_sort_url: String,
    count_sort_url: String,
    lang: Lang,
}

/// Fragment for HTMX filter/sort updates in book scope; renders the shared
/// analyze results partial only.
#[derive(Template)]
#[template(path = "partials/analyze_results.html")]
struct StudyBookResultsTemplate {
    text_id: i64,
    words: Vec<AnalyzeWord>,
    total_matching: usize,
    limit_value: String,
    limit_label: String,
    status_value: String,
    min_value: String,
    names_value: String,
    sort_value: String,
    sort_dir: String,
    word_sort_url: String,
    base_sort_url: String,
    meaning_sort_url: String,
    count_sort_url: String,
    hidden_names: usize,
    lang: Lang,
}

/// Legacy Lab URL: the study list lives at `/study-list` now.
pub async fn study_list_redirect() -> Redirect {
    Redirect::to("/study-list")
}

fn parse_positive(raw: Option<&str>, default: i64) -> i64 {
    raw.map(str::trim)
        .filter(|value| !value.is_empty())
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|value| *value >= 1)
        .unwrap_or(default)
}

fn parse_book_id(raw: Option<&str>) -> Option<i64> {
    raw.and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|id| *id > 0)
}

/// Shows the study list. With `?book={id}` the scope is that single book
/// (the former Analyze page); otherwise the whole library.
pub async fn study_list_page(
    State(state): State<AppState>,
    Query(query): Query<StudyListQuery>,
    headers: HeaderMap,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let book_id = parse_book_id(query.book.as_deref());

    if let Some(book_id) = book_id {
        return study_book_page(state, query, headers, book_id).await;
    }

    let status = StudyStatusFilter::parse(query.status.as_deref());
    let names = NameFilter::parse(query.names.as_deref());
    let sort = StudySort::parse(query.sort.as_deref());
    let min_hits = parse_positive(query.min.as_deref(), STUDY_LIST_DEFAULT_MIN_HITS);
    let min_books = parse_positive(query.books.as_deref(), 1);
    let limit = match query.limit.as_deref().map(str::trim) {
        Some("100") => 100,
        Some("500") => 500,
        _ => STUDY_LIST_LIMIT,
    };
    let q = query.q.unwrap_or_default().trim().to_string();
    let params = StudyListParams {
        status,
        names,
        min_hits,
        min_books,
        search: q.clone(),
        sort,
        limit,
    };
    let params_for_query = params.clone();
    let (mut result, books) = with_conn_lang(&state, lang, move |conn| {
        let result = crate::services::study_list(conn, &params_for_query)?;
        let books = book_options(conn, None)?;
        Ok((result, books))
    })
    .await?;
    let dictionary_template = state.dictionary_template();
    for row in &mut result.rows {
        row.status_label = row.status.label(lang).to_string();
        row.lookup_url = crate::services::dictionary::lookup_url(&dictionary_template, &row.text);
    }
    render(
        StudyListTemplate {
            books,
            book_scope: false,
            selected_book_id: 0,
            text_id: 0,
            rows: result.rows,
            total_matching: result.total_matching,
            total_matching_label: crate::services::stats_charts::format_count(result.total_matching as i64),
            total_distinct_words_label: crate::services::stats_charts::format_count(
                result.total_distinct_words as i64,
            ),
            hidden_names: result.hidden_names,
            hidden_names_label: crate::services::stats_charts::format_count(result.hidden_names as i64),
            status_value: status.key().to_string(),
            names_value: names.key().to_string(),
            min_hits: min_hits.to_string(),
            min_books: min_books.to_string(),
            q,
            sort_value: sort.key().to_string(),
            limit: limit as usize,
            words: Vec::new(),
            analyze_status_options: Vec::new(),
            analyze_name_options: Vec::new(),
            has_name_data: false,
            min_value: String::new(),
            limit_value: String::new(),
            limit_label: String::new(),
            analyze_limit_options: Vec::new(),
            sort_dir: String::new(),
            word_sort_url: String::new(),
            base_sort_url: String::new(),
            meaning_sort_url: String::new(),
            count_sort_url: String::new(),
            lang,
        },
        lang,
    )
    .await
}

fn book_options(conn: &mut rusqlite::Connection, selected: Option<i64>) -> anyhow::Result<Vec<BookOption>> {
    Ok(TextRepo::new(&*conn)
        .list()?
        .into_iter()
        .map(|text| BookOption {
            selected: selected == Some(text.id),
            id: text.id,
            title: text.title,
        })
        .collect())
}

/// Per-book scope: the former Analyze page, now living in the Study List hub.
async fn study_book_page(
    state: AppState,
    query: StudyListQuery,
    headers: HeaderMap,
    book_id: i64,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let status_filter = AnalyzeStatus::parse(query.status.as_deref());
    let min_count = MinCount::parse(query.min.as_deref());
    let name_filter = NameFilter::parse(query.names.as_deref());
    let limit = parse_limit(query.limit.as_deref());
    let sort = AnalyzeSortSpec::parse(query.sort.as_deref(), query.dir.as_deref());

    let loaded = with_conn_lang(&state, lang, move |conn| {
        if TextRepo::new(conn).get(book_id)?.is_none() {
            return Ok(None);
        }
        let books = book_options(conn, Some(book_id))?;
        let analysis = analyze_book(conn, book_id, status_filter, min_count, name_filter, limit, sort)?;
        Ok(analysis.map(|analysis| (books, analysis)))
    })
    .await?;
    let Some((books, analysis)) = loaded else {
        return Err(AppError::not_found(
            lang,
            match lang {
                Lang::En => format!("Text {book_id} was not found."),
                Lang::De => format!("Text {book_id} wurde nicht gefunden."),
            },
        ));
    };

    let dictionary_template = state.dictionary_template();
    let mut words = analysis.words;
    for word in &mut words {
        word.status_label = word.status.label(lang).to_string();
        word.lookup_url = crate::services::dictionary::lookup_url(&dictionary_template, &word.text);
    }

    let status_value = status_filter.key().to_string();
    let min_value = min_count.key();
    let names_value = name_filter.key().to_string();
    let limit_value = limit_key(limit);
    let limit_label = limit_label(limit, lang);
    let sort_value = sort.key().to_string();
    let sort_dir = sort.dir_key().to_string();
    let sort_url = |column: AnalyzeSort, dir: &str| {
        format!(
            "/study-list?book={book_id}&status={status_value}&min={min_value}&names={names_value}&limit={limit_value}&sort={}&dir={dir}",
            column.key()
        )
    };
    let word_sort_url = sort_url(AnalyzeSort::Word, next_dir(sort, AnalyzeSort::Word));
    let base_sort_url = sort_url(AnalyzeSort::Base, next_dir(sort, AnalyzeSort::Base));
    let meaning_sort_url = sort_url(AnalyzeSort::Meaning, next_dir(sort, AnalyzeSort::Meaning));
    let count_sort_url = sort_url(AnalyzeSort::Count, next_dir(sort, AnalyzeSort::Count));
    let hidden_names = analysis.hidden_names;

    if headers.contains_key("hx-request") {
        return render(
            StudyBookResultsTemplate {
                text_id: book_id,
                words,
                total_matching: analysis.total_matching,
                limit_value,
                limit_label,
                status_value,
                min_value,
                names_value,
                sort_value,
                sort_dir,
                word_sort_url,
                base_sort_url,
                meaning_sort_url,
                count_sort_url,
                hidden_names,
                lang,
            },
            lang,
        )
        .await;
    }

    render(
        StudyListTemplate {
            books,
            book_scope: true,
            selected_book_id: book_id,
            text_id: book_id,
            rows: Vec::new(),
            total_matching: analysis.total_matching,
            total_matching_label: crate::services::stats_charts::format_count(
                analysis.total_matching as i64,
            ),
            total_distinct_words_label: "0".to_string(),
            hidden_names,
            hidden_names_label: crate::services::stats_charts::format_count(hidden_names as i64),
            status_value: status_filter.key().to_string(),
            names_value: name_filter.key().to_string(),
            min_hits: String::new(),
            min_books: String::new(),
            q: String::new(),
            sort_value: sort_value.clone(),
            limit: limit,
            words,
            analyze_status_options: analyze_status_options(status_filter, lang),
            analyze_name_options: name_options(name_filter, lang),
            has_name_data: analysis.has_name_data,
            min_value: min_value,
            limit_value: limit_value,
            limit_label: limit_label,
            analyze_limit_options: limit_options(limit, lang),
            sort_dir: sort_dir,
            word_sort_url,
            base_sort_url,
            meaning_sort_url,
            count_sort_url,
            lang,
        },
        lang,
    )
    .await
}

/// Applies a quick status to one study-list row, removing it via HTMX or
/// redirecting back (to the book scope when `book` is given).
pub async fn set_study_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<StudyStatusForm>,
) -> Result<Response, AppError> {
    let lang = state.lang();
    let Some(status) = Status::from_i32(form.status) else {
        return Err(AppError::bad_request(
            lang,
            lang.pick("Invalid status.", "Ungültiger Status."),
        ));
    };
    if form.key.trim().is_empty() {
        return Err(AppError::bad_request(
            lang,
            lang.pick("Missing word.", "Wort fehlt."),
        ));
    }
    let book_id = parse_book_id(form.book.as_deref());
    let entries = vec![(form.key, form.text)];
    with_conn_lang(&state, lang, move |conn| {
        let keys: Vec<String> = entries.iter().map(|(key, _)| key.clone()).collect();
        let ids: Vec<i64> = crate::repo::TermRepo::new(&*conn)
            .find_by_lcs(&keys)?
            .into_iter()
            .map(|term| term.id)
            .collect();
        let snapshot = crate::services::families::snapshot_statuses(conn, &ids)?;
        crate::repo::HistoryRepo::new(&*conn).record("study_list_status", &snapshot)?;
        set_status_for_keys(conn, &entries, status)
    })
    .await?;
    if headers.contains_key("hx-request") {
        Ok(Html(String::new()).into_response())
    } else {
        let target = match book_id {
            Some(id) => format!("/study-list?book={id}"),
            None => "/study-list".to_string(),
        };
        Ok(Redirect::to(&target).into_response())
    }
}

#[derive(Debug, Default)]
struct StudyBulkForm {
    book: Option<String>,
    selected: Vec<String>,
    action: Option<String>,
    status: Option<String>,
    min: Option<String>,
    names: Option<String>,
    limit: Option<String>,
    sort: Option<String>,
    dir: Option<String>,
}

/// Applies Known/Learning/Ignore to all selected rows of one book (bulk bar
/// of the book scope) in one transaction, then redirects back to that scope.
pub async fn bulk_status(
    State(state): State<AppState>,
    RawForm(body): RawForm,
) -> Result<Response, AppError> {
    let lang = state.lang();
    let form = parse_bulk_form(&body);
    let Some(book_id) = parse_book_id(form.book.as_deref()) else {
        return Err(AppError::bad_request(
            lang,
            lang.pick("Missing book.", "Buch fehlt."),
        ));
    };
    let status = match form.action.as_deref() {
        Some("known") => Status::Known,
        Some("learning") => Status::Learning,
        Some("ignore") => Status::Ignored,
        _ => {
            return Err(AppError::bad_request(
                lang,
                lang.pick("Invalid action.", "Ungültige Aktion."),
            ))
        }
    };
    let status_value = AnalyzeStatus::parse(form.status.as_deref()).key();
    let min_value = MinCount::parse(form.min.as_deref()).key();
    let names_value = NameFilter::parse(form.names.as_deref()).key();
    let limit_value = limit_key(parse_limit(form.limit.as_deref()));
    let sort_spec = AnalyzeSortSpec::parse(form.sort.as_deref(), form.dir.as_deref());

    if !form.selected.is_empty() {
        let selected = form.selected;
        let entries = with_conn_lang(&state, lang, move |conn| {
            let Some(forms) = display_forms(conn, book_id)? else {
                return Ok(None);
            };
            Ok(Some(
                selected
                    .into_iter()
                    .map(|key| {
                        let display = forms.get(&key).cloned().unwrap_or_else(|| key.clone());
                        (key, display)
                    })
                    .collect::<Vec<_>>(),
            ))
        })
        .await?;
        let Some(entries) = entries else {
            return Err(AppError::not_found(
                lang,
                match lang {
                    Lang::En => format!("Text {book_id} was not found."),
                    Lang::De => format!("Text {book_id} wurde nicht gefunden."),
                },
            ));
        };
        with_conn_lang(&state, lang, move |conn| {
            let keys: Vec<String> = entries.iter().map(|(key, _)| key.clone()).collect();
            let ids: Vec<i64> = crate::repo::TermRepo::new(&*conn)
                .find_by_lcs(&keys)?
                .into_iter()
                .map(|term| term.id)
                .collect();
            let snapshot = crate::services::families::snapshot_statuses(conn, &ids)?;
            crate::repo::HistoryRepo::new(&*conn).record("study_list_bulk", &snapshot)?;
            set_status_for_keys(conn, &entries, status)
        })
        .await?;
    }

    Ok(Redirect::to(&format!(
        "/study-list?book={book_id}&status={status_value}&min={min_value}&names={names_value}&limit={limit_value}&sort={}&dir={}",
        sort_spec.key(),
        sort_spec.dir_key(),
    ))
    .into_response())
}

fn parse_bulk_form(body: &[u8]) -> StudyBulkForm {
    let mut form = StudyBulkForm::default();
    for (key, value) in parse_form_pairs(body) {
        match key.as_str() {
            "book" => form.book = Some(value),
            "selected" => form.selected.push(value),
            "action" => form.action = Some(value),
            "status" => form.status = Some(value),
            "min" => form.min = Some(value),
            "names" => form.names = Some(value),
            "limit" => form.limit = Some(value),
            "sort" => form.sort = Some(value),
            "dir" => form.dir = Some(value),
            _ => {}
        }
    }
    form
}

fn analyze_status_options(selected: AnalyzeStatus, lang: Lang) -> Vec<AnalyzeOption> {
    [
        AnalyzeStatus::Unknown,
        AnalyzeStatus::Learning,
        AnalyzeStatus::Known,
        AnalyzeStatus::Ignored,
        AnalyzeStatus::All,
    ]
    .into_iter()
    .map(|status| {
        let label = match status {
            AnalyzeStatus::Unknown => Status::Unknown.label(lang),
            AnalyzeStatus::Learning => Status::Learning.label(lang),
            AnalyzeStatus::Known => Status::Known.label(lang),
            AnalyzeStatus::Ignored => Status::Ignored.label(lang),
            AnalyzeStatus::All => lang.pick("All", "Alle"),
        };
        AnalyzeOption {
            value: status.key().to_string(),
            label: label.to_string(),
            selected: status == selected,
        }
    })
    .collect()
}

/// Page sizes offered by the book-scope limit selector; 0 means "all".
fn parse_limit(raw: Option<&str>) -> usize {
    match raw.map(str::trim) {
        Some("250") => 250,
        Some("500") => 500,
        Some("all") => 0,
        _ => ANALYZE_LIMIT,
    }
}

fn limit_key(limit: usize) -> String {
    if limit == 0 {
        "all".to_string()
    } else {
        limit.to_string()
    }
}

fn limit_label(limit: usize, lang: Lang) -> String {
    if limit == 0 {
        lang.pick("All", "Alle").to_string()
    } else {
        limit.to_string()
    }
}

fn limit_options(selected: usize, lang: Lang) -> Vec<AnalyzeOption> {
    let mut options: Vec<AnalyzeOption> = [ANALYZE_LIMIT, 250, 500]
        .into_iter()
        .map(|value| AnalyzeOption {
            value: limit_key(value),
            label: value.to_string(),
            selected: value == selected,
        })
        .collect();
    options.push(AnalyzeOption {
        value: "all".to_string(),
        label: lang.pick("All", "Alle").to_string(),
        selected: selected == 0,
    });
    options
}

/// Direction a column header should link to: clicking the active column
/// toggles it, clicking another column starts from its natural direction.
fn next_dir(sort: AnalyzeSortSpec, column: AnalyzeSort) -> &'static str {
    if sort.column == column {
        if sort.descending {
            "asc"
        } else {
            "desc"
        }
    } else if column.default_descending() {
        "desc"
    } else {
        "asc"
    }
}

fn name_options(selected: NameFilter, lang: Lang) -> Vec<AnalyzeOption> {
    [
        (NameFilter::All, lang.pick("All", "Alle").to_string()),
        (
            NameFilter::Hide,
            lang.pick("Hide names", "Namen ausblenden").to_string(),
        ),
        (
            NameFilter::Only,
            lang.pick("Only names", "Nur Namen").to_string(),
        ),
    ]
    .into_iter()
    .map(|(value, label)| AnalyzeOption {
        value: value.key().to_string(),
        label,
        selected: value == selected,
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positive_params_default_and_clamp() {
        assert_eq!(parse_positive(None, 1), 1);
        assert_eq!(parse_positive(Some(""), 1), 1);
        assert_eq!(parse_positive(Some("0"), 1), 1);
        assert_eq!(parse_positive(Some("3"), 1), 3);
    }

    #[test]
    fn book_param_parses_only_positive_ids() {
        assert_eq!(parse_book_id(None), None);
        assert_eq!(parse_book_id(Some("")), None);
        assert_eq!(parse_book_id(Some("0")), None);
        assert_eq!(parse_book_id(Some("abc")), None);
        assert_eq!(parse_book_id(Some("7")), Some(7));
    }
}
