//! Word-form scan handler and shared lemmatizer model helpers.
//!
//! Manual scans now live in Settings (`POST /settings/lemmatize`); the old
//! `/lemmatize` URL redirects to the Settings section.

use axum::extract::State;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use serde::Deserialize;

use crate::config::{LARGE_SPACY_MODEL, MEDIUM_SPACY_MODEL};
use crate::db::with_conn;
use crate::i18n::Lang;
use crate::services::lemmas;
use crate::web::error::AppError;
use crate::web::handlers::settings::{
    render_settings_with_scan, ScanFeedback, ScanSummaryView,
};
use crate::web::state::AppState;

#[derive(Debug, Deserialize)]
pub struct LemmatizeForm {
    model: Option<String>,
}

pub(crate) async fn large_model_available(state: &AppState) -> bool {
    let lemmatizer = state.lemmatizer.clone();
    tokio::task::spawn_blocking(move || lemmatizer.large_model_available())
        .await
        .unwrap_or(false)
}

pub(crate) fn default_model(state: &AppState) -> String {
    let configured = state.lemmatizer.model_name();
    if configured == LARGE_SPACY_MODEL || configured.trim().is_empty() {
        MEDIUM_SPACY_MODEL.to_string()
    } else {
        configured.to_string()
    }
}

/// Legacy page URL: the manual scan lives in Settings now.
pub(crate) async fn lemmatize_redirect() -> Redirect {
    Redirect::to("/settings#word-forms")
}

/// Runs one incremental lemmatizer scan with the given model and applies it.
///
/// The scan runs in three phases so no database connection is held while
/// the spaCy subprocess runs: prepare (reads), provider (no connection),
/// apply (writes).
pub(crate) async fn scan_with_model(
    state: &AppState,
    model: &str,
) -> anyhow::Result<lemmas::ScanSummary> {
    scan_with_model_for(state, model, None).await
}

/// Like [`scan_with_model`], but optionally restricts the scan to one text
/// (used after importing a book so older unchecked books are left alone).
pub(crate) async fn scan_with_model_for(
    state: &AppState,
    model: &str,
    only_text_id: Option<i64>,
) -> anyhow::Result<lemmas::ScanSummary> {
    let prepared = with_conn(&state.pool, {
        let model = model.to_string();
        move |conn| Ok(lemmas::prepare_scan(conn, &model)?)
    })
    .await?;
    let mut prepared = prepared;
    if let Some(text_id) = only_text_id {
        restrict_prepared_scan(&mut prepared, text_id);
    }
    let lemmatizer = state.lemmatizer.clone();
    let records = std::mem::take(&mut prepared.records);
    let output = if records.is_empty() {
        Ok(lemmas::LemmatizerOutput::default())
    } else {
        let run_model = model.to_string();
        tokio::task::spawn_blocking(move || lemmatizer.lemmatize_with(&run_model, &records))
            .await
            .map_err(|error| anyhow::anyhow!("Lemmatizer-Aufgabe fehlgeschlagen: {error}"))?
            .map_err(anyhow::Error::from)
    }?;
    with_conn(&state.pool, {
        let model = model.to_string();
        move |conn| Ok(lemmas::apply_scan(conn, prepared, output, &model)?)
    })
    .await
}

/// Restricts a prepared scan to one text and keeps the summary counts consistent
/// with the records that will actually be sent to the lemmatizer.
fn restrict_prepared_scan(prepared: &mut lemmas::PreparedScan, text_id: i64) {
    prepared.pending.retain(|entry| entry.text_id == text_id);
    prepared.records.retain(|(id, _)| *id == text_id);
    prepared.meta.pages = prepared.pending.iter().map(|entry| entry.pages).sum();
    prepared.meta.tokens = prepared.pending.iter().map(|entry| entry.tokens).sum();
    prepared.meta.texts_skipped = (prepared.meta.texts - prepared.pending.len() as i64).max(0);
}

async fn render_scan_feedback(
    state: &AppState,
    lang: Lang,
    feedback: ScanFeedback,
) -> Result<Response, AppError> {
    render_settings_with_scan(state, lang, feedback)
        .await
        .map(IntoResponse::into_response)
}

/// Rebuilds the index and links existing vocabulary, then renders Settings
/// with the compact result/error summary.
pub async fn run_lemmatize(
    State(state): State<AppState>,
    Form(form): Form<LemmatizeForm>,
) -> Result<Response, AppError> {
    let lang = state.lang();
    // A scan can run for minutes; reject a second one instead of queuing
    // two spaCy subprocesses (double-clicks land here when JS is off).
    let Some(_scan_guard) = state.try_begin_scan() else {
        return render_scan_feedback(
            &state,
            lang,
            ScanFeedback {
                error: Some(
                    lang.pick(
                        "A scan is already running. Please wait for it to finish.",
                        "Ein Scan läuft bereits. Bitte warte, bis er fertig ist.",
                    )
                    .to_string(),
                ),
                ..Default::default()
            },
        )
        .await;
    };

    let requested_model = form
        .model
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let model = if let Some(requested) = requested_model {
        if requested == MEDIUM_SPACY_MODEL {
            MEDIUM_SPACY_MODEL.to_string()
        } else if requested == LARGE_SPACY_MODEL {
            if !large_model_available(&state).await {
                return render_scan_feedback(
                    &state,
                    lang,
                    ScanFeedback {
                        error: Some(
                            lang.pick(
                                "The large spaCy model (de_core_news_lg) is not installed. Install it with: python -m spacy download de_core_news_lg",
                                "Das große spaCy-Modell (de_core_news_lg) ist nicht installiert. Installiere es mit: python -m spacy download de_core_news_lg",
                            )
                            .to_string(),
                        ),
                        ..Default::default()
                    },
                )
                .await;
            }
            LARGE_SPACY_MODEL.to_string()
        } else {
            return render_scan_feedback(
                &state,
                lang,
                ScanFeedback {
                    error: Some(
                        lang.pick(
                            "Unknown spaCy model selected.",
                            "Unbekanntes spaCy-Modell ausgewählt.",
                        )
                        .to_string(),
                    ),
                    ..Default::default()
                },
            )
            .await;
        }
    } else if large_model_available(&state).await {
        // No JavaScript fallback: show the model chooser on the server.
        return render_scan_feedback(
            &state,
            lang,
            ScanFeedback {
                model_dialog_open: true,
                ..Default::default()
            },
        )
        .await;
    } else {
        default_model(&state)
    };

    let result = scan_with_model(&state, &model).await;
    let feedback = match result {
        Ok(summary) => ScanFeedback {
            summary: Some(ScanSummaryView::from_summary(&summary)),
            ..Default::default()
        },
        Err(error) => {
            tracing::error!("Lemmatisierung fehlgeschlagen: {error:#}");
            ScanFeedback {
                error: Some(match lang {
                    Lang::En => format!(
                        "The lemmatizer failed: {error}. Check the Python/spaCy setup and try again."
                    ),
                    Lang::De => format!(
                        "Die Lemmatisierung ist fehlgeschlagen: {error}. Prüfe die Python/spaCy-Installation und versuche es erneut."
                    ),
                }),
                ..Default::default()
            }
        }
    };
    render_scan_feedback(&state, lang, feedback).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::lemmas::{PendingText, PreparedScan, ScanMeta};

    #[test]
    fn restricting_a_scan_keeps_only_the_selected_text_counts() {
        let mut prepared = PreparedScan {
            pending: vec![
                PendingText {
                    text_id: 1,
                    fingerprint: "a".into(),
                    pages: 2,
                    tokens: 20,
                },
                PendingText {
                    text_id: 2,
                    fingerprint: "b".into(),
                    pages: 3,
                    tokens: 45,
                },
            ],
            records: vec![
                (1, "Seite eins".into()),
                (1, "Seite zwei".into()),
                (2, "Anderes Buch".into()),
            ],
            meta: ScanMeta {
                texts: 2,
                texts_skipped: 0,
                pages: 5,
                tokens: 65,
            },
        };
        restrict_prepared_scan(&mut prepared, 1);
        assert_eq!(prepared.pending.len(), 1);
        assert_eq!(prepared.records.len(), 2);
        assert_eq!(prepared.meta.pages, 2);
        assert_eq!(prepared.meta.tokens, 20);
        assert_eq!(prepared.meta.texts_skipped, 1);
    }
}
