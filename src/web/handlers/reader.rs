//! Handler for the reader, the vocabulary panel, and marking as read.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Json;
use serde::{Deserialize, Serialize};

use crate::i18n::Lang;
use crate::models::Status;
use crate::repo::TextRepo;
use crate::services::load_reader_page;
use crate::web::error::{render_with_lang as render, with_conn_lang, AppError};
use crate::web::state::AppState;
use crate::web::views::{ReaderPageSectionTemplate, ReaderTemplate};

pub use crate::web::handlers::page_edit::{edit_page_form, mark_page_read, save_page_edit};
pub(crate) use crate::web::handlers::reader_panel::link_error_message;
pub use crate::web::handlers::reader_panel::{
    base_suggestions, compound_hint, create_term, delete_term, detach_term_parent, quick_lookup,
    quick_status, set_term_parent, term_panel, term_panel_by_key, update_status, update_term,
};

/// Query flags of the reader page.
#[derive(Debug, Default, Deserialize)]
pub struct ReaderParams {
    /// `?peek=1`: open the page without recording reading progress or stats.
    pub peek: Option<String>,
    pub preview: Option<String>,
    pub no_progress: Option<String>,
    /// Optional source marker (e.g. `review`).
    pub from: Option<String>,
    /// `?heading=1`: a continuous-scroll fragment should include its chapter
    /// heading even when it is not the chapter's first page (used when a
    /// previously loaded page is restored).
    pub heading: Option<String>,
}

impl ReaderParams {
    fn truthy(value: &Option<String>) -> bool {
        value.as_deref().is_some_and(|raw| {
            crate::web::forms::is_truthy(raw) || crate::web::forms::checkbox_checked(raw)
        })
    }

    /// True when this page view must not count as reading progress.
    pub fn is_peek(&self) -> bool {
        Self::truthy(&self.peek)
            || Self::truthy(&self.preview)
            || Self::truthy(&self.no_progress)
            || self
                .from
                .as_deref()
                .is_some_and(|value| matches!(value.trim(), "review" | "sentences" | "anki"))
    }

    fn show_heading(&self) -> bool {
        Self::truthy(&self.heading)
    }
}

/// Redirects to the last read page of a text.
pub async fn open_text(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Redirect, AppError> {
    let lang = state.lang();
    let record = with_conn_lang(&state, lang, move |conn| Ok(TextRepo::new(conn).get(id)?)).await?;
    let Some(record) = record else {
        return Err(AppError::not_found(
            lang,
            match lang {
                Lang::En => format!("Text {id} was not found."),
                Lang::De => format!("Text {id} wurde nicht gefunden."),
            },
        ));
    };
    Ok(Redirect::to(&format!(
        "/texts/{}/pages/{}",
        record.id, record.current_page
    )))
}

/// Shows a page as a word-by-word reader.
pub async fn reader_page(
    State(state): State<AppState>,
    Path((id, page_number)): Path<(i64, i64)>,
    Query(params): Query<ReaderParams>,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let peek = params.is_peek();
    let page = with_conn_lang(&state, lang, move |conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let page = load_reader_page(&tx, id, page_number)?;
        if let Some(page) = &page {
            if !peek {
                let now =
                    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
                // Moving forward past the previously current page completes
                // it if its accumulated dwell passes the threshold. Jumps
                // only ever evaluate the page that was actually left.
                let previous = page.current_page;
                if page_number > previous && previous >= 1 {
                    crate::services::complete_page_if_due(&tx, id, previous, &now)?;
                }
                TextRepo::new(&tx).touch_read(id, page_number, &now)?;
            }
        }
        tx.commit()?;
        Ok(page)
    })
    .await?;
    let Some(page) = page else {
        return Err(AppError::not_found(
            lang,
            match lang {
                Lang::En => format!("Page {page_number} of text {id} was not found."),
                Lang::De => format!("Seite {page_number} von Text {id} wurde nicht gefunden."),
            },
        ));
    };

    let links = reader_page_links(&page, peek);
    let show_chapter_heading = page.chapter.is_some();
    render(
        ReaderTemplate {
            page,
            prev_url: links.prev_url,
            has_prev: links.has_prev,
            next_url: links.next_url,
            has_next: links.has_next,
            prev_chapter_url: links.prev_chapter_url,
            has_prev_chapter: links.has_prev_chapter,
            next_chapter_url: links.next_chapter_url,
            has_next_chapter: links.has_next_chapter,
            show_chapter_heading,
            include_footer: true,
            show_page_nav: true,
            peek,
            lang,
            shortcuts: state.shortcuts(),
            hover_meaning: state.hover_meaning(),
        },
        lang,
    )
    .await
}

struct ReaderPageLinks {
    prev_url: String,
    has_prev: bool,
    next_url: String,
    has_next: bool,
    prev_chapter_url: String,
    has_prev_chapter: bool,
    next_chapter_url: String,
    has_next_chapter: bool,
}

fn reader_page_links(page: &crate::services::ReaderPage, peek: bool) -> ReaderPageLinks {
    let suffix = if peek { "?peek=1" } else { "" };
    let prev_url = page
        .prev_page
        .map(|number| format!("/texts/{}/pages/{number}{suffix}", page.text_id))
        .unwrap_or_default();
    let next_url = page
        .next_page
        .map(|number| format!("/texts/{}/pages/{number}{suffix}", page.text_id))
        .unwrap_or_default();
    let prev_chapter_url = page
        .prev_chapter_page
        .map(|number| format!("/texts/{}/pages/{number}{suffix}", page.text_id))
        .unwrap_or_default();
    let next_chapter_url = page
        .next_chapter_page
        .map(|number| format!("/texts/{}/pages/{number}{suffix}", page.text_id))
        .unwrap_or_default();
    ReaderPageLinks {
        prev_url,
        has_prev: page.prev_page.is_some(),
        next_url,
        has_next: page.next_page.is_some(),
        prev_chapter_url,
        has_prev_chapter: page.prev_chapter_page.is_some(),
        next_chapter_url,
        has_next_chapter: page.next_chapter_page.is_some(),
    }
}

/// Side-effect-free HTML fragment for one page, used by continuous reading.
pub async fn reader_page_fragment(
    State(state): State<AppState>,
    Path((id, page_number)): Path<(i64, i64)>,
    Query(params): Query<ReaderParams>,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let peek = params.is_peek();
    let heading_requested = params.show_heading();
    let page = with_conn_lang(&state, lang, move |conn| {
        Ok(load_reader_page(conn, id, page_number)?)
    })
    .await?;
    let Some(page) = page else {
        return Err(AppError::not_found(
            lang,
            match lang {
                Lang::En => format!("Page {page_number} of text {id} was not found."),
                Lang::De => format!("Seite {page_number} von Text {id} wurde nicht gefunden."),
            },
        ));
    };
    let links = reader_page_links(&page, peek);
    let show_chapter_heading =
        heading_requested || page.chapter_start == Some(page.page_number);
    render(
        ReaderPageSectionTemplate {
            include_footer: page.next_page.is_none(),
            page,
            prev_url: links.prev_url,
            has_prev: links.has_prev,
            next_url: links.next_url,
            has_next: links.has_next,
            prev_chapter_url: links.prev_chapter_url,
            has_prev_chapter: links.has_prev_chapter,
            next_chapter_url: links.next_chapter_url,
            has_next_chapter: links.has_next_chapter,
            show_chapter_heading,
            show_page_nav: false,
            lang,
            hover_meaning: state.hover_meaning(),
        },
        lang,
    )
    .await
}

/// Records that a page became the reader's active page in continuous mode.
/// Prefetched fragments stay side-effect-free until this is called.
pub async fn visit_reader_page(
    State(state): State<AppState>,
    Path((id, page_number)): Path<(i64, i64)>,
) -> Result<StatusCode, AppError> {
    let lang = state.lang();
    let visited = with_conn_lang(&state, lang, move |conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if TextRepo::new(&tx).get_page(id, page_number)?.is_none() {
            return Ok(false);
        }
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let previous = TextRepo::new(&tx)
            .get(id)?
            .map(|record| record.current_page)
            .unwrap_or(0);
        if page_number > previous && previous >= 1 {
            crate::services::complete_page_if_due(&tx, id, previous, &now)?;
        }
        TextRepo::new(&tx).touch_read(id, page_number, &now)?;
        tx.commit()?;
        Ok(true)
    })
    .await?;
    if !visited {
        return Err(AppError::not_found(
            lang,
            match lang {
                Lang::En => format!("Page {page_number} of text {id} was not found."),
                Lang::De => format!("Seite {page_number} von Text {id} wurde nicht gefunden."),
            },
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// One restored family member in the JSON undo response.
#[derive(Debug, Serialize)]
pub struct UndoTermResponse {
    pub id: i64,
    pub key: String,
    pub status: &'static str,
    pub status_value: i32,
    pub label: String,
    pub ignored: bool,
    pub was_ignored: bool,
}

/// Response for a fetch-based undo (Ctrl+Z / toast in the reader).
#[derive(Debug, Serialize)]
pub struct UndoResponse {
    pub undone: bool,
    pub terms: Vec<UndoTermResponse>,
}

/// Only same-origin absolute paths are accepted as post-undo redirect targets.
fn is_local_referer(value: &str) -> bool {
    value.starts_with('/') && !value.starts_with("//")
}

/// Undoes the most recent recorded status change. A fetch asking for JSON
/// (`Accept: application/json`, used by Ctrl+Z and the undo toast) gets the
/// restored family members so the reader can repaint in place; anything
/// else keeps the form behaviour of redirecting back to the referring page.
pub async fn undo_status_change(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> Result<Response, AppError> {
    let lang = state.lang();
    let wants_json = headers
        .get(axum::http::header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("application/json"));
    if wants_json {
        let restored = with_conn_lang(&state, lang, |conn| {
            crate::services::families::undo_last_status_change_detailed(conn)
        })
        .await?;
        let undone = !restored.is_empty();
        let terms = restored
            .into_iter()
            .map(|term| UndoTermResponse {
                id: term.id,
                key: term.key,
                status: term.status.css_class(),
                status_value: term.status.as_i32(),
                label: term.status.label(lang).to_string(),
                ignored: term.status == Status::Ignored,
                was_ignored: term.was_status == Status::Ignored,
            })
            .collect();
        return Ok(Json(UndoResponse { undone, terms }).into_response());
    }
    with_conn_lang(&state, lang, |conn| {
        crate::services::families::undo_last_status_change(conn)
    })
    .await?;
    let target = headers
        .get(axum::http::header::REFERER)
        .and_then(|value| value.to_str().ok())
        .filter(|value| is_local_referer(value))
        .unwrap_or("/");
    Ok(Redirect::to(target).into_response())
}

#[cfg(test)]
mod tests {
    use super::is_local_referer;
    use crate::web::forms::{checkbox_checked, parse_frequency_rank};

    #[test]
    fn empty_frequency_rank_is_none() {
        assert_eq!(parse_frequency_rank(None), None);
        assert_eq!(parse_frequency_rank(Some("")), None);
        assert_eq!(parse_frequency_rank(Some("   ")), None);
        assert_eq!(parse_frequency_rank(Some("42")), Some(42));
        assert_eq!(parse_frequency_rank(Some("keine Zahl")), None);
    }

    #[test]
    fn frequency_rank_bands_follow_the_documented_thresholds() {
        assert_eq!(crate::domain::frequency_rank_class(1), "rank-500");
        assert_eq!(crate::domain::frequency_rank_class(500), "rank-500");
        assert_eq!(crate::domain::frequency_rank_class(501), "rank-2000");
        assert_eq!(crate::domain::frequency_rank_class(2_000), "rank-2000");
        assert_eq!(crate::domain::frequency_rank_class(2_001), "rank-5000");
        assert_eq!(crate::domain::frequency_rank_class(5_000), "rank-5000");
        assert_eq!(crate::domain::frequency_rank_class(5_001), "rank-10000");
        assert_eq!(crate::domain::frequency_rank_class(10_000), "rank-10000");
        assert_eq!(crate::domain::frequency_rank_class(10_001), "rank-20000");
        assert_eq!(crate::domain::frequency_rank_class(20_000), "rank-20000");
        assert_eq!(crate::domain::frequency_rank_class(20_001), "rank-rare");
    }

    #[test]
    fn referer_redirect_rejects_protocol_relative_urls() {
        assert!(is_local_referer("/vocabulary?kind=base"));
        assert!(is_local_referer("/texts/1/pages/2"));
        assert!(!is_local_referer("//evil.example/path"));
        assert!(!is_local_referer("https://evil.example/"));
        assert!(!is_local_referer(""));
    }

    #[test]
    fn checkbox_values_are_parsed_conservatively() {
        assert!(checkbox_checked("true"));
        assert!(checkbox_checked("on"));
        assert!(checkbox_checked("1"));
        assert!(!checkbox_checked(""));
        assert!(!checkbox_checked("false"));
        assert!(!checkbox_checked("off"));
    }
}
