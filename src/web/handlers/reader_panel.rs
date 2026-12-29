//! Handlers for the vocabulary term panel and its quick status actions.

use anyhow::anyhow;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::{Form, Json};
use serde::{Deserialize, Serialize};

use crate::i18n::Lang;
use crate::models::{Pos, Status, TermUpdate};
use crate::repo::TermRepo;
use crate::services::dictionary;
use crate::services::{PanelTarget, TermPanelView};
use crate::text::{normalize_key, normalize_text};
use crate::web::error::{render_with_lang as render, with_conn_lang, AppError};
use crate::web::forms::{parse_frequency_rank, parse_status};
use crate::web::state::AppState;
use crate::web::views::{CompoundHoverTemplate, QuickLookupTemplate, TermPanelTemplate};

/// Form for updating an existing vocabulary entry.
#[derive(Debug, Deserialize)]
pub struct TermForm {
    #[serde(default)]
    pub text: Option<String>,
    pub meaning: String,
    pub example_sentence: String,
    pub frequency_rank: Option<String>,
    #[serde(default)]
    pub pos: Option<String>,
    pub status: i32,
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub text_id: Option<i64>,
    #[serde(default)]
    pub sentence: String,
    #[serde(default)]
    pub sentence_index: Option<usize>,
}

/// Form for creating a vocabulary entry from the reader.
#[derive(Debug, Deserialize)]
pub struct NewTermForm {
    pub text: String,
    pub key: String,
    pub meaning: String,
    pub example_sentence: String,
    pub frequency_rank: Option<String>,
    #[serde(default)]
    pub pos: Option<String>,
    pub status: i32,
    #[serde(default)]
    pub parent: String,
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub text_id: Option<i64>,
    #[serde(default)]
    pub sentence: String,
    #[serde(default)]
    pub sentence_index: Option<usize>,
}

/// Form for a status change via keyboard shortcut without the panel.
#[derive(Debug, Deserialize)]
pub struct QuickStatusForm {
    pub key: String,
    pub text: String,
    pub status: i32,
}

/// Form for a direct status update without rebuilding the whole panel.
#[derive(Debug, Deserialize)]
pub struct StatusForm {
    pub status: i32,
}

/// Form for the manual base word link.
#[derive(Debug, Deserialize)]
pub struct ParentForm {
    pub parent: String,
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub text_id: Option<i64>,
    #[serde(default)]
    pub sentence: String,
    #[serde(default)]
    pub sentence_index: Option<usize>,
}

/// Hidden context for forms that only need to preserve the panel mode.
#[derive(Debug, Deserialize)]
pub struct PanelContextForm {
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub text_id: Option<i64>,
    #[serde(default)]
    pub sentence: String,
    #[serde(default)]
    pub sentence_index: Option<usize>,
}

/// Response for the status change via keyboard shortcut.
#[derive(Debug, Serialize)]
pub struct QuickStatusResponse {
    pub id: i64,
    pub key: String,
    pub status: &'static str,
    pub status_value: i32,
    pub label: String,
    pub ignored: bool,
    pub was_ignored: bool,
}

/// Query parameters for the panel of a not-yet-known word.
#[derive(Debug, Deserialize)]
pub struct TermPanelQuery {
    pub key: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub sentence: String,
    #[serde(default)]
    pub sentence_index: Option<usize>,
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub text_id: Option<i64>,
}

/// Query parameters for the quick-lookup popup (hovered reader word).
#[derive(Debug, Deserialize)]
pub struct QuickLookupQuery {
    pub key: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub sentence: String,
    #[serde(default)]
    pub sentence_index: Option<usize>,
    #[serde(default)]
    pub text_id: Option<i64>,
}

/// Query parameters for the plain-hover compound hint.
#[derive(Debug, Deserialize)]
pub struct CompoundHintQuery {
    pub key: String,
    #[serde(default)]
    pub text: String,
}

/// Query parameters for base-word autocomplete.
#[derive(Debug, Deserialize)]
pub struct BaseSuggestionQuery {
    #[serde(default)]
    pub q: String,
}

/// One base-word suggestion for the reader/vocabulary parent input.
#[derive(Debug, Serialize)]
pub struct BaseSuggestion {
    pub text: String,
    pub meaning: String,
    pub pos_label: String,
    pub frequency_rank: Option<i64>,
}

const BASE_SUGGESTION_MIN_CHARS: usize = 2;
const BASE_SUGGESTION_LIMIT: usize = 3;
const BASE_SUGGESTION_MEANING_CHARS: usize = 80;

/// Query parameters for the panel of an existing vocabulary entry.
#[derive(Debug, Deserialize)]
pub struct PanelSentenceQuery {
    #[serde(default)]
    pub sentence: String,
    #[serde(default)]
    pub sentence_index: Option<usize>,
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub text_id: Option<i64>,
}

/// Shows the panel of an existing vocabulary entry.
pub async fn term_panel(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<PanelSentenceQuery>,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let sentence = query.sentence.trim().to_string();
    let sentence_index = query.sentence_index;
    let context = query.context;
    let text_id = query.text_id;
    let panel = with_conn_lang(&state, lang, move |conn| {
        crate::services::panel::build_panel(
            conn,
            PanelTarget::Id(id),
            String::new(),
            lang,
            &sentence,
            sentence_index,
            &context,
            text_id,
        )
    })
    .await?;
    let Some(panel) = panel else {
        return Err(AppError::not_found(
            lang,
            match lang {
                Lang::En => format!("Vocabulary entry {id} was not found."),
                Lang::De => format!("Vokabel {id} wurde nicht gefunden."),
            },
        ));
    };
    render(
        TermPanelTemplate {
            panel: attach_lookup_url(&state, panel),
            lang,
        },
        lang,
    )
    .await
}

/// Shows the creation panel for a word without a vocabulary row.
pub async fn term_panel_by_key(
    State(state): State<AppState>,
    Query(query): Query<TermPanelQuery>,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let key = normalize_key(&query.key);
    let text = normalize_text(&query.text);
    let sentence = query.sentence.trim().to_string();
    let sentence_index = query.sentence_index;
    let context = query.context;
    let text_id = query.text_id;
    let panel = with_conn_lang(&state, lang, move |conn| {
        crate::services::panel::build_panel(
            conn,
            PanelTarget::Key(key),
            text,
            lang,
            &sentence,
            sentence_index,
            &context,
            text_id,
        )
    })
    .await?;
    let Some(panel) = panel else {
        return Err(AppError::not_found(
            lang,
            lang.pick(
                "Vocabulary entry was not found.",
                "Vokabel wurde nicht gefunden.",
            ),
        ));
    };
    render(
        TermPanelTemplate {
            panel: attach_lookup_url(&state, panel),
            lang,
        },
        lang,
    )
    .await
}

/// Shows the read-only quick-lookup popup for a hovered word.
pub async fn quick_lookup(
    State(state): State<AppState>,
    Query(query): Query<QuickLookupQuery>,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let key = normalize_key(&query.key);
    if key.is_empty() {
        return Err(AppError::bad_request(
            lang,
            lang.pick("Missing word.", "Wort fehlt."),
        ));
    }
    let text = normalize_text(&query.text);
    let sentence = query.sentence.trim().to_string();
    let sentence_index = query.sentence_index;
    let text_id = query.text_id;
    let mut lookup = with_conn_lang(&state, lang, move |conn| {
        crate::services::quick_lookup(conn, &key, &text, lang, &sentence, sentence_index, text_id)
    })
    .await?;
    lookup.lookup_url = dictionary::lookup_url(&state.dictionary_template(), &lookup.text);
    render(QuickLookupTemplate { lookup, lang }, lang).await
}

/// Shows the compact compound-noun hint for a plainly hovered reader word.
/// Returns an empty 204 response when no stored-part split exists.
pub async fn compound_hint(
    State(state): State<AppState>,
    Query(query): Query<CompoundHintQuery>,
) -> Result<Response, AppError> {
    let lang = state.lang();
    let key = normalize_key(&query.key);
    if key.is_empty() {
        return Err(AppError::bad_request(
            lang,
            lang.pick("Missing word.", "Wort fehlt."),
        ));
    }
    let surface = normalize_text(&query.text);
    let parts = with_conn_lang(&state, lang, move |conn| {
        crate::services::compound_hover_hint(conn, &key, &surface, lang)
    })
    .await?;
    let Some(parts) = parts else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    Ok(render(CompoundHoverTemplate { parts }, lang)
        .await?
        .into_response())
}

/// Returns JSON suggestions of existing base words for a typed prefix.
/// The query is debounced by the client and answered from an indexed prefix
/// range; forms are not offered as base words.
pub async fn base_suggestions(
    State(state): State<AppState>,
    Query(query): Query<BaseSuggestionQuery>,
) -> Result<Json<Vec<BaseSuggestion>>, AppError> {
    let key = normalize_key(query.q.trim());
    if key.chars().count() < BASE_SUGGESTION_MIN_CHARS {
        return Ok(Json(Vec::new()));
    }
    let lang = state.lang();
    let terms = with_conn_lang(&state, lang, move |conn| {
        Ok(TermRepo::new(conn).suggest_base_words(&key, BASE_SUGGESTION_LIMIT)?)
    })
    .await?;
    let suggestions = terms
        .into_iter()
        .map(|term| BaseSuggestion {
            text: term.text,
            meaning: truncate_text(term.meaning.trim(), BASE_SUGGESTION_MEANING_CHARS),
            pos_label: term
                .pos
                .as_deref()
                .and_then(|raw| {
                    Pos::from_key(raw)
                        .or_else(|| Pos::from_attribute(raw))
                        .or_else(|| Pos::from_tag(raw))
                })
                .map(|pos| pos.label(lang).to_string())
                .unwrap_or_default(),
            frequency_rank: term.frequency_rank,
        })
        .collect();
    Ok(Json(suggestions))
}

fn truncate_text(value: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (index, character) in value.chars().enumerate() {
        if index >= max_chars {
            out.push('…');
            break;
        }
        out.push(character);
    }
    out
}

/// Deletes a vocabulary entry and returns an empty body so HTMX clears
/// the panel. Frequency ranks of other entries are not shifted.
pub async fn delete_term(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let deleted = with_conn_lang(&state, lang, move |conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if TermRepo::new(&tx).find_by_ids(&[id])?.is_empty() {
            return Ok(false);
        }
        crate::services::library_stats::mark_family_dirty(&tx, id, true, true)?;
        let deleted = TermRepo::new(&tx).delete(id)?;
        tx.commit()?;
        Ok(deleted)
    })
    .await?;
    if !deleted {
        return Err(AppError::not_found(
            lang,
            match lang {
                Lang::En => format!("Vocabulary entry {id} was not found."),
                Lang::De => format!("Vokabel {id} wurde nicht gefunden."),
            },
        ));
    }
    Ok(Html(String::new()))
}

/// Saves changes to a vocabulary entry and returns the panel again.
///
/// If the vocabulary entry was unknown, remains unknown, and a meaning is
/// entered, it is automatically set to "Learning". If the user selected a
/// different status in the panel, that status is kept.
pub async fn update_term(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Form(form): Form<TermForm>,
) -> Result<Response, AppError> {
    let lang = state.lang();
    let context = form.context.clone();
    let text_id = form.text_id;
    let sentence = form.sentence.clone();
    let sentence_index = form.sentence_index;
    let panel = with_conn_lang(&state, lang, move |conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let conn = &tx;
        let repo = TermRepo::new(conn);
        let Some(existing) = repo.find_by_ids(&[id])?.into_iter().next() else {
            return Ok(None);
        };
        let old_key = existing.text_lc.clone();

        let requested_text = match form.text.as_deref() {
            Some(raw) => raw.trim().to_string(),
            None => existing.text.clone(),
        };
        let display = normalize_text(&requested_text);
        let key = normalize_key(&display);
        let existing_pos = existing.pos.clone().unwrap_or_default();
        let target_pos = match form.pos.as_deref() {
            Some(raw) => crate::repo::terms::normalize_pos_key(raw),
            None => existing_pos.clone(),
        };
        let mut form_error = String::new();
        if display.is_empty() || key.is_empty() {
            form_error = lang
                .pick("Please enter a word.", "Bitte ein Wort eingeben.")
                .to_string();
        } else if key != existing.text_lc || target_pos != existing_pos {
            let conflict = if target_pos.is_empty() && key != existing.text_lc {
                // Renaming without a POS must not silently create an
                // unknown-POS duplicate next to an existing word.
                repo.find_by_lc(&key)?
            } else {
                repo.find_by_lc_pos(&key, &target_pos)?
            };
            if let Some(conflict) = conflict {
                if conflict.id != id {
                    form_error = lang
                        .pick(
                            "Another vocabulary entry already uses that word.",
                            "Eine andere Vokabel verwendet dieses Wort bereits.",
                        )
                        .to_string();
                }
            }
        }
        if !form_error.is_empty() {
            let mut panel = crate::services::panel::panel_view(
                conn,
                existing,
                lang,
                String::new(),
                &context,
                text_id,
                &sentence,
                sentence_index,
            )?;
            panel.form_error = form_error;
            tx.commit()?;
            return Ok(Some(panel));
        }
        if display != existing.text || key != existing.text_lc {
            repo.set_text(id, &display)?;
        }
        if target_pos != existing_pos {
            repo.set_pos(id, &target_pos)?;
        }

        let meaning = form.meaning.trim().to_string();
        let mut status = parse_status(form.status);
        if existing.status == Status::Unknown && status == Status::Unknown && !meaning.is_empty() {
            status = Status::Learning;
        }
        // The reader no longer renders the rank field. When it is absent,
        // keep the stored value instead of clearing it.
        let frequency_rank = match form.frequency_rank.as_deref() {
            Some(raw) => parse_frequency_rank(Some(raw)),
            None => existing.frequency_rank,
        };

        if status != existing.status {
            let snapshot = crate::services::families::snapshot_statuses(conn, &[id])?;
            crate::repo::HistoryRepo::new(conn).record("update_term", &snapshot)?;
        }
        let example_sentence = form.example_sentence.trim().to_string();
        repo.update(
            id,
            &TermUpdate {
                meaning: meaning.clone(),
                example_sentence: example_sentence.clone(),
                frequency_rank,
                status,
            },
        )?;
        // Meaning and example sentence belong to the whole family: store
        // them on the base word and clear the forms' copies.
        crate::services::families::set_family_texts(conn, id, &meaning, &example_sentence)?;
        crate::services::families::set_status(conn, id, status)?;
        crate::services::library_stats::mark_family_dirty(conn, id, true, true)?;
        crate::services::library_stats::mark_texts_for_keys(
            conn,
            std::slice::from_ref(&old_key),
            true,
            true,
        )?;

        let term = repo
            .find_by_ids(&[id])?
            .into_iter()
            .next()
            .ok_or_else(|| anyhow!("Vokabel {id} verschwand nach dem Speichern"))?;
        let panel = crate::services::panel::panel_view(
            conn,
            term,
            lang,
            String::new(),
            &context,
            text_id,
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
            match lang {
                Lang::En => format!("Vocabulary entry {id} was not found."),
                Lang::De => format!("Vokabel {id} wurde nicht gefunden."),
            },
        ));
    };
    panel_response(&state, panel, lang).await
}

/// Creates a vocabulary entry from the reader and returns the panel.
pub async fn create_term(
    State(state): State<AppState>,
    Form(form): Form<NewTermForm>,
) -> Result<Response, AppError> {
    let lang = state.lang();
    let key = normalize_key(&form.key);
    if key.is_empty() {
        return Err(AppError::not_found(
            lang,
            lang.pick(
                "Vocabulary entry was not found.",
                "Vokabel wurde nicht gefunden.",
            ),
        ));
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
    let sentence = form.example_sentence.trim().to_string();
    let rank = parse_frequency_rank(form.frequency_rank.as_deref());
    let parent = form.parent.trim().to_string();
    let pos_key = crate::repo::terms::normalize_pos_key(form.pos.as_deref().unwrap_or(""));
    let context = form.context.clone();
    let text_id = form.text_id;
    let clicked_sentence = form.sentence.clone();
    let sentence_index = form.sentence_index;

    let panel = with_conn_lang(&state, lang, move |conn| {
        let repo = TermRepo::new(conn);
        repo.upsert_seed_pos(&display, &pos_key, &meaning, &sentence, rank, status, &[])?;
        let created = repo
            .find_by_lc_pos_or_default(&key, &pos_key)?
            .ok_or_else(|| anyhow!("Vokabel {key} wurde nicht angelegt"))?;
        let parent_error = if parent.is_empty() {
            String::new()
        } else {
            match crate::services::families::link_manual(conn, created.id, &parent) {
                Ok(_) => String::new(),
                Err(error) => link_error_message(lang, error),
            }
        };
        if let Err(error) = crate::services::families::auto_link(conn, created.id) {
            tracing::warn!("Automatische Lemma-Verknüpfung fehlgeschlagen: {error:#}");
        }
        crate::services::library_stats::mark_family_dirty(conn, created.id, true, true)?;
        let term = repo
            .find_by_lc_pos_or_default(&key, &pos_key)?
            .ok_or_else(|| anyhow!("Vokabel {key} wurde nicht angelegt"))?;
        crate::services::panel::panel_view(
            conn,
            term,
            lang,
            parent_error,
            &context,
            text_id,
            &clicked_sentence,
            sentence_index,
        )
    })
    .await?;
    panel_response(&state, panel, lang).await
}

/// Updates only the status and returns a 204 with HTMX triggers.
///
/// This avoids rebuilding the whole panel (and all hint checks) for the very
/// common status-button change.
pub async fn update_status(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Form(form): Form<StatusForm>,
) -> Result<Response, AppError> {
    let lang = state.lang();
    let Some(status) = Status::from_i32(form.status) else {
        return Err(AppError::bad_request(
            lang,
            lang.pick("Invalid status.", "Ungültiger Status."),
        ));
    };
    let result = with_conn_lang(&state, lang, move |conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let (previous, term) = {
            let repo = TermRepo::new(&tx);
            let Some(existing) = repo.find_by_ids(&[id])?.into_iter().next() else {
                return Ok(None);
            };
            let previous = existing.status;
            let snapshot = crate::services::families::snapshot_statuses(&tx, &[id])?;
            crate::repo::HistoryRepo::new(&tx).record("update_status", &snapshot)?;
            crate::services::families::set_status(&tx, id, status)?;
            let term = repo
                .find_by_ids(&[id])?
                .into_iter()
                .next()
                .ok_or_else(|| anyhow!("Vokabel {id} verschwand nach dem Statuswechsel"))?;
            (previous, term)
        };
        tx.commit()?;
        Ok(Some((previous, term)))
    })
    .await?;
    let Some((previous, term)) = result else {
        return Err(AppError::not_found(
            lang,
            match lang {
                Lang::En => format!("Vocabulary entry {id} was not found."),
                Lang::De => format!("Vokabel {id} wurde nicht gefunden."),
            },
        ));
    };

    let trigger = serde_json::json!({
        "termUpdated": {
            "id": term.id,
            "key": term.text_lc,
            "status": term.status.css_class(),
            "label": term.status.label(lang),
        },
        "panelStatusChanged": {
            "status": term.status.css_class(),
            "label": term.status.label(lang),
            "ignored": term.status == Status::Ignored,
            "wasIgnored": previous == Status::Ignored,
        }
    })
    .to_string();
    let mut response = StatusCode::NO_CONTENT.into_response();
    let trigger = escape_non_ascii(&trigger);
    let trigger = HeaderValue::from_bytes(trigger.as_bytes()).map_err(|error| {
        AppError::internal(lang, anyhow!("HTMX-Trigger ist ungültig: {error}"))
    })?;
    response.headers_mut().insert("hx-trigger", trigger);
    Ok(response)
}

/// Sets the status of a word directly, without opening the panel.
pub async fn quick_status(
    State(state): State<AppState>,
    Form(form): Form<QuickStatusForm>,
) -> Result<Json<QuickStatusResponse>, AppError> {
    let lang = state.lang();
    let key = normalize_key(&form.key);
    if key.is_empty() {
        return Err(AppError::bad_request(
            lang,
            lang.pick("Missing word.", "Wort fehlt."),
        ));
    }
    let Some(status) = Status::from_i32(form.status) else {
        return Err(AppError::bad_request(
            lang,
            lang.pick("Invalid status.", "Ungültiger Status."),
        ));
    };
    let display = if form.text.trim().is_empty() {
        normalize_text(&form.key)
    } else {
        normalize_text(&form.text)
    };

    let (previous, term) = with_conn_lang(&state, lang, move |conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let repo = TermRepo::new(&tx);
        let (id, previous) = match repo.find_by_lc(&key)? {
            Some(term) => {
                let previous = term.status;
                let snapshot = crate::services::families::snapshot_statuses(&tx, &[term.id])?;
                crate::repo::HistoryRepo::new(&tx).record("quick_status", &snapshot)?;
                crate::services::families::set_status(&tx, term.id, status)?;
                (term.id, previous)
            }
            None => {
                repo.upsert_seed(&display, "", "", None, status, &[])?;
                let id = repo
                    .find_by_lc(&key)?
                    .ok_or_else(|| anyhow!("Vokabel {key} wurde nicht angelegt"))?
                    .id;
                if let Err(error) = crate::services::families::auto_link(&tx, id) {
                    tracing::warn!("Automatische Lemma-Verknüpfung fehlgeschlagen: {error:#}");
                }
                crate::services::library_stats::mark_family_dirty(&tx, id, true, false)?;
                (id, Status::Unknown)
            }
        };
        let term = repo
            .find_by_ids(&[id])?
            .into_iter()
            .next()
            .ok_or_else(|| anyhow!("Vokabel {id} verschwand nach dem Speichern"))?;
        tx.commit()?;
        Ok((previous, term))
    })
    .await?;

    Ok(Json(QuickStatusResponse {
        id: term.id,
        key: term.text_lc,
        status: term.status.css_class(),
        status_value: term.status.as_i32(),
        label: term.status.label(lang).to_string(),
        ignored: term.status == Status::Ignored,
        was_ignored: previous == Status::Ignored,
    }))
}

/// Links a vocabulary entry manually to a base word.
pub async fn set_term_parent(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Form(form): Form<ParentForm>,
) -> Result<Response, AppError> {
    let lang = state.lang();
    let context = form.context.clone();
    let text_id = form.text_id;
    let sentence = form.sentence.clone();
    let sentence_index = form.sentence_index;
    let result = with_conn_lang(&state, lang, move |conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let conn = &tx;
        let repo = TermRepo::new(conn);
        let Some(term) = repo.find_by_ids(&[id])?.into_iter().next() else {
            return Ok(None);
        };
        let (panel, refresh) = match crate::services::families::link_manual(conn, id, &form.parent)
        {
            Ok(_) => {
                let term = repo
                    .find_by_ids(&[id])?
                    .into_iter()
                    .next()
                    .ok_or_else(|| anyhow!("Vokabel {id} verschwand"))?;
                (
                    crate::services::panel::panel_view(
                        conn,
                        term,
                        lang,
                        String::new(),
                        &context,
                        text_id,
                        &sentence,
                        sentence_index,
                    )?,
                    true,
                )
            }
            Err(error) => {
                let message = link_error_message(lang, error);
                (
                    crate::services::panel::panel_view(
                        conn,
                        term,
                        lang,
                        message,
                        &context,
                        text_id,
                        &sentence,
                        sentence_index,
                    )?,
                    false,
                )
            }
        };
        tx.commit()?;
        Ok(Some((panel, refresh)))
    })
    .await?;

    let Some((panel, refresh)) = result else {
        return Err(AppError::not_found(
            lang,
            match lang {
                Lang::En => format!("Vocabulary entry {id} was not found."),
                Lang::De => format!("Vokabel {id} wurde nicht gefunden."),
            },
        ));
    };
    let mut response = if refresh {
        panel_response(&state, panel, lang).await?
    } else {
        render(
            TermPanelTemplate {
                panel: attach_lookup_url(&state, panel),
                lang,
            },
            lang,
        )
        .await?
        .into_response()
    };
    if refresh {
        response
            .headers_mut()
            .insert("HX-Refresh", HeaderValue::from_static("true"));
    }
    Ok(response)
}

/// Removes the base word link.
pub async fn detach_term_parent(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Form(form): Form<PanelContextForm>,
) -> Result<Response, AppError> {
    let lang = state.lang();
    let context = form.context;
    let text_id = form.text_id;
    let sentence = form.sentence;
    let sentence_index = form.sentence_index;
    let panel = with_conn_lang(&state, lang, move |conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let conn = &tx;
        let repo = TermRepo::new(conn);
        if repo.find_by_ids(&[id])?.is_empty() {
            return Ok(None);
        }
        crate::services::families::detach(conn, id)?;
        let term = repo
            .find_by_ids(&[id])?
            .into_iter()
            .next()
            .ok_or_else(|| anyhow!("Vokabel {id} verschwand"))?;
        let panel = crate::services::panel::panel_view(
            conn,
            term,
            lang,
            String::new(),
            &context,
            text_id,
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
            match lang {
                Lang::En => format!("Vocabulary entry {id} was not found."),
                Lang::De => format!("Vokabel {id} wurde nicht gefunden."),
            },
        ));
    };
    let mut response = panel_response(&state, panel, lang).await?;
    response
        .headers_mut()
        .insert("HX-Refresh", HeaderValue::from_static("true"));
    Ok(response)
}

pub(crate) fn link_error_message(
    lang: Lang,
    error: crate::services::families::LinkError,
) -> String {
    use crate::services::families::LinkError;
    match error {
        LinkError::EmptyParent => lang
            .pick("Enter a base word.", "Bitte ein Basiswort eingeben.")
            .to_string(),
        LinkError::TermNotFound | LinkError::ParentNotFound => lang
            .pick(
                "Vocabulary entry was not found.",
                "Vokabel wurde nicht gefunden.",
            )
            .to_string(),
        LinkError::SelfParent => lang
            .pick(
                "A word cannot be its own base word.",
                "Ein Wort kann nicht sein eigenes Basiswort sein.",
            )
            .to_string(),
        LinkError::ParentIsForm => lang
            .pick(
                "Choose a base word, not a form.",
                "Wähle ein Basiswort, keine Form.",
            )
            .to_string(),
        LinkError::TermHasChildren => lang
            .pick(
                "This word has forms. Detach them first.",
                "Dieses Wort hat Formen. Löse sie zuerst.",
            )
            .to_string(),
        LinkError::Db(error) => {
            tracing::error!("Basiswort-Verknüpfung fehlgeschlagen: {error:#}");
            lang.pick(
                "The link could not be saved.",
                "Die Verknüpfung konnte nicht gespeichert werden.",
            )
            .to_string()
        }
    }
}

/// Adds the configured external-dictionary URL to a panel view.
fn attach_lookup_url(state: &AppState, mut panel: TermPanelView) -> TermPanelView {
    panel.lookup_url = dictionary::lookup_url(&state.dictionary_template(), &panel.term.text);
    panel
}

/// Renders the panel and sets the HTMX trigger for all word spans.
async fn panel_response(
    state: &AppState,
    panel: TermPanelView,
    lang: Lang,
) -> Result<Response, AppError> {
    let panel = attach_lookup_url(state, panel);
    let trigger = serde_json::json!({
        "termUpdated": {
            "id": panel.term.id,
            "key": panel.term.text_lc,
            "text": panel.term.text,
            "status": panel.term.status.css_class(),
            "label": panel.term.status.label(lang),
        }
    })
    .to_string();

    let mut response = render(TermPanelTemplate { panel, lang }, lang)
        .await?
        .into_response();
    let trigger = escape_non_ascii(&trigger);
    let trigger = HeaderValue::from_bytes(trigger.as_bytes()).map_err(|error| {
        AppError::internal(lang, anyhow!("HTMX-Trigger ist ungültig: {error}"))
    })?;
    response.headers_mut().insert("hx-trigger", trigger);
    Ok(response)
}

/// Replaces non-ASCII characters with JSON `\u` escapes so that the
/// `HX-Trigger` header remains valid even for German keys such as "grün".
fn escape_non_ascii(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        if character.is_ascii() {
            escaped.push(character);
        } else {
            let mut units = [0u16; 2];
            for unit in character.encode_utf16(&mut units) {
                escaped.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    escaped
}
