mod common;

use axum::http::StatusCode;
use common::{get, seeded_reader_app, send, test_app};
use wordbytes::web::router;

fn panel_url(sentence: &str) -> String {
    format!(
        "/terms/panel?key=baum&text=Baum&sentence={}&sentence_index=1&context=reader&text_id=1",
        urlencoding::encode(sentence)
    )
}

#[tokio::test]
async fn word_panel_shows_grammar_chips_for_the_clicked_sentence() {
    let t = seeded_reader_app().await;
    let sentence = "Der Baum wird gepflanzt.";
    let (status, _headers, body) = send(router(t.state), get(&panel_url(sentence))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Grammatik in diesem Satz"), "body: {body}");
    assert!(body.contains("grammar-matches"), "body: {body}");
    assert!(
        body.contains("href=\"/grammar/passiv-grundlagen\""),
        "expected passive chip: {body}"
    );
    assert!(body.contains("<mark>"), "expected highlighted top match: {body}");
    // The grammar section sits at the end of the panel, after the form.
    let grammar_pos = body.rfind("grammar-matches").expect("grammar section");
    let form_pos = body.rfind("id=\"term-form\"").expect("term form");
    assert!(
        grammar_pos > form_pos,
        "grammar section should come after the term form: {body}"
    );
}

#[tokio::test]
async fn grammar_tab_lists_topics_ranked_and_filterable() {
    let t = test_app().await;
    let (status, _headers, body) = send(router(t.state.clone()), get("/grammar")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("data-nav=\"grammar\""), "nav entry missing: {body}");
    assert!(body.contains("href=\"/grammar/personalpronomen\""), "first topic link missing: {body}");
    assert!(body.contains("#1"), "ranking missing: {body}");
    assert!(!body.contains("Grammatik aktiv"), "book reference leaked: {body}");
    assert!(!body.contains("Aspekte neu"), "book reference leaked: {body}");

    let (status, _headers, body) =
        send(router(t.state.clone()), get("/grammar?level=A1&q=Perfekt")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("von 179"), "filter count missing: {body}");
    assert!(body.contains("Perfekt with"), "matching topic missing: {body}");

    let (status, _headers, body) =
        send(router(t.state), get("/grammar?q=zzzz")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("Keine Grammatikthemen passen"),
        "empty state missing: {body}"
    );
}

#[tokio::test]
async fn existing_word_panel_is_compact_with_inline_rename_and_autosave_hooks() {
    let t = seeded_reader_app().await;
    let sentence = "Das Haus ist groß.";
    let url = format!(
        "/terms/1/panel?context=reader&text_id=1&sentence={}",
        urlencoding::encode(sentence)
    );
    let (status, _headers, body) = send(router(t.state), get(&url)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("data-term-edit-toggle"), "heading edit hook missing: {body}");
    assert!(body.contains("data-term-word-edit"), "inline rename field missing: {body}");
    assert!(body.contains("data-term-save"), "heading save button missing: {body}");
    assert!(body.contains("term-quick-row"), "compact POS/status row missing: {body}");
    assert!(body.contains("status-pills"), "compact status pills missing: {body}");
    assert!(
        !body.contains("class=\"form-actions\""),
        "existing words should not show the full-width save bar: {body}"
    );
}

#[tokio::test]
async fn word_panel_without_grammar_matches_renders_no_chip_section() {
    let t = test_app().await;
    let (status, _headers, body) = send(router(t.state), get(&panel_url("Hallo."))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body.contains("Grammatik in diesem Satz"), "body: {body}");
}

#[tokio::test]
async fn grammar_topic_page_shows_notes_and_examples() {
    let t = test_app().await;
    let (status, _headers, body) =
        send(router(t.state), get("/grammar/passiv-grundlagen")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Passive: werden + participle"), "body: {body}");
    assert!(body.contains("Grammar note"), "body: {body}");
    assert!(body.contains("Examples"), "body: {body}");
    assert!(body.contains("Die Grammatik-Notizen sind derzeit auf Englisch"), "body: {body}");
    assert!(body.contains(">B1<"), "level badge missing: {body}");
    assert!(!body.contains("Grammatik aktiv"), "book reference leaked: {body}");
    assert!(!body.contains("Aspekte neu"), "book reference leaked: {body}");
    assert!(body.contains("href=\"/grammar\""), "nav link missing: {body}");
}

#[tokio::test]
async fn grammar_topic_page_uses_plain_explanations_and_overview_tables() {
    let t = test_app().await;
    let (status, _headers, body) =
        send(router(t.state.clone()), get("/grammar/artikel-system")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("When to use it"), "beginner Use heading missing: {body}");
    assert!(
        body.contains("used for something you mention for the first time"),
        "beginner explanation missing: {body}"
    );
    assert!(body.contains("<table class=\"grammar-table\">"), "table missing: {body}");
    assert!(
        body.contains("Definite and indefinite articles"),
        "table title missing: {body}"
    );

    let (status, _headers, body) =
        send(router(t.state), get("/grammar/konjunktiv2-gebrauch")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("Könnten Sie mir bitte helfen?"),
        "plain explanation missing: {body}"
    );
    assert!(!body.contains("Swiss-army"), "old terse explanation leaked: {body}");
}

#[tokio::test]
async fn unknown_grammar_topic_is_a_404() {
    let t = test_app().await;
    let (status, _headers, body) =
        send(router(t.state), get("/grammar/gibt-es-nicht")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("Grammatikthema"), "error page should still render: {body}");
}
