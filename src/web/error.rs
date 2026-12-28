//! Error handling and template rendering for the web layer.

use anyhow::Error;
use askama::Template;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};

use crate::db::with_conn;
use crate::i18n::Lang;
use crate::web::state::AppState;

/// Errors a handler can return to the client.
#[derive(Debug)]
pub enum AppError {
    /// The requested resource does not exist.
    NotFound(Lang, String),
    /// The request contains invalid data.
    BadRequest(Lang, String),
    /// An unexpected internal error.
    Internal(Lang, Error),
}

impl AppError {
    /// Creates a 404 error with an already translated message.
    pub fn not_found(lang: Lang, message: impl Into<String>) -> Self {
        Self::NotFound(lang, message.into())
    }

    /// Creates a 400 error with an already translated message.
    pub fn bad_request(lang: Lang, message: impl Into<String>) -> Self {
        Self::BadRequest(lang, message.into())
    }

    /// Creates a 500 error in the user's current language. Use this (or
    /// [`with_conn_lang`]) at handler boundaries where the language is known.
    pub fn internal(lang: Lang, error: Error) -> Self {
        Self::Internal(lang, error)
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, lang, title, message) = match self {
            AppError::NotFound(lang, message) => (
                StatusCode::NOT_FOUND,
                lang,
                lang.pick("Not found", "Nicht gefunden"),
                message,
            ),
            AppError::BadRequest(lang, message) => (
                StatusCode::BAD_REQUEST,
                lang,
                lang.pick("Invalid request", "Ungültige Anfrage"),
                message,
            ),
            AppError::Internal(lang, error) => {
                tracing::error!("Interner Fehler: {error:#}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    lang,
                    lang.pick("Internal error", "Interner Fehler"),
                    lang.pick(
                        "An internal error occurred.",
                        "Ein interner Fehler ist aufgetreten.",
                    )
                    .to_string(),
                )
            }
        };

        let page = ErrorPage {
            status: status.as_u16(),
            lang,
            title: title.to_string(),
            message,
        };
        match page.render() {
            Ok(html) => (status, Html(html)).into_response(),
            Err(error) => {
                tracing::error!("Fehlerseite konnte nicht gerendert werden: {error}");
                (
                    status,
                    lang.pick(
                        "An internal error occurred.",
                        "Ein interner Fehler ist aufgetreten.",
                    ),
                )
                    .into_response()
            }
        }
    }
}


/// Runs a blocking database operation and maps failures to an internal error
/// in the current interface language.
pub async fn with_conn_lang<T: Send + 'static>(
    state: &AppState,
    lang: Lang,
    f: impl FnOnce(&mut rusqlite::Connection) -> anyhow::Result<T> + Send + 'static,
) -> Result<T, AppError> {
    with_conn(&state.pool, f)
        .await
        .map_err(|error| AppError::internal(lang, error))
}

/// Renders an Askama template in the given language and converts errors
/// into [`AppError`].
pub async fn render_with_lang<T: Template>(
    template: T,
    lang: Lang,
) -> Result<Html<String>, AppError> {
    template.render().map(Html).map_err(|error| {
        AppError::Internal(
            lang,
            anyhow::anyhow!("Vorlage konnte nicht gerendert werden: {error}"),
        )
    })
}

#[derive(Template)]
#[template(path = "error.html")]
struct ErrorPage {
    status: u16,
    lang: Lang,
    title: String,
    message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn internal_errors_render_in_the_requested_language() {
        let response = AppError::internal(Lang::De, anyhow::anyhow!("boom")).into_response();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let html = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(html.contains("Interner Fehler"), "body: {html}");
        assert!(
            html.contains("Ein interner Fehler ist aufgetreten."),
            "body: {html}"
        );
    }
}
