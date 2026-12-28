//! Handler for the in-app help panel (quick start for first-time readers).

use askama::Template;
use axum::extract::State;
use axum::response::Html;

use crate::i18n::Lang;
use crate::shortcuts::Shortcuts;
use crate::web::error::{render_with_lang as render, AppError};
use crate::web::state::AppState;

#[derive(Template)]
#[template(path = "partials/help.html")]
struct HelpTemplate {
    shortcuts: Shortcuts,
    lang: Lang,
}

/// Shows the help panel partial with the configured shortcut keys.
pub async fn help(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    render(
        HelpTemplate {
            shortcuts: state.shortcuts(),
            lang,
        },
        lang,
    )
    .await
}
