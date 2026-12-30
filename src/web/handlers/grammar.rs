//! Grammar topic notes page (destination of the word-panel grammar chips).

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::Html;
use serde::Deserialize;

use crate::grammar;
use crate::i18n::Lang;
use crate::web::error::{render_with_lang as render, AppError};
use crate::web::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct GrammarIndexQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub level: String,
}

#[derive(Template)]
#[template(path = "grammar_index.html")]
struct GrammarIndexTemplate {
    topics: Vec<GrammarIndexEntryView>,
    groups: Vec<GrammarLevelGroup>,
    levels: Vec<GrammarLevelOption>,
    query: String,
    has_filter: bool,
    total_count: usize,
    lang: Lang,
}

struct GrammarLevelGroup {
    level: String,
    anchor: String,
    topics: Vec<GrammarIndexEntryView>,
}

#[derive(Clone)]
struct GrammarIndexEntryView {
    order: u32,
    title: String,
    pattern: String,
    level: String,
    url: String,
}

struct GrammarLevelOption {
    value: String,
    label: String,
    selected: bool,
}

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
    use_lines: Vec<RichLine>,
    formation: Vec<RichLine>,
    tables: Vec<grammar::Table>,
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

/// Central grammar tab: all topics ranked A1 -> C1, filterable by level
/// and a free-text search.
pub async fn grammar_index(
    State(state): State<AppState>,
    Query(params): Query<GrammarIndexQuery>,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let catalog = grammar::catalog();
    let query = params.q.trim().to_string();
    let selected_level = params.level.trim().to_string();
    let needle = query.to_lowercase();

    let mut levels = vec![GrammarLevelOption {
        value: String::new(),
        label: lang.pick("All levels", "Alle Stufen").to_string(),
        selected: selected_level.is_empty(),
    }];
    let mut seen_levels: Vec<&str> = Vec::new();
    for topic in &catalog.topics {
        if !seen_levels.contains(&topic.level.as_str()) {
            seen_levels.push(&topic.level);
            levels.push(GrammarLevelOption {
                value: topic.level.clone(),
                label: topic.level.clone(),
                selected: topic.level == selected_level,
            });
        }
    }

    let topics: Vec<GrammarIndexEntryView> = catalog
        .topics
        .iter()
        .filter(|topic| selected_level.is_empty() || topic.level == selected_level)
        .filter(|topic| {
            needle.is_empty()
                || topic.title.to_lowercase().contains(&needle)
                || topic.pattern.to_lowercase().contains(&needle)
                || topic.level.to_lowercase().contains(&needle)
        })
        .map(|topic| GrammarIndexEntryView {
            order: topic.order,
            title: topic.title.clone(),
            pattern: topic.pattern.replace("**", ""),
            level: topic.level.clone(),
            url: format!("/grammar/{}", topic.slug),
        })
        .collect();
    let has_filter = !query.is_empty() || !selected_level.is_empty();
    let mut groups: Vec<GrammarLevelGroup> = Vec::new();
    for level in &seen_levels {
        let level_topics: Vec<GrammarIndexEntryView> = topics
            .iter()
            .filter(|topic| topic.level == *level)
            .cloned()
            .collect();
        if !level_topics.is_empty() {
            groups.push(GrammarLevelGroup {
                level: (*level).to_string(),
                anchor: (*level).to_lowercase().replace('/', "-"),
                topics: level_topics,
            });
        }
    }
    render(
        GrammarIndexTemplate {
            topics,
            groups,
            levels,
            query,
            has_filter,
            total_count: catalog.topics.len(),
            lang,
        },
        lang,
    )
    .await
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
        use_lines: rich_lines(&topic.use_lines),
        formation: rich_lines(&topic.formation),
        tables: topic.tables.clone(),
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
