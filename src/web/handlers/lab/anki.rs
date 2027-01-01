//! Lab tool: Anki-friendly vocabulary export.

use askama::Template;
use axum::extract::{Query, State};
use axum::http::{header, HeaderValue};
use axum::response::{Html, IntoResponse, Response};
use serde::Deserialize;

use crate::i18n::Lang;
use crate::models::{Status, TermKind};
use crate::services::{anki_rows, export_anki_bytes, AnkiExportParams, AnkiFormat};
use crate::web::error::{render_with_lang as render, with_conn_lang, AppError};
use crate::web::forms::is_truthy;
use crate::web::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct AnkiQuery {
    pub kind: Option<String>,
    pub format: Option<String>,
    pub submitted: Option<String>,
    pub status_unknown: Option<String>,
    pub status_learning: Option<String>,
    pub status_known: Option<String>,
    pub status_ignored: Option<String>,
    pub only_with_meaning: Option<String>,
}

fn anki_params(query: &AnkiQuery) -> AnkiExportParams {
    let statuses = if query.submitted.is_some() {
        let mut selected = Vec::new();
        if is_truthy(query.status_unknown.as_deref().unwrap_or("")) {
            selected.push(Status::Unknown);
        }
        if is_truthy(query.status_learning.as_deref().unwrap_or("")) {
            selected.push(Status::Learning);
        }
        if is_truthy(query.status_known.as_deref().unwrap_or("")) {
            selected.push(Status::Known);
        }
        if is_truthy(query.status_ignored.as_deref().unwrap_or("")) {
            selected.push(Status::Ignored);
        }
        selected
    } else {
        vec![Status::Learning]
    };
    AnkiExportParams {
        kind: TermKind::parse(query.kind.as_deref(), TermKind::Base),
        statuses,
        only_with_meaning: query
            .only_with_meaning
            .as_deref()
            .is_some_and(|value| is_truthy(value) || value == "true"),
        format: AnkiFormat::parse(query.format.as_deref()),
    }
}

#[derive(Template)]
#[template(path = "lab_anki.html")]
struct LabAnkiTemplate {
    kind_value: String,
    format_value: String,
    status_unknown: bool,
    status_learning: bool,
    status_known: bool,
    status_ignored: bool,
    only_with_meaning: bool,
    lang: Lang,
    active_tool: String,
}

/// Shows the Anki export options page.
pub async fn anki_page(
    State(state): State<AppState>,
    Query(query): Query<AnkiQuery>,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let defaults = query.submitted.is_none();
    let checked = |field: &Option<String>, default_checked: bool| -> bool {
        if defaults {
            default_checked
        } else {
            is_truthy(field.as_deref().unwrap_or(""))
        }
    };
    render(
        LabAnkiTemplate {
            kind_value: TermKind::parse(query.kind.as_deref(), TermKind::Base)
                .key()
                .to_string(),
            format_value: AnkiFormat::parse(query.format.as_deref()).key().to_string(),
            status_unknown: checked(&query.status_unknown, false),
            status_learning: checked(&query.status_learning, true),
            status_known: checked(&query.status_known, false),
            status_ignored: checked(&query.status_ignored, false),
            only_with_meaning: query
                .only_with_meaning
                .as_deref()
                .is_some_and(|value| is_truthy(value) || value == "true"),
            lang,
            active_tool: "anki".to_string(),
        },
        lang,
    )
    .await
}

/// Downloads the Anki TSV/CSV file.
pub async fn anki_download(
    State(state): State<AppState>,
    Query(query): Query<AnkiQuery>,
) -> Result<Response, AppError> {
    let lang = state.lang();
    let params = anki_params(&query);
    let format = params.format;
    let params_for_query = params.clone();
    let bytes = with_conn_lang(&state, lang, move |conn| {
        let rows = anki_rows(conn, &params_for_query)?;
        export_anki_bytes(&rows, params_for_query.format)
    })
    .await?;
    let filename = format!("wordbytes-anki.{}", format.extension());
    let mut response = bytes.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(format.content_type()),
    );
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
            .unwrap_or(HeaderValue::from_static("attachment")),
    );
    Ok(response)
}
