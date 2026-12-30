//! Grammar topic notes page (destination of the word-panel grammar chips).

use askama::Template;
use axum::extract::{Path, State};
use axum::response::Html;

use crate::grammar;
use crate::i18n::Lang;
use crate::web::error::{render_with_lang as render, AppError};
use crate::web::state::AppState;

#[derive(Template)]
#[template(path = "grammar_topic.html")]
struct GrammarTopicTemplate {
    topic: GrammarTopicView,
    related: Vec<GrammarRelatedView>,
    lang: Lang,
}

struct GrammarTopicView {
    title: String,
    level: String,
    pattern: Vec<TextPart>,
    source: String,
    use_lines: Vec<RichLine>,
    formation: Vec<RichLine>,
    examples: Vec<GrammarExampleView>,
    watch_out: Vec<TextPart>,
    has_watch_out: bool,
}

struct RichLine {
    parts: Vec<TextPart>,
}

struct GrammarExampleView {
    parts: Vec<TextPart>,
    gloss: String,
}

struct GrammarRelatedView {
    title: String,
    level: String,
    url: String,
}

struct TextPart {
    text: String,
    bold: bool,
}

/// Splits a note line on `**bold**` markers into plain/bold parts.
fn split_bold(text: &str) -> Vec<TextPart> {
    let mut parts = Vec::new();
    let mut bold = false;
    for chunk in text.split("**") {
        if !chunk.is_empty() {
            parts.push(TextPart {
                text: chunk.to_string(),
                bold,
            });
        }
        bold = !bold;
    }
    parts
}

fn rich_lines(lines: &[String]) -> Vec<RichLine> {
    lines
        .iter()
        .map(|line| RichLine {
            parts: split_bold(line),
        })
        .collect()
}

/// Shows the notes of one grammar topic (`/grammar/{slug}`).
pub async fn grammar_topic(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let Some(topic) = grammar::topic(&slug) else {
        return Err(AppError::not_found(
            lang,
            lang.pick(
                "This grammar topic does not exist.",
                "Dieses Grammatikthema gibt es nicht.",
            ),
        ));
    };
    let related = topic
        .related
        .iter()
        .filter_map(|related_slug| grammar::topic(related_slug))
        .map(|related| GrammarRelatedView {
            title: related.title.clone(),
            level: related.level.clone(),
            url: format!("/grammar/{}", related.slug),
        })
        .collect();
    let watch_out = topic
        .watch_out
        .as_deref()
        .map(split_bold)
        .unwrap_or_default();
    let view = GrammarTopicView {
        title: topic.title.clone(),
        level: topic.level.clone(),
        pattern: split_bold(&topic.pattern),
        source: topic.source.clone(),
        use_lines: rich_lines(&topic.use_lines),
        formation: rich_lines(&topic.formation),
        examples: topic
            .examples
            .iter()
            .map(|example| GrammarExampleView {
                parts: split_bold(&example.text),
                gloss: example.gloss.clone(),
            })
            .collect(),
        has_watch_out: !watch_out.is_empty(),
        watch_out,
    };
    render(
        GrammarTopicTemplate {
            topic: view,
            related,
            lang,
        },
        lang,
    )
    .await
}
