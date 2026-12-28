//! Handlers for page editing and marking a page as read.

use axum::extract::{Form, Path, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde::Deserialize;

use crate::i18n::Lang;
use crate::repo::{TermRepo, TextRepo};
use crate::services::mark_page_read as mark_page_read_db;
use crate::web::error::{render_with_lang as render, with_conn_lang, AppError};
use crate::web::forms::checkbox_checked;
use crate::web::state::AppState;
use crate::web::views::PageEditTemplate;

/// Form for marking a page as read.
#[derive(Debug, Deserialize)]
pub struct MarkReadForm {
    pub set_unknowns_known: Option<String>,
}

/// Form for saving an edited page.
#[derive(Debug, Deserialize)]
pub struct PageEditForm {
    pub content: String,
}

/// Shows the page editor for paste/txt texts (EPUB texts stay read-only
/// because their page boundaries come from the book structure).
pub async fn edit_page_form(
    State(state): State<AppState>,
    Path((id, page_number)): Path<(i64, i64)>,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let loaded = with_conn_lang(&state, lang, move |conn| {
        let repo = TextRepo::new(conn);
        let record = repo.get(id)?;
        let page = match &record {
            Some(_) => repo.get_page(id, page_number)?,
            None => None,
        };
        Ok((record, page))
    })
    .await?;
    let (record, page) = loaded;
    let Some(record) = record else {
        return Err(AppError::not_found(
            lang,
            match lang {
                Lang::En => format!("Text {id} was not found."),
                Lang::De => format!("Text {id} wurde nicht gefunden."),
            },
        ));
    };
    if record.source == "epub" {
        return Err(AppError::bad_request(
            lang,
            match lang {
                Lang::En => "EPUB texts cannot be edited page by page.".to_string(),
                Lang::De => "EPUB-Texte können nicht seitenweise bearbeitet werden.".to_string(),
            },
        ));
    }
    let Some(page) = page else {
        return Err(AppError::not_found(
            lang,
            match lang {
                Lang::En => format!("Page {page_number} of text {id} was not found."),
                Lang::De => format!("Seite {page_number} von Text {id} wurde nicht gefunden."),
            },
        ));
    };
    render(
        PageEditTemplate {
            text_id: id,
            title: record.title,
            page_number,
            page_count: record.page_count,
            content: page.content,
            lang,
        },
        lang,
    )
    .await
}

/// Saves an edited page of a paste/txt text and returns to the reader.
pub async fn save_page_edit(
    State(state): State<AppState>,
    Path((id, page_number)): Path<(i64, i64)>,
    Form(form): Form<PageEditForm>,
) -> Result<Response, AppError> {
    let lang = state.lang();
    if form.content.trim().is_empty() {
        return Err(AppError::bad_request(
            lang,
            match lang {
                Lang::En => "Page content must not be empty.".to_string(),
                Lang::De => "Der Seiteninhalt darf nicht leer sein.".to_string(),
            },
        ));
    }
    let content = form.content;
    let updated = with_conn_lang(&state, lang, move |conn| {
        let repo = TextRepo::new(conn);
        let Some(record) = repo.get(id)? else {
            return Ok(None);
        };
        if record.source == "epub" {
            return Ok(Some(None));
        }
        Ok(Some(crate::services::update_page_text(
            conn,
            id,
            page_number,
            &content,
        )?))
    })
    .await?;
    let Some(updated) = updated else {
        return Err(AppError::not_found(
            lang,
            match lang {
                Lang::En => format!("Text {id} was not found."),
                Lang::De => format!("Text {id} wurde nicht gefunden."),
            },
        ));
    };
    if updated.is_none() {
        // Either an EPUB text (read-only) or a missing page.
        let source = with_conn_lang(&state, lang, move |conn| {
            Ok(TextRepo::new(conn).get(id)?.map(|record| record.source))
        })
        .await?;
        if source.as_deref() == Some("epub") {
            return Err(AppError::bad_request(
                lang,
                match lang {
                    Lang::En => "EPUB texts cannot be edited page by page.".to_string(),
                    Lang::De => {
                        "EPUB-Texte können nicht seitenweise bearbeitet werden.".to_string()
                    }
                },
            ));
        }
        return Err(AppError::not_found(
            lang,
            match lang {
                Lang::En => format!("Page {page_number} of text {id} was not found."),
                Lang::De => format!("Seite {page_number} von Text {id} wurde nicht gefunden."),
            },
        ));
    }
    Ok(Redirect::to(&format!("/texts/{id}/pages/{page_number}")).into_response())
}

/// Marks a page as read and redirects to the next page.
pub async fn mark_page_read(
    State(state): State<AppState>,
    Path((id, page_number)): Path<(i64, i64)>,
    Form(form): Form<MarkReadForm>,
) -> Result<Redirect, AppError> {
    let lang = state.lang();
    let set_unknowns_known = form
        .set_unknowns_known
        .as_deref()
        .is_some_and(checkbox_checked);

    let next_page = with_conn_lang(&state, lang, move |conn| {
        if set_unknowns_known {
            if let Some(page) = TextRepo::new(&*conn).get_page(id, page_number)? {
                let keys = crate::text::segment_keys(&page.content);
                let ids: Vec<i64> = TermRepo::new(&*conn)
                    .find_by_lcs(&keys)?
                    .into_iter()
                    .map(|term| term.id)
                    .collect();
                if !ids.is_empty() {
                    let snapshot = crate::services::families::snapshot_statuses(conn, &ids)?;
                    crate::repo::HistoryRepo::new(&*conn).record("mark_page_known", &snapshot)?;
                }
            }
        }
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        mark_page_read_db(conn, id, page_number, &now, set_unknowns_known)
    })
    .await?;

    let Some(next_page) = next_page else {
        return Err(AppError::not_found(
            lang,
            match lang {
                Lang::En => format!("Page {page_number} of text {id} was not found."),
                Lang::De => format!("Seite {page_number} von Text {id} wurde nicht gefunden."),
            },
        ));
    };
    Ok(Redirect::to(&format!("/texts/{id}/pages/{next_page}")))
}
