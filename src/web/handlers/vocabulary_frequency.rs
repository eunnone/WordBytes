//! Vocabulary frequency view: top 10,000 words ordered by frequency rank.

use askama::Template;
use axum::extract::State;
use axum::response::{Html, Json, Redirect};
use axum::Form;
use serde::{Deserialize, Serialize};

use crate::i18n::Lang;
use crate::services::stats_charts::format_count;
use crate::services::{
    frequency_words, mark_known, preview_mark_known, MarkKnownScope,
    FREQUENCY_BLOCK_COUNT, FREQUENCY_GROUP_SIZE, FREQUENCY_WORD_LIMIT,
};
use crate::shortcuts::Shortcuts;
use crate::web::error::{render_with_lang as render, with_conn_lang, AppError};
use crate::web::state::AppState;

#[derive(Debug, Clone)]
struct FrequencyWordView {
    text: String,
    key: String,
    rank: i64,
    status_key: &'static str,
    status_class: &'static str,
    title: String,
    meaning: String,
    panel_url: String,
}

#[derive(Debug, Clone)]
struct FrequencyGroupView {
    label: String,
    words: Vec<FrequencyWordView>,
}

#[derive(Template)]
#[template(path = "vocabulary_frequency.html")]
struct VocabularyFrequencyTemplate {
    groups: Vec<FrequencyGroupView>,
    word_count: usize,
    word_count_label: String,
    max_rank_label: String,
    unknown_label: String,
    learning_label: String,
    known_label: String,
    ignored_label: String,
    shortcuts: Shortcuts,
    lang: Lang,
}

/// Old Lab URL redirects to the Vocabulary frequency view.
pub async fn frequency_redirect() -> Redirect {
    Redirect::to("/vocabulary/frequency")
}

/// Shows the ranked frequency list with search/status filters and term panel.
pub async fn frequency_page(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let hover_meaning = state.hover_meaning();
    let list = with_conn_lang(&state, lang, move |conn| {
        frequency_words(conn, FREQUENCY_WORD_LIMIT)
    })
    .await?;

    let mut views: Vec<FrequencyWordView> = list
        .words
        .iter()
        .map(|word| {
            let status_label = word.status.label(lang).to_string();
            let title = if hover_meaning && !word.meaning.is_empty() {
                word.meaning.clone()
            } else {
                status_label
            };
            FrequencyWordView {
                text: word.text.clone(),
                key: word.key.clone(),
                rank: word.rank,
                status_key: word.status.key(),
                status_class: word.status.css_class(),
                title,
                meaning: word.meaning.clone(),
                panel_url: format!("/terms/{}/panel?context=reader", word.id),
            }
        })
        .collect();

    let max_rank = views.iter().map(|word| word.rank).max().unwrap_or(0);
    let groups: Vec<FrequencyGroupView> = views
        .chunks_mut(FREQUENCY_GROUP_SIZE)
        .enumerate()
        .map(|(index, chunk)| {
            let start = index * FREQUENCY_GROUP_SIZE + 1;
            let end = start + chunk.len().saturating_sub(1);
            FrequencyGroupView {
                label: format!("{start}–{end}"),
                words: chunk.to_vec(),
            }
        })
        .collect();
    let word_count = views.len();

    render(
        VocabularyFrequencyTemplate {
            groups,
            word_count,
            word_count_label: format_count(word_count as i64),
            max_rank_label: format_count(max_rank),
            unknown_label: format_count(list.unknown as i64),
            learning_label: format_count(list.learning as i64),
            known_label: format_count(list.known as i64),
            ignored_label: format_count(list.ignored as i64),
            shortcuts: state.shortcuts(),
            lang,
        },
        lang,
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct MarkKnownForm {
    pub cutoff: Option<String>,
    pub block: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct MarkKnownPreviewJson {
    base_words: usize,
    linked_forms: usize,
}

#[derive(Debug, Serialize)]
pub struct MarkKnownResultJson {
    base_words: usize,
    linked_forms: usize,
    keys: Vec<String>,
}

fn parse_mark_scope(form: &MarkKnownForm, lang: Lang) -> Result<MarkKnownScope, AppError> {
    let invalid = || {
        AppError::bad_request(
            lang,
            lang.pick("Invalid frequency range.", "Ungültiger Häufigkeitsbereich.")
                .to_string(),
        )
    };
    if let Some(raw) = form.cutoff.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        let cutoff: i64 = raw.parse().map_err(|_| invalid())?;
        if cutoff < 1 || cutoff > FREQUENCY_WORD_LIMIT as i64 {
            return Err(invalid());
        }
        return Ok(MarkKnownScope::Cutoff(cutoff));
    }
    if let Some(raw) = form.block.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        let block: usize = raw.parse().map_err(|_| invalid())?;
        if block >= FREQUENCY_BLOCK_COUNT {
            return Err(invalid());
        }
        return Ok(MarkKnownScope::Block { block_index: block });
    }
    Err(invalid())
}

/// Returns exact counts for the inline confirmation without changing data.
pub async fn mark_known_preview(
    State(state): State<AppState>,
    Form(form): Form<MarkKnownForm>,
) -> Result<Json<MarkKnownPreviewJson>, AppError> {
    let lang = state.lang();
    let scope = parse_mark_scope(&form, lang)?;
    let preview = with_conn_lang(&state, lang, move |conn| Ok(preview_mark_known(conn, scope)?)).await?;
    Ok(Json(MarkKnownPreviewJson {
        base_words: preview.base_words,
        linked_forms: preview.linked_forms,
    }))
}

/// Marks eligible Unknown base words (and their linked forms) as Known in
/// one transaction and returns changed keys. Library snapshots are refreshed
/// on the next Library visit.
pub async fn mark_known_apply(
    State(state): State<AppState>,
    Form(form): Form<MarkKnownForm>,
) -> Result<Json<MarkKnownResultJson>, AppError> {
    let lang = state.lang();
    let scope = parse_mark_scope(&form, lang)?;
    let result = with_conn_lang(&state, lang, move |conn| mark_known(conn, scope)).await?;
    Ok(Json(MarkKnownResultJson {
        base_words: result.base_words,
        linked_forms: result.linked_forms,
        keys: result.keys,
    }))
}
