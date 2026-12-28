//! Lab: experimental study tools (SRS review, Anki export).

use askama::Template;
use axum::extract::State;
use axum::response::Html;

use crate::i18n::Lang;
use crate::web::error::{render_with_lang as render, AppError};
use crate::web::state::AppState;

pub mod anki;
pub mod review;

#[derive(Template)]
#[template(path = "lab.html")]
struct LabTemplate {
    lang: Lang,
}

/// Shows the Lab landing page with buttons for the experimental tools.
pub async fn lab_home(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    render(LabTemplate { lang }, lang).await
}
