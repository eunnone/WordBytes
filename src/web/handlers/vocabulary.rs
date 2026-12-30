//! Handler for the vocabulary list: search, filters, sorting, pages,
//! bulk status, and manual creation.

use std::collections::HashMap;

use askama::Template;
use axum::extract::{Query, RawForm, State};
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use serde::Deserialize;

use crate::i18n::Lang;
use crate::models::{Pos, Status, Term, TermKind, TermQuery, TermSort};
use crate::repo::stats::format_count;
use crate::repo::{TermRepo, UpsertOutcome};
use crate::services::dictionary;
use crate::web::error::{render_with_lang as render, with_conn_lang, AppError};
use crate::web::forms::{is_truthy, parse_bulk_form, parse_frequency_rank, BulkStatusForm};
use crate::web::state::AppState;
use crate::web::views::{NewTermTemplate, VocabularyResultsTemplate, VocabularyTemplate};
use crate::web::vocabulary_view::{sort_key, VocabularyLinkInput, VocabularyLinks};

use super::article_for_gender;

const PAGE_SIZE: i64 = 100;

/// Query parameters of the vocabulary list.
#[derive(Debug, Deserialize)]
pub struct VocabularyParams {
    pub q: Option<String>,
    pub status: Option<String>,
    pub pos: Option<String>,
    pub sort: Option<String>,
    pub dir: Option<String>,
    pub kind: Option<String>,
    pub base: Option<String>,
    pub page: Option<String>,
    pub per_page: Option<String>,
    pub cleaned: Option<String>,
}

fn parse_page_size(raw: Option<&str>) -> i64 {
    match raw.map(str::trim) {
        Some("25") => 25,
        Some("50") => 50,
        Some("100") => 100,
        _ => PAGE_SIZE,
    }
}

/// Form for manually creating a vocabulary entry.
#[derive(Debug, Deserialize)]
pub struct NewTermForm {
    pub text: String,
    #[serde(default)]
    pub meaning: String,
    #[serde(default)]
    pub example_sentence: String,
    pub frequency_rank: Option<String>,
    #[serde(default)]
    pub parent: String,
    #[serde(default)]
    pub pos: Option<String>,
    pub status: i32,
}

/// A selection option in the search/filter form.
#[derive(Debug, Clone)]
pub(crate) struct FilterChoice {
    pub value: String,
    pub label: String,
    pub selected: bool,
}

/// A status option for bulk changes and the creation form.
#[derive(Debug, Clone)]
pub(crate) struct StatusChoice {
    pub value: i32,
    pub label: String,
    pub selected: bool,
}

/// A table row of the vocabulary list.
#[derive(Debug, Clone)]
pub(crate) struct VocabularyRow {
    pub id: i64,
    pub key: String,
    pub text: String,
    pub meaning: String,
    pub meaning_inherited: bool,
    pub meaning_missing: bool,
    pub lookup_url: String,
    pub status_label: String,
    pub status_class: String,
    pub pos_label: String,
    pub article_label: String,
    pub article_class: String,
    pub frequency_rank: Option<i64>,
    pub has_example: bool,
    pub parent_id: Option<i64>,
    pub parent_text: String,
    pub forms_count: i64,
    pub forms_url: String,
}

/// Shows the filtered, sorted, and paginated vocabulary list.
pub async fn vocabulary(
    State(state): State<AppState>,
    Query(params): Query<VocabularyParams>,
    headers: HeaderMap,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let q = params.q.unwrap_or_default().trim().to_string();
    let status = parse_status_filter(params.status.as_deref());
    let pos = parse_pos_filter(params.pos.as_deref());
    let sort = parse_sort(params.sort.as_deref());
    let descending = parse_descending(sort, params.dir.as_deref());
    let kind = TermKind::parse(params.kind.as_deref(), TermKind::Base);
    let kind_value = kind.key().to_string();
    let base = params
        .base
        .map(|base| base.trim().to_string())
        .filter(|base| !base.is_empty());
    let base_value = base.clone().unwrap_or_default();
    let page = parse_page(params.page.as_deref());
    let per_page = parse_page_size(params.per_page.as_deref());
    let per_page_value = per_page.to_string();
    let cleaned_count = params
        .cleaned
        .as_deref()
        .and_then(|value| value.trim().parse::<i64>().ok())
        .filter(|value| *value >= 0);
    let cleaned_message = cleaned_count.map(|count| match (lang, count == 1) {
        (Lang::En, true) => format!("{count} untouched unknown word removed."),
        (Lang::En, false) => format!("{count} untouched unknown words removed."),
        (Lang::De, true) => format!("{count} unberührtes unbekanntes Wort entfernt."),
        (Lang::De, false) => format!("{count} unberührte unbekannte Wörter entfernt."),
    });

    let status_value = status_filter_key(status).to_string();
    let pos_value = pos.map(Pos::key).unwrap_or_default().to_string();
    let sort_value = sort_key(sort).to_string();
    let dir_value = if descending { "desc" } else { "asc" };
    let query = TermQuery {
        search: if q.is_empty() { None } else { Some(q.clone()) },
        status,
        pos,
        sort,
        descending,
        kind,
        base: base.clone(),
        page,
        per_page,
    };

    let (terms, total, page, total_pages, cleanup_count, parents, form_counts, genders) =
        with_conn_lang(&state, lang, move |conn| {
            let repo = TermRepo::new(conn);
            let total = repo.count(&query)?;
            let total_pages = ((total + per_page - 1) / per_page).max(1);
            let mut query = query;
            // A page past the end is clamped to the last page so that existing
            // matches do not appear empty.
            query.page = query.page.min(total_pages);
            let page = query.page;
            let terms = repo.list(&query)?;
            let cleanup_count = repo.count_untouched_unknowns()?;
            let parent_ids: Vec<i64> = terms.iter().filter_map(|term| term.parent_id).collect();
            let parents: HashMap<i64, Term> = repo
                .find_by_ids(&parent_ids)?
                .into_iter()
                .map(|parent| (parent.id, parent))
                .collect();
            let base_ids: Vec<i64> = terms
                .iter()
                .filter(|term| term.parent_id.is_none())
                .map(|term| term.id)
                .collect();
            let form_counts = repo.form_counts(&base_ids)?;
            let mut gender_ids: Vec<i64> = terms.iter().map(|term| term.id).collect();
            gender_ids.extend(parent_ids.iter().copied());
            let genders: HashMap<i64, String> = repo
                .attributes_for_ids(&gender_ids)?
                .into_iter()
                .filter_map(|(id, attributes)| {
                    attributes
                        .into_iter()
                        .find(|(key, _)| key == "gender")
                        .map(|(_, value)| (id, value))
                })
                .collect();
            Ok((
                terms,
                total,
                page,
                total_pages,
                cleanup_count,
                parents,
                form_counts,
                genders,
            ))
        })
        .await?;

    let dictionary_template = state.dictionary_template();
    let rows = terms
        .into_iter()
        .map(|term| {
            let mut row = row_from_term(term, lang, &parents, &form_counts, &genders);
            row.lookup_url = dictionary::lookup_url(&dictionary_template, &row.text);
            row
        })
        .collect();
    let status_choices = status_choices(None, lang);
    let links = VocabularyLinks::build(&VocabularyLinkInput {
        q: &q,
        status_value: &status_value,
        pos_value: &pos_value,
        sort_value: &sort_value,
        dir_value,
        kind_value: &kind_value,
        base_value: &base_value,
        per_page_value: &per_page_value,
        page,
        sort,
        descending,
    });
    let range_start = if total == 0 {
        0
    } else {
        (page - 1) * per_page + 1
    };
    let range_end = (page * per_page).min(total);
    let has_prev = page > 1;
    let has_next = page < total_pages;
    let is_htmx = headers.contains_key("hx-request");

    let results = VocabularyResultsTemplate {
        q: q.clone(),
        status_value: status_value.clone(),
        pos_value: pos_value.clone(),
        sort_value: sort_value.clone(),
        status_choices,
        rows,
        total,
        page,
        total_pages,
        has_prev,
        has_next,
        prev_url: links.prev_url.clone(),
        next_url: links.next_url.clone(),
        range_start: format_count(range_start),
        range_end: format_count(range_end),
        total_display: format_count(total),
        per_page_value: per_page_value.clone(),
        sort_dir: dir_value.to_string(),
        word_sort_url: links.word_sort_url.clone(),
        pos_sort_url: links.pos_sort_url.clone(),
        meaning_sort_url: links.meaning_sort_url.clone(),
        status_sort_url: links.status_sort_url.clone(),
        frequency_sort_url: links.frequency_sort_url.clone(),
        export_url: links.export_url.clone(),
        cleanup_count,
        lang,
        kind_value: kind_value.clone(),
        all_url: links.all_url.clone(),
        base_url: links.base_url.clone(),
        form_url: links.form_url.clone(),
        base_value: base_value.clone(),
        is_oob: is_htmx,
    };

    if is_htmx {
        return render(results, lang).await;
    }

    let results_html = results
        .render()
        .map_err(|error| AppError::Internal(lang, anyhow::Error::new(error)))?;
    let status_options = status_filter_options(&status_value, lang);
    let pos_options = pos_filter_options(&pos_value, lang);

    render(
        VocabularyTemplate {
            q,
            kind_value,
            base_value,
            per_page_value,
            all_url: links.all_url,
            base_url: links.base_url,
            form_url: links.form_url,
            export_url: links.export_url,
            status_options,
            pos_options,
            cleaned_message,
            results_html,
            lang,
            shortcuts: state.shortcuts(),
        },
        lang,
    )
    .await
}

/// Shows the form for manually creating a vocabulary entry.
pub async fn new_term_form(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    render(
        NewTermTemplate::new("", "", "", "", "", "", Status::Unknown, None, lang),
        lang,
    )
    .await
}

/// Removes untouched unknown vocabulary and reports the count.
pub async fn cleanup_unknown_terms(State(state): State<AppState>) -> Result<Redirect, AppError> {
    let lang = state.lang();
    let removed = with_conn_lang(&state, lang, move |conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let removed = TermRepo::new(&tx).delete_untouched_unknowns()?;
        if removed > 0 {
            crate::services::library_stats::mark_all_texts_dirty(&tx, true, true)?;
        }
        tx.commit()?;
        Ok(removed)
    })
    .await?;
    Ok(Redirect::to(&format!("/vocabulary?cleaned={removed}")))
}

/// Creates a vocabulary entry manually and returns to the list.
pub async fn create_term(
    State(state): State<AppState>,
    Form(form): Form<NewTermForm>,
) -> Result<Response, AppError> {
    let lang = state.lang();
    let text = form.text.trim().to_string();
    let meaning = form.meaning.trim().to_string();
    let sentence = form.example_sentence.trim().to_string();
    let rank = parse_frequency_rank(form.frequency_rank.as_deref());
    let pos_key = form
        .pos
        .as_deref()
        .and_then(|raw| {
            Pos::from_key(raw)
                .or_else(|| Pos::from_attribute(raw))
                .or_else(|| Pos::from_tag(raw))
        })
        .map(|pos| pos.key().to_string())
        .unwrap_or_default();

    let Some(status) = Status::from_i32(form.status) else {
        let view = NewTermTemplate {
            text: form.text,
            meaning: form.meaning,
            example_sentence: form.example_sentence,
            frequency_rank: form.frequency_rank.unwrap_or_default(),
            parent: form.parent.clone(),
            pos_options: pos_choices(&pos_key, lang),
            status_choices: status_choices(Some(Status::Unknown), lang),
            has_error: true,
            error: lang
                .pick(
                    "Invalid status. Allowed values are 0 to 3.",
                    "Ungültiger Status. Erlaubt sind 0 bis 3.",
                )
                .to_string(),
            lang,
        };
        return Ok(render(view, lang).await?.into_response());
    };

    if text.is_empty() {
        let view = NewTermTemplate {
            text: form.text,
            meaning: form.meaning,
            example_sentence: form.example_sentence,
            frequency_rank: form.frequency_rank.unwrap_or_default(),
            parent: form.parent.clone(),
            pos_options: pos_choices(&pos_key, lang),
            status_choices: status_choices(Some(status), lang),
            has_error: true,
            error: lang
                .pick("Please enter a word.", "Bitte ein Wort eingeben.")
                .to_string(),
            lang,
        };
        return Ok(render(view, lang).await?.into_response());
    }

    let parent = form.parent.trim().to_string();
    let saved = (
        text.clone(),
        meaning.clone(),
        sentence.clone(),
        form.frequency_rank.clone().unwrap_or_default(),
        form.parent.clone(),
        pos_key.clone(),
    );
    let link_error = with_conn_lang(&state, lang, move |conn| {
        let repo = TermRepo::new(conn);
        // The POS is part of the identity: a noun and a verb with the same
        // spelling become two rows instead of overwriting each other.
        let outcome =
            repo.upsert_seed_pos(&text, &pos_key, &meaning, &sentence, rank, status, &[])?;
        // `upsert_seed_pos` keeps the old status for existing vocabulary entries;
        // for manual creation, the deliberately chosen selection should win.
        if matches!(outcome, UpsertOutcome::Updated) {
            if let Some(term) = repo.find_by_lc_pos_or_default(&text, &pos_key)? {
                crate::services::families::set_status(conn, term.id, status)?;
            }
        } else if parent.is_empty() {
            if let Some(term) = repo.find_by_lc_pos_or_default(&text, &pos_key)? {
                if let Err(error) = crate::services::families::auto_link(conn, term.id) {
                    tracing::warn!("Automatische Lemma-Verknüpfung fehlgeschlagen: {error:#}");
                }
            }
        }
        // Optional base word: link as its form (creating it if missing). The
        // family inherits the highest status and the base's texts win, as
        // in the reader panel.
        let mut error = None;
        if !parent.is_empty() {
            if let Some(term) = repo.find_by_lc_pos_or_default(&text, &pos_key)? {
                if let Err(link_err) =
                    crate::services::families::link_manual(conn, term.id, &parent)
                {
                    error = Some(crate::web::handlers::reader::link_error_message(
                        lang, link_err,
                    ));
                }
            }
        }
        if let Some(term) = repo.find_by_lc_pos_or_default(&text, &pos_key)? {
            crate::services::library_stats::mark_family_dirty(conn, term.id, true, true)?;
        }
        Ok(error)
    })
    .await?;

    if let Some(error) = link_error {
        let view = NewTermTemplate {
            text: saved.0,
            meaning: saved.1,
            example_sentence: saved.2,
            frequency_rank: saved.3,
            parent: saved.4,
            pos_options: pos_choices(&saved.5, lang),
            status_choices: status_choices(Some(status), lang),
            has_error: true,
            error,
            lang,
        };
        return Ok(render(view, lang).await?.into_response());
    }

    Ok(Redirect::to("/vocabulary").into_response())
}

/// Changes the status of selected vocabulary entries or all filtered
/// vocabulary entries.
///
/// The body is deliberately parsed manually: `serde_urlencoded` cannot map
/// repeated fields such as `term_ids=1&term_ids=2` into a `Vec`.
pub async fn bulk_status(
    State(state): State<AppState>,
    RawForm(body): RawForm,
) -> Result<Redirect, AppError> {
    let lang = state.lang();
    let form = parse_bulk_form(&body);
    let status = form.status.and_then(Status::from_i32).ok_or_else(|| {
        AppError::bad_request(
            lang,
            lang.pick(
                "Invalid status. Allowed values are 0 to 3.",
                "Ungültiger Status. Erlaubt sind 0 bis 3.",
            ),
        )
    })?;
    let apply_to_all = form.all.as_deref().is_some_and(is_truthy);
    let redirect_url = bulk_redirect_url(&form);

    let all_query = TermQuery {
        search: form
            .q
            .as_deref()
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(str::to_string),
        status: parse_status_filter(form.filter_status.as_deref()),
        pos: parse_pos_filter(form.filter_pos.as_deref()),
        sort: parse_sort(form.sort.as_deref()),
        descending: parse_descending(parse_sort(form.sort.as_deref()), form.dir.as_deref()),
        kind: TermKind::parse(form.kind.as_deref(), TermKind::Base),
        base: form
            .base
            .as_deref()
            .map(str::trim)
            .filter(|base| !base.is_empty())
            .map(str::to_string),
        page: 1,
        per_page: PAGE_SIZE,
    };
    with_conn_lang(&state, lang, move |conn| {
        let ids = if apply_to_all {
            TermRepo::new(conn).list_ids(&all_query)?
        } else {
            form.term_ids
        };
        if !ids.is_empty() {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let snapshot = crate::services::families::snapshot_statuses(&tx, &ids)?;
            crate::repo::HistoryRepo::new(&tx).record("bulk_status", &snapshot)?;
            crate::services::families::set_status_for_ids(&tx, &ids, status)?;
            tx.commit()?;
        }
        Ok(())
    })
    .await?;

    Ok(Redirect::to(&redirect_url))
}

impl NewTermTemplate {
    #[allow(clippy::too_many_arguments)]
    fn new(
        text: &str,
        meaning: &str,
        sentence: &str,
        frequency_rank: &str,
        parent: &str,
        pos: &str,
        status: Status,
        error: Option<&str>,
        lang: Lang,
    ) -> Self {
        Self {
            text: text.to_string(),
            meaning: meaning.to_string(),
            example_sentence: sentence.to_string(),
            frequency_rank: frequency_rank.to_string(),
            parent: parent.to_string(),
            pos_options: pos_choices(pos, lang),
            status_choices: status_choices(Some(status), lang),
            has_error: error.is_some(),
            error: error.unwrap_or_default().to_string(),
            lang,
        }
    }
}

fn row_from_term(
    term: Term,
    lang: Lang,
    parents: &HashMap<i64, Term>,
    form_counts: &HashMap<i64, i64>,
    genders: &HashMap<i64, String>,
) -> VocabularyRow {
    let parent = term.parent_id.and_then(|id| parents.get(&id));
    let enrichment = crate::services::row_view::enrich_term(&term, parent, None);
    let pos = term.pos.as_deref().and_then(Pos::from_key);
    let gender = genders
        .get(&term.id)
        .or_else(|| term.parent_id.and_then(|parent_id| genders.get(&parent_id)));
    let show_article = matches!(pos, Some(Pos::Noun)) || (pos.is_none() && gender.is_some());
    let (article_label, article_class) = if show_article {
        article_for_gender(gender.map(String::as_str)).unwrap_or(("–", ""))
    } else {
        ("–", "")
    };
    VocabularyRow {
        id: term.id,
        key: term.text_lc.clone(),
        text: term.text,
        meaning: enrichment.meaning,
        meaning_inherited: enrichment.meaning_inherited,
        meaning_missing: enrichment.meaning_missing,
        lookup_url: String::new(),
        status_label: term.status.label(lang).to_string(),
        status_class: term.status.css_class().to_string(),
        pos_label: pos
            .map(|pos| pos.label(lang).to_string())
            .unwrap_or_else(|| "–".to_string()),
        article_label: article_label.to_string(),
        article_class: article_class.to_string(),
        // Forms display their base word's rank; only bases carry their own.
        frequency_rank: enrichment.frequency_rank,
        has_example: enrichment.has_example,
        parent_id: term.parent_id,
        parent_text: enrichment.base_word,
        forms_count: form_counts.get(&term.id).copied().unwrap_or(0),
        forms_url: format!(
            "/vocabulary?kind=form&base={}",
            urlencoding::encode(&term.text_lc)
        ),
    }
}

/// Reads the status filter from the English query value.
pub(crate) fn parse_status_filter(raw: Option<&str>) -> Option<Status> {
    raw.and_then(Status::from_key)
}

/// Reads the part-of-speech filter from the canonical query value.
pub(crate) fn parse_pos_filter(raw: Option<&str>) -> Option<Pos> {
    raw.and_then(Pos::from_key)
}

/// Canonical English query value for a status filter.
fn status_filter_key(status: Option<Status>) -> &'static str {
    status.map(Status::key).unwrap_or("")
}

/// Reads the sort order; unknown values yield frequency sorting.
pub(crate) fn parse_sort(raw: Option<&str>) -> TermSort {
    match raw.map(str::trim) {
        Some("alphabetical") => TermSort::Alphabetical,
        Some("recent") => TermSort::RecentlyUpdated,
        Some("status") => TermSort::Status,
        Some("pos") => TermSort::PartOfSpeech,
        Some("meaning") => TermSort::Meaning,
        _ => TermSort::Frequency,
    }
}

/// Direction of a sort: explicit `dir=asc|desc` wins, otherwise the
/// column's natural direction applies (everything ascending except the
/// legacy recently-updated order).
pub(crate) fn parse_descending(sort: TermSort, raw: Option<&str>) -> bool {
    match raw.map(str::trim) {
        Some("desc") => true,
        Some("asc") => false,
        _ => matches!(sort, TermSort::RecentlyUpdated),
    }
}

/// Reads the page number leniently; invalid values yield page 1.
fn parse_page(raw: Option<&str>) -> i64 {
    raw.and_then(|value| value.trim().parse::<i64>().ok())
        .unwrap_or(1)
        .max(1)
}

/// Builds the redirect URL of a bulk action from the current filter.
fn bulk_redirect_url(form: &BulkStatusForm) -> String {
    let mut params = Vec::new();
    if let Some(q) = form.q.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
        params.push(format!("q={}", urlencoding::encode(q)));
    }
    if let Some(status) = form
        .filter_status
        .as_deref()
        .map(str::trim)
        .filter(|status| !status.is_empty())
    {
        params.push(format!("status={}", urlencoding::encode(status)));
    }
    if let Some(pos) = form
        .filter_pos
        .as_deref()
        .map(str::trim)
        .filter(|pos| !pos.is_empty())
    {
        params.push(format!("pos={}", urlencoding::encode(pos)));
    }
    if let Some(sort) = form
        .sort
        .as_deref()
        .map(str::trim)
        .filter(|sort| !sort.is_empty())
    {
        params.push(format!("sort={}", urlencoding::encode(sort)));
    }
    if let Some(dir) = form
        .dir
        .as_deref()
        .map(str::trim)
        .filter(|dir| !dir.is_empty())
    {
        params.push(format!("dir={}", urlencoding::encode(dir)));
    }
    if let Some(kind) = form
        .kind
        .as_deref()
        .map(str::trim)
        .filter(|kind| !kind.is_empty())
    {
        params.push(format!("kind={}", urlencoding::encode(kind)));
    }
    if let Some(base) = form
        .base
        .as_deref()
        .map(str::trim)
        .filter(|base| !base.is_empty())
    {
        params.push(format!("base={}", urlencoding::encode(base)));
    }
    let page = parse_page(form.page.as_deref());
    if page > 1 {
        params.push(format!("page={page}"));
    }

    if params.is_empty() {
        "/vocabulary".to_string()
    } else {
        format!("/vocabulary?{}", params.join("&"))
    }
}

fn status_filter_options(selected_key: &str, lang: Lang) -> Vec<FilterChoice> {
    let mut options = vec![FilterChoice {
        value: String::new(),
        label: lang.pick("All", "Alle").to_string(),
        selected: selected_key.is_empty(),
    }];
    for status in Status::all() {
        let key = status_filter_key(Some(status));
        options.push(FilterChoice {
            value: key.to_string(),
            label: status.label(lang).to_string(),
            selected: key == selected_key,
        });
    }
    options
}

fn pos_filter_options(selected_key: &str, lang: Lang) -> Vec<FilterChoice> {
    let mut options = vec![FilterChoice {
        value: String::new(),
        label: lang.pick("All", "Alle").to_string(),
        selected: selected_key.is_empty(),
    }];
    for pos in Pos::ALL {
        options.push(FilterChoice {
            value: pos.key().to_string(),
            label: pos.label(lang).to_string(),
            selected: pos.key() == selected_key,
        });
    }
    options
}

/// POS choices for the manual creation form: unknown first, then every
/// canonical part of speech. Used to create a separate sense of a
/// homograph such as Essen (noun) next to essen (verb).
fn pos_choices(selected_key: &str, lang: Lang) -> Vec<FilterChoice> {
    let mut options = vec![FilterChoice {
        value: String::new(),
        label: lang.pick("Unknown", "Unbekannt").to_string(),
        selected: selected_key.is_empty(),
    }];
    for pos in Pos::ALL {
        options.push(FilterChoice {
            value: pos.key().to_string(),
            label: pos.label(lang).to_string(),
            selected: pos.key() == selected_key,
        });
    }
    options
}

fn status_choices(current: Option<Status>, lang: Lang) -> Vec<StatusChoice> {
    Status::all()
        .into_iter()
        .map(|status| StatusChoice {
            value: status.as_i32(),
            label: status.label(lang).to_string(),
            selected: current == Some(status),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::vocabulary_view::next_dir;

    #[test]
    fn filters_and_sorts_parse_with_defaults() {
        assert_eq!(parse_status_filter(Some("known")), Some(Status::Known));
        assert_eq!(parse_status_filter(Some("unknown")), Some(Status::Unknown));
        assert_eq!(parse_status_filter(Some("bogus")), None);
        assert_eq!(parse_sort(Some("alphabetical")), TermSort::Alphabetical);
        assert_eq!(parse_sort(Some("recent")), TermSort::RecentlyUpdated);
        assert_eq!(parse_sort(Some("bogus")), TermSort::Frequency);
        assert_eq!(parse_sort(Some("status")), TermSort::Status);
        assert_eq!(parse_sort(Some("pos")), TermSort::PartOfSpeech);
        assert_eq!(parse_sort(Some("meaning")), TermSort::Meaning);
        assert!(!parse_descending(TermSort::Frequency, None));
        assert!(parse_descending(TermSort::Alphabetical, Some("desc")));
        assert!(!parse_descending(TermSort::Status, Some("asc")));
        assert!(parse_descending(TermSort::RecentlyUpdated, None));
        assert_eq!(
            next_dir(TermSort::Frequency, false, TermSort::Frequency),
            "desc"
        );
        assert_eq!(
            next_dir(TermSort::Frequency, false, TermSort::Alphabetical),
            "asc"
        );
        assert_eq!(parse_sort(None), TermSort::Frequency);
    }

    #[test]
    fn page_parsing_is_lenient() {
        assert_eq!(parse_page(Some("3")), 3);
        assert_eq!(parse_page(Some("abc")), 1);
        assert_eq!(parse_page(Some("")), 1);
        assert_eq!(parse_page(Some("0")), 1);
        assert_eq!(parse_page(Some("-4")), 1);
        assert_eq!(parse_page(None), 1);
    }

    #[test]
    fn bulk_redirect_keeps_filters_and_page() {
        let form = parse_bulk_form(
            b"term_ids=1&status=2&q=Gr%C3%BCn&filter_status=unknown&sort=alphabetical&page=2",
        );
        assert_eq!(
            bulk_redirect_url(&form),
            "/vocabulary?q=Gr%C3%BCn&status=unknown&sort=alphabetical&page=2"
        );
        let empty = parse_bulk_form(b"term_ids=1&status=2");
        assert_eq!(bulk_redirect_url(&empty), "/vocabulary");
    }

    #[test]
    fn bulk_form_collects_repeated_ids_and_decodes_values() {
        let form = parse_bulk_form(b"term_ids=1&term_ids=2&status=2&all=1&q=Gr%C3%BCn+Haus");
        assert_eq!(form.term_ids, vec![1, 2]);
        assert_eq!(form.status, Some(2));
        assert!(form.all.as_deref().is_some_and(is_truthy));
        assert_eq!(form.q.as_deref(), Some("Grün Haus"));
    }

    #[test]
    fn bulk_form_keeps_missing_or_invalid_status_none() {
        assert_eq!(parse_bulk_form(b"term_ids=1").status, None);
        assert_eq!(parse_bulk_form(b"term_ids=1&status=abc").status, None);
        assert_eq!(parse_bulk_form(b"term_ids=1&status=").status, None);
        assert_eq!(parse_bulk_form(b"status=0").status, Some(0));
    }

    #[test]
    fn form_row_inherits_base_example_marker() {
        let (_d, pool) = crate::db::test_pool();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed(
            "Haus",
            "house",
            "Das Haus ist groß.",
            Some(10),
            Status::Known,
            &[],
        )
        .unwrap();
        repo.upsert_seed("Häuser", "", "", None, Status::Unknown, &[])
            .unwrap();
        let base = repo.find_by_lc("haus").unwrap().unwrap();
        let form = repo.find_by_lc("häuser").unwrap().unwrap();
        crate::services::families::link_parent(
            &conn,
            form.id,
            base.id,
            crate::models::ParentSource::Manual,
        )
        .unwrap();
        let base = repo.find_by_lc("haus").unwrap().unwrap();
        let form = repo.find_by_lc("häuser").unwrap().unwrap();
        let parents = HashMap::from([(base.id, base)]);
        let row = row_from_term(
            form,
            Lang::De,
            &parents,
            &HashMap::new(),
            &HashMap::new(),
        );
        assert!(row.meaning_inherited);
        assert_eq!(row.meaning, "house");
        assert!(
            row.has_example,
            "a form must show the example marker inherited from its base"
        );
    }

    #[test]
    fn meaning_preview_truncates_after_the_limit() {
        assert_eq!(
            crate::services::row_view::truncate_chars("kurz", 80),
            "kurz"
        );
        let long = "a".repeat(100);
        let preview = crate::services::row_view::truncate_chars(&long, 80);
        assert_eq!(preview.chars().count(), 81);
        assert!(preview.ends_with('…'));
    }
}
