//! JSON API for the WordBytes YouTube companion extension.
//!
//! The extension cannot read the local database, so it talks to these
//! routes through its service worker. Everything here reuses the same
//! services as the web UI (`build_player_cues`, `build_panel`,
//! `quick_lookup`); only the HTML/HTMX rendering is replaced by DTOs.
//! Access is restricted to extension origins carrying the
//! `X-WordBytes-Ext: 1` header (see [`ext_cors`]).

use anyhow::anyhow;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderValue, Method, Request, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::{Form, Json};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::i18n::Lang;
use crate::models::{Status, Term, TermUpdate};
use crate::repo::TermRepo;
use crate::services::dictionary;
use crate::services::panel::{
    build_panel, panel_view, BaseHint, CompoundPartView, PanelTarget, SeparableHintView,
    TermPanelView,
};
use crate::services::subtitles::SubtitleCue;
use crate::services::{build_player_cues, quick_lookup, QuickLookupView, WordSpan};
use crate::text::{normalize_key, normalize_text};
use crate::web::error::{with_conn_lang, AppError};
use crate::web::forms::{parse_status, PanelContext};
use crate::web::handlers::reader_panel::{link_error_message, QuickStatusForm};
use crate::web::state::AppState;

/// Maximum cues accepted in one tokenize request (a long video is ~1-2k).
const MAX_CUES: usize = 5000;
/// Header the extension must send; forces a CORS preflight for web pages.
const EXT_HEADER: &str = "x-wordbytes-ext";

#[derive(Debug, Serialize)]
pub struct ExtSpan {
    pub text: String,
    pub is_word: bool,
    pub key: String,
    pub status_class: String,
    pub meaning: String,
    pub term_id: i64,
    pub has_meaning: bool,
    pub sentence: String,
    pub sentence_index: usize,
    pub ambiguous: bool,
    pub in_stretch_band: bool,
}

impl From<&WordSpan> for ExtSpan {
    fn from(span: &WordSpan) -> Self {
        Self {
            text: span.text.clone(),
            is_word: span.is_word,
            key: span.key.clone(),
            status_class: span.status_class.clone(),
            meaning: span.meaning.clone(),
            term_id: span.term_id,
            has_meaning: span.has_meaning,
            sentence: span.sentence.clone(),
            sentence_index: span.sentence_index,
            ambiguous: span.ambiguous,
            in_stretch_band: span.in_stretch_band,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ExtCue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub lines: Vec<Vec<ExtSpan>>,
}

#[derive(Debug, Deserialize)]
pub struct ExtCueIn {
    pub start_ms: i64,
    pub end_ms: i64,
    #[serde(default)]
    pub lines: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct ExtTokenizeRequest {
    #[serde(default)]
    pub cues: Vec<ExtCueIn>,
}

#[derive(Debug, Serialize)]
pub struct ExtHint {
    pub text: String,
    pub meaning: String,
}

impl From<&BaseHint> for ExtHint {
    fn from(hint: &BaseHint) -> Self {
        Self { text: hint.text.clone(), meaning: hint.meaning.clone() }
    }
}

#[derive(Debug, Serialize)]
pub struct ExtCompoundPart {
    pub text: String,
    pub meaning: String,
    pub status_class: String,
    pub status_label: String,
    pub gender: String,
}

impl From<&CompoundPartView> for ExtCompoundPart {
    fn from(part: &CompoundPartView) -> Self {
        Self {
            text: part.text.clone(),
            meaning: part.meaning.clone(),
            status_class: part.status_class.clone(),
            status_label: part.status_label.clone(),
            gender: part.gender.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ExtSeparable {
    pub prefix: String,
    pub verb: String,
    pub combined: String,
    pub meaning: String,
    pub open_url: String,
}

impl From<&SeparableHintView> for ExtSeparable {
    fn from(hint: &SeparableHintView) -> Self {
        Self {
            prefix: hint.prefix.clone(),
            verb: hint.verb.clone(),
            combined: hint.combined.clone(),
            meaning: hint.meaning.clone(),
            open_url: hint.open_url.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ExtOption {
    pub value: i32,
    pub label: String,
    pub css_class: String,
    pub checked: bool,
}

#[derive(Debug, Serialize)]
pub struct ExtPosOption {
    pub value: String,
    pub label: String,
    pub selected: bool,
}

#[derive(Debug, Serialize)]
pub struct ExtPanel {
    pub id: i64,
    pub is_new: bool,
    pub text: String,
    pub key: String,
    pub meaning: String,
    pub example_sentence: String,
    pub pos: Option<String>,
    pub status: i32,
    pub status_class: String,
    pub status_label: String,
    pub frequency_rank: Option<i64>,
    pub article_label: String,
    pub parent: Option<ExtHint>,
    pub compound_parts: Vec<ExtCompoundPart>,
    pub separable: Option<ExtSeparable>,
    pub base_hint: Option<ExtHint>,
    pub lookup_url: String,
    pub translation_url: String,
    pub sentence: String,
    pub statuses: Vec<ExtOption>,
    pub pos_options: Vec<ExtPosOption>,
}

impl From<&TermPanelView> for ExtPanel {
    fn from(panel: &TermPanelView) -> Self {
        let term: &Term = &panel.term;
        Self {
            id: term.id,
            is_new: panel.is_new,
            text: term.text.clone(),
            key: term.text_lc.clone(),
            meaning: term.meaning.clone(),
            example_sentence: term.example_sentence.clone(),
            pos: term.pos.clone(),
            status: term.status.as_i32(),
            status_class: term.status.css_class().to_string(),
            status_label: term.status.label(panel_lang()).to_string(),
            frequency_rank: panel.frequency_rank_display,
            article_label: panel.article_label.clone(),
            parent: panel.parent.as_ref().map(|parent| ExtHint {
                text: parent.text.clone(),
                meaning: parent.meaning.clone(),
            }),
            compound_parts: panel
                .compound_hint
                .as_ref()
                .map(|parts| parts.iter().map(ExtCompoundPart::from).collect())
                .unwrap_or_default(),
            separable: panel.separable_hint.as_ref().map(ExtSeparable::from),
            base_hint: panel.base_hint.as_ref().map(ExtHint::from),
            lookup_url: panel.lookup_url.clone(),
            translation_url: panel.translation_url.clone(),
            sentence: panel.sentence.clone(),
            statuses: panel
                .statuses
                .iter()
                .map(|option| ExtOption {
                    value: option.value,
                    label: option.label.clone(),
                    css_class: option.css_class.clone(),
                    checked: option.checked,
                })
                .collect(),
            pos_options: panel
                .pos_options
                .iter()
                .map(|option| ExtPosOption {
                    value: option.value.clone(),
                    label: option.label.clone(),
                    selected: option.selected,
                })
                .collect(),
        }
    }
}

/// The panel view does not carry the language; status labels in the DTO are
/// built by the handlers (see `ext_panel`) — this fallback is only used for
/// the English label and is overwritten there.
fn panel_lang() -> Lang {
    Lang::En
}

#[derive(Debug, Serialize)]
pub struct ExtQuickLookup {
    pub key: String,
    pub text: String,
    pub exists: bool,
    pub status_class: String,
    pub status_label: String,
    pub article_label: String,
    pub frequency_rank: Option<i64>,
    pub meaning: String,
    pub base_word: Option<String>,
    pub compound_parts: Vec<ExtCompoundPart>,
    pub separable: Option<ExtSeparable>,
    pub base_hint: Option<ExtHint>,
    pub lookup_url: String,
}

impl From<&QuickLookupView> for ExtQuickLookup {
    fn from(lookup: &QuickLookupView) -> Self {
        Self {
            key: lookup.key.clone(),
            text: lookup.text.clone(),
            exists: lookup.exists,
            status_class: lookup.status_class.clone(),
            status_label: lookup.status_label.clone(),
            article_label: lookup.article_label.clone(),
            frequency_rank: lookup.frequency_rank,
            meaning: lookup.meaning.clone(),
            base_word: lookup.base_word.clone(),
            compound_parts: lookup
                .compound_parts
                .as_ref()
                .map(|parts| parts.iter().map(ExtCompoundPart::from).collect())
                .unwrap_or_default(),
            separable: lookup.separable.as_ref().map(ExtSeparable::from),
            base_hint: lookup.base_hint.as_ref().map(ExtHint::from),
            lookup_url: lookup.lookup_url.clone(),
        }
    }
}

fn tokenize_with_conn(conn: &Connection, cues: Vec<ExtCueIn>) -> anyhow::Result<Vec<ExtCue>> {
    let cues: Vec<SubtitleCue> = cues
        .into_iter()
        .filter(|cue| cue.end_ms > cue.start_ms)
        .map(|cue| SubtitleCue {
            start_ms: cue.start_ms,
            end_ms: cue.end_ms,
            lines: cue
                .lines
                .iter()
                .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|line| !line.is_empty())
                .collect(),
        })
        .filter(|cue| !cue.lines.is_empty())
        .collect();
    let views = build_player_cues(conn, &cues)?;
    Ok(views
        .iter()
        .map(|cue| ExtCue {
            start_ms: cue.start_ms,
            end_ms: cue.end_ms,
            lines: cue
                .lines
                .iter()
                .map(|line| line.iter().map(ExtSpan::from).collect())
                .collect(),
        })
        .collect())
}

/// Tokenizes a full caption track (one batch per video/track) into
/// interactive word spans with current vocabulary statuses.
pub async fn tokenize(
    State(state): State<AppState>,
    Json(request): Json<ExtTokenizeRequest>,
) -> Result<Json<Vec<ExtCue>>, AppError> {
    let lang = state.lang();
    if request.cues.len() > MAX_CUES {
        return Err(AppError::bad_request(
            lang,
            lang.pick("Too many subtitle cues.", "Zu viele Untertitelzeilen."),
        ));
    }
    let cues = request.cues;
    let result =
        with_conn_lang(&state, lang, move |conn| tokenize_with_conn(conn, cues)).await?;
    Ok(Json(result))
}

#[derive(Debug, Deserialize)]
pub struct ExtPanelQuery {
    pub key: String,
    #[serde(default)]
    pub text: String,
    #[serde(default, flatten)]
    pub panel_context: PanelContext,
}

fn ext_panel_from(state: &AppState, mut panel: TermPanelView, lang: Lang) -> ExtPanel {
    panel.lookup_url = dictionary::lookup_url(&state.dictionary_template(), &panel.term.text);
    let mut dto = ExtPanel::from(&panel);
    dto.status_label = panel.term.status.label(lang).to_string();
    dto
}

/// Panel data for one clicked word (existing entry or a new-word draft).
pub async fn panel(
    State(state): State<AppState>,
    Query(query): Query<ExtPanelQuery>,
) -> Result<Json<ExtPanel>, AppError> {
    let lang = state.lang();
    let key = normalize_key(&query.key);
    if key.is_empty() {
        return Err(AppError::bad_request(lang, lang.pick("Missing word.", "Wort fehlt.")));
    }
    let text = normalize_text(&query.text);
    let sentence = query.panel_context.sentence.trim().to_string();
    let sentence_index = query.panel_context.sentence_index;
    let panel = with_conn_lang(&state, lang, move |conn| {
        build_panel(
            conn,
            PanelTarget::Key(key),
            text,
            lang,
            &sentence,
            sentence_index,
            "player",
            None,
        )
    })
    .await?;
    let Some(panel) = panel else {
        return Err(AppError::not_found(
            lang,
            lang.pick("Vocabulary entry was not found.", "Vokabel wurde nicht gefunden."),
        ));
    };
    Ok(Json(ext_panel_from(&state, panel, lang)))
}

/// Read-only hover lookup for one word.
pub async fn quick_lookup_ext(
    State(state): State<AppState>,
    Query(query): Query<ExtPanelQuery>,
) -> Result<Json<ExtQuickLookup>, AppError> {
    let lang = state.lang();
    let key = normalize_key(&query.key);
    if key.is_empty() {
        return Err(AppError::bad_request(lang, lang.pick("Missing word.", "Wort fehlt.")));
    }
    let text = normalize_text(&query.text);
    let sentence = query.panel_context.sentence.trim().to_string();
    let sentence_index = query.panel_context.sentence_index;
    let mut lookup = with_conn_lang(&state, lang, move |conn| {
        quick_lookup(conn, &key, &text, lang, &sentence, sentence_index, None)
    })
    .await?;
    lookup.lookup_url = dictionary::lookup_url(&state.dictionary_template(), &lookup.text);
    Ok(Json(ExtQuickLookup::from(&lookup)))
}

#[derive(Debug, Deserialize)]
pub struct ExtNewTerm {
    pub text: String,
    pub key: String,
    #[serde(default)]
    pub meaning: String,
    #[serde(default)]
    pub example_sentence: String,
    #[serde(default)]
    pub pos: Option<String>,
    #[serde(default)]
    pub status: i32,
    #[serde(default)]
    pub parent: String,
    #[serde(default, flatten)]
    pub panel_context: PanelContext,
}

/// Creates a vocabulary entry from the extension panel; returns the panel.
pub async fn create_term_ext(
    State(state): State<AppState>,
    Json(form): Json<ExtNewTerm>,
) -> Result<Json<ExtPanel>, AppError> {
    let lang = state.lang();
    let key = normalize_key(&form.key);
    if key.is_empty() {
        return Err(AppError::bad_request(lang, lang.pick("Missing word.", "Wort fehlt.")));
    }
    let display = if form.text.trim().is_empty() {
        normalize_text(&form.key)
    } else {
        normalize_text(&form.text)
    };
    let meaning = form.meaning.trim().to_string();
    let mut status = parse_status(form.status);
    if status == Status::Unknown && !meaning.is_empty() {
        status = Status::Learning;
    }
    let example = form.example_sentence.trim().to_string();
    let parent = form.parent.trim().to_string();
    let pos_key = crate::repo::terms::normalize_pos_key(form.pos.as_deref().unwrap_or(""));
    let sentence = form.panel_context.sentence.clone();
    let sentence_index = form.panel_context.sentence_index;
    let panel = with_conn_lang(&state, lang, move |conn| {
        let repo = TermRepo::new(conn);
        repo.upsert_seed_pos(&display, &pos_key, &meaning, &example, None, status, &[])?;
        let created = repo
            .find_by_lc_pos_or_default(&key, &pos_key)?
            .ok_or_else(|| anyhow!("word {key} was not created"))?;
        let parent_error = if parent.is_empty() {
            String::new()
        } else {
            match crate::services::families::link_manual(conn, created.id, &parent) {
                Ok(_) => String::new(),
                Err(error) => link_error_message(lang, error),
            }
        };
        if let Err(error) = crate::services::families::auto_link(conn, created.id) {
            tracing::warn!("auto lemma link failed: {error:#}");
        }
        crate::services::library_stats::mark_family_dirty(conn, created.id, true, true)?;
        let term = repo
            .find_by_lc_pos_or_default(&key, &pos_key)?
            .ok_or_else(|| anyhow!("word {key} disappeared"))?;
        panel_view(conn, term, lang, parent_error, "player", None, &sentence, sentence_index)
    })
    .await?;
    Ok(Json(ext_panel_from(&state, panel, lang)))
}

#[derive(Debug, Deserialize)]
pub struct ExtTermUpdate {
    #[serde(default)]
    pub meaning: String,
    #[serde(default)]
    pub example_sentence: String,
    #[serde(default)]
    pub pos: Option<String>,
    #[serde(default)]
    pub status: i32,
    #[serde(default, flatten)]
    pub panel_context: PanelContext,
}

/// Saves meaning/example/status of an existing entry; returns the panel.
/// Word text and frequency rank are not editable from the extension.
pub async fn update_term_ext(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(form): Json<ExtTermUpdate>,
) -> Result<Json<ExtPanel>, AppError> {
    let lang = state.lang();
    let sentence = form.panel_context.sentence.clone();
    let sentence_index = form.panel_context.sentence_index;
    let panel = with_conn_lang(&state, lang, move |conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let repo = TermRepo::new(&tx);
        let Some(existing) = repo.find_by_ids(&[id])?.into_iter().next() else {
            return Ok(None);
        };
        let existing_pos = existing.pos.clone().unwrap_or_default();
        let target_pos = match form.pos.as_deref() {
            Some(raw) => crate::repo::terms::normalize_pos_key(raw),
            None => crate::repo::terms::normalize_pos_key(&existing_pos),
        };
        if target_pos != existing_pos {
            repo.set_pos(id, &target_pos)?;
        }
        let meaning = form.meaning.trim().to_string();
        let mut status = parse_status(form.status);
        if existing.status == Status::Unknown && status == Status::Unknown && !meaning.is_empty() {
            status = Status::Learning;
        }
        if status != existing.status {
            let snapshot = crate::services::families::snapshot_statuses(&tx, &[id])?;
            crate::repo::HistoryRepo::new(&tx).record("ext_update_term", &snapshot)?;
        }
        let example_sentence = form.example_sentence.trim().to_string();
        repo.update(
            id,
            &TermUpdate {
                meaning: meaning.clone(),
                example_sentence: example_sentence.clone(),
                frequency_rank: existing.frequency_rank,
                status,
            },
        )?;
        crate::services::families::set_family_texts(&tx, id, &meaning, &example_sentence)?;
        crate::services::families::set_status(&tx, id, status)?;
        crate::services::library_stats::mark_family_dirty(&tx, id, true, true)?;
        let term = repo
            .find_by_ids(&[id])?
            .into_iter()
            .next()
            .ok_or_else(|| anyhow!("word {id} disappeared"))?;
        let panel = panel_view(
            &tx,
            term,
            lang,
            String::new(),
            "player",
            None,
            &sentence,
            sentence_index,
        )?;
        tx.commit()?;
        Ok(Some(panel))
    })
    .await?;
    let Some(panel) = panel else {
        return Err(AppError::not_found(
            lang,
            lang.pick("Vocabulary entry was not found.", "Vokabel wurde nicht gefunden."),
        ));
    };
    Ok(Json(ext_panel_from(&state, panel, lang)))
}

#[derive(Debug, Deserialize)]
pub struct ExtQuickStatus {
    pub key: String,
    #[serde(default)]
    pub text: String,
    pub status: i32,
}

/// Quick status change without the panel; reuses the reader handler logic.
pub async fn quick_status_ext(
    State(state): State<AppState>,
    Json(form): Json<ExtQuickStatus>,
) -> Result<Json<crate::web::handlers::reader_panel::QuickStatusResponse>, AppError> {
    crate::web::handlers::reader_panel::quick_status(
        State(state),
        Form(QuickStatusForm { key: form.key, text: form.text, status: form.status }),
    )
    .await
}

fn allowed_origin(origin: &str) -> bool {
    origin.starts_with("chrome-extension://") || origin.starts_with("moz-extension://")
}

/// CORS/guard layer for `/api/ext/*` only: extension origins plus the
/// `X-WordBytes-Ext: 1` header. Requests without an `Origin` (curl, tests)
/// still need the header.
pub async fn ext_cors(req: Request<Body>, next: Next) -> Response {
    let origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let origin_ok = origin.as_deref().is_none_or(allowed_origin);
    if *req.method() == Method::OPTIONS {
        if !origin_ok {
            return StatusCode::FORBIDDEN.into_response();
        }
        let mut response = StatusCode::NO_CONTENT.into_response();
        let headers = response.headers_mut();
        if let Some(origin) = &origin {
            if let Ok(value) = HeaderValue::from_str(origin) {
                headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
            }
        }
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST, OPTIONS"),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("content-type, x-wordbytes-ext"),
        );
        headers.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
        headers.insert(header::VARY, HeaderValue::from_static("Origin"));
        return response;
    }
    let has_ext_header = req
        .headers()
        .get(EXT_HEADER)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim() == "1");
    if !origin_ok || !has_ext_header {
        return (StatusCode::FORBIDDEN, "Forbidden").into_response();
    }
    let mut response = next.run(req).await;
    if let Some(origin) = &origin {
        let headers = response.headers_mut();
        if let Ok(value) = HeaderValue::from_str(origin) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
        }
        headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_extension_origins_are_allowed() {
        assert!(allowed_origin("chrome-extension://abcdefghijklmnopabcdefghijklmnop"));
        assert!(allowed_origin("moz-extension://1234-abcd"));
        assert!(!allowed_origin("https://www.youtube.com"));
        assert!(!allowed_origin("http://localhost:8787"));
        assert!(!allowed_origin(""));
    }

    #[test]
    fn tokenize_maps_cues_to_spans_with_statuses() {
        let (_dir, pool) = crate::db::test_pool();
        let conn = pool.get().unwrap();
        TermRepo::new(&conn)
            .upsert_seed("Haus", "house", "", Some(10), Status::Known, &[])
            .unwrap();
        let cues = tokenize_with_conn(
            &conn,
            vec![ExtCueIn {
                start_ms: 1000,
                end_ms: 3000,
                lines: vec!["Das Haus ist groß.".to_string()],
            }],
        )
        .unwrap();
        assert_eq!(cues.len(), 1);
        let haus = cues[0].lines[0]
            .iter()
            .find(|span| span.key == "haus")
            .unwrap();
        assert_eq!(haus.status_class, "status-known");
        assert_eq!(haus.meaning, "house");
        assert_eq!(haus.sentence, "Das Haus ist groß.");
    }

    #[test]
    fn tokenize_drops_empty_and_backwards_cues() {
        let (_dir, pool) = crate::db::test_pool();
        let conn = pool.get().unwrap();
        let cues = tokenize_with_conn(
            &conn,
            vec![
                ExtCueIn { start_ms: 3000, end_ms: 1000, lines: vec!["Rückwärts".into()] },
                ExtCueIn { start_ms: 0, end_ms: 1000, lines: vec!["  ".into()] },
                ExtCueIn { start_ms: 0, end_ms: 1000, lines: vec!["Gut".into()] },
            ],
        )
        .unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].lines[0][0].text, "Gut");
    }
}
