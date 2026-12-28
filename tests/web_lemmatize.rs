mod common;

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use common::{
    get, multipart_fields, post_form, post_multipart, send, test_app, test_app_with_lang,
};
use wordbytes::services::lemmas::{Lemmatizer, LemmatizerError, LemmatizerOutput};
use wordbytes::i18n::Lang;
use wordbytes::web::router;

#[tokio::test]
async fn lemmatize_url_redirects_to_settings_word_forms_section() {
    let t = test_app_with_lang(Lang::En).await;
    let (status, headers, _body) = send(router(t.state.clone()), get("/lemmatize")).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/settings#word-forms");

    let (status, _h, body) = send(router(t.state), get("/settings")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Word forms"), "body: {body}");
    assert!(body.contains("Scan all books"), "body: {body}");
    assert!(body.contains("0 mappings"), "body: {body}");
    assert!(!body.contains("pip install"), "setup instructions removed: {body}");
    assert!(body.contains("de_core_news_md"), "body: {body}");
}

#[tokio::test]
async fn settings_word_forms_section_renders_in_german() {
    let t = test_app_with_lang(Lang::De).await;
    let (_s, _h, body) = send(router(t.state), get("/settings")).await;
    assert!(body.contains("Wortformen"), "body: {body}");
    assert!(body.contains("Alle Bücher scannen"), "body: {body}");
    assert!(body.contains("Zuordnungen"), "body: {body}");
}

#[tokio::test]
async fn word_forms_section_shows_index_count_and_last_built_time() {
    let t = test_app_with_lang(Lang::En).await;
    {
        let conn = t.state.pool.get().unwrap();
        for (surface, lemma, display, pos, hits) in [
            ("und", "und", "und", "CCONJ", 99_999i64),
            ("häuser", "haus", "Haus", "NOUN", 12_345),
            ("ging", "gehen", "gehen", "VERB", 42),
        ] {
            conn.execute(
                "INSERT INTO lemma_index (surface_key, lemma_key, lemma_display, pos, hits, built_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
                rusqlite::params![surface, lemma, display, pos, hits],
            )
            .unwrap();
        }
    }
    let (status, _h, body) = send(router(t.state), get("/settings")).await;
    assert_eq!(status, StatusCode::OK);
    // Grouped count and relative build time instead of raw values.
    assert!(body.contains("3 mappings"), "body: {body}");
    assert!(body.contains("just now"), "body: {body}");
    assert!(body.contains("title=\"20"), "body: {body}");
    // Busy affordance for the long-running scan.
    assert!(body.contains("data-scan-form"), "body: {body}");
    assert!(body.contains("data-scan-label-busy"), "body: {body}");
    assert!(body.contains("class=\"spinner\""), "body: {body}");
}

#[tokio::test]
async fn second_concurrent_scan_is_rejected() {
    let t = test_app_with_lang(Lang::En).await;
    let _guard = t.state.try_begin_scan().expect("first scan guard");
    let (status, _h, body) = send(
        router(t.state.clone()),
        post_form("/settings/lemmatize", ""),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("already running"), "body: {body}");
}

#[tokio::test]
async fn navigation_no_longer_shows_lemmatize_tab() {
    let t = test_app().await;
    let (_s, _h, body) = send(router(t.state), get("/")).await;
    assert!(!body.contains("href=\"/lemmatize\""), "body: {body}");
    assert!(!body.contains("data-nav=\"lemmatize\""), "body: {body}");
}

struct FakeLemmatizer {
    large: bool,
    last_model: Mutex<Option<String>>,
}

impl FakeLemmatizer {
    fn new(large: bool) -> Self {
        Self {
            large,
            last_model: Mutex::new(None),
        }
    }

    fn last_model(&self) -> Option<String> {
        self.last_model.lock().unwrap().clone()
    }
}

impl Lemmatizer for FakeLemmatizer {
    fn model_name(&self) -> &str {
        "de_core_news_md"
    }

    fn large_model_available(&self) -> bool {
        self.large
    }

    fn lemmatize(&self, _records: &[(i64, String)]) -> Result<LemmatizerOutput, LemmatizerError> {
        Ok(LemmatizerOutput::default())
    }

    fn lemmatize_with(
        &self,
        model: &str,
        _records: &[(i64, String)],
    ) -> Result<LemmatizerOutput, LemmatizerError> {
        *self.last_model.lock().unwrap() = Some(model.to_string());
        Ok(LemmatizerOutput::default())
    }
}

#[tokio::test]
async fn lemmatize_page_offers_large_model_dialog_when_installed() {
    let fake = Arc::new(FakeLemmatizer::new(true));
    let mut t = test_app_with_lang(Lang::En).await;
    t.state = t.state.clone().with_lemmatizer(fake);
    let (status, _h, body) = send(router(t.state), get("/settings")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("data-model-dialog"), "body: {body}");
    assert!(body.contains("data-large-model-available=\"true\""), "body: {body}");
    assert!(body.contains("data-model-input"), "body: {body}");
    assert!(
        body.contains("data-model-choice=\"de_core_news_lg\""),
        "body: {body}"
    );
    assert!(
        body.contains("data-model-choice=\"de_core_news_md\""),
        "body: {body}"
    );
    assert!(
        body.contains("Which spaCy model should be used?"),
        "body: {body}"
    );
}

#[tokio::test]
async fn lemmatize_page_uses_small_model_without_a_dialog_when_large_is_missing() {
    let fake = Arc::new(FakeLemmatizer::new(false));
    let mut t = test_app_with_lang(Lang::En).await;
    t.state = t.state.clone().with_lemmatizer(fake);
    let (status, _h, body) = send(router(t.state), get("/settings")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body.contains("data-model-dialog"), "body: {body}");
    assert!(
        !body.contains("data-large-model-available"),
        "body: {body}"
    );
}

#[tokio::test]
async fn scan_without_a_model_choice_returns_the_dialog_when_large_is_installed() {
    let fake = Arc::new(FakeLemmatizer::new(true));
    let mut t = test_app_with_lang(Lang::En).await;
    t.state = t.state.clone().with_lemmatizer(fake.clone());
    let (status, _h, body) = send(
        router(t.state),
        post_form("/settings/lemmatize", ""),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("data-model-dialog"), "body: {body}");
    assert!(
        body.contains("aria-labelledby=\"model-dialog-title\" open>"),
        "server fallback dialog should be open: {body}"
    );
    assert_eq!(fake.last_model(), None, "scan must wait for a model choice");
}

#[tokio::test]
async fn scan_passes_the_selected_large_model_to_the_lemmatizer() {
    let fake = Arc::new(FakeLemmatizer::new(true));
    let mut t = test_app_with_lang(Lang::En).await;
    t.state = t.state.clone().with_lemmatizer(fake.clone());
    {
        let mut conn = t.state.pool.get().unwrap();
        wordbytes::services::import_text(&mut conn, "T", "Haus Baum", 150).unwrap();
    }
    let (status, _h, body) = send(
        router(t.state),
        post_form("/settings/lemmatize", "model=de_core_news_lg"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fake.last_model().as_deref(), Some("de_core_news_lg"));
    assert!(body.contains("lemmatize-result"), "body: {body}");
    assert!(body.contains("Scanned"), "body: {body}");
    assert!(
        !body.contains("aria-labelledby=\"model-dialog-title\" open>"),
        "the dialog must be closed after a model was chosen: {body}"
    );
}

#[tokio::test]
async fn scan_rejects_the_large_model_when_it_is_not_installed() {
    let fake = Arc::new(FakeLemmatizer::new(false));
    let mut t = test_app_with_lang(Lang::En).await;
    t.state = t.state.clone().with_lemmatizer(fake.clone());
    let (status, _h, body) = send(
        router(t.state),
        post_form("/settings/lemmatize", "model=de_core_news_lg"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("not installed"), "body: {body}");
    assert_eq!(fake.last_model(), None);
}

type RecordedCall = (String, Vec<(i64, String)>);

struct RecordingLemmatizer {
    calls: Mutex<Vec<RecordedCall>>,
    fail: bool,
    large: bool,
}

impl RecordingLemmatizer {
    fn new(fail: bool) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            fail,
            large: false,
        }
    }

    fn with_large(mut self) -> Self {
        self.large = true;
        self
    }

    fn calls(&self) -> Vec<RecordedCall> {
        self.calls.lock().unwrap().clone()
    }
}

impl Lemmatizer for RecordingLemmatizer {
    fn model_name(&self) -> &str {
        "de_core_news_md"
    }

    fn large_model_available(&self) -> bool {
        self.large
    }

    fn lemmatize(&self, records: &[(i64, String)]) -> Result<LemmatizerOutput, LemmatizerError> {
        self.lemmatize_with("de_core_news_md", records)
    }

    fn lemmatize_with(
        &self,
        model: &str,
        records: &[(i64, String)],
    ) -> Result<LemmatizerOutput, LemmatizerError> {
        self.calls
            .lock()
            .unwrap()
            .push((model.to_string(), records.to_vec()));
        if self.fail {
            Err(LemmatizerError::Anyhow(anyhow::anyhow!("test failure")))
        } else {
            Ok(LemmatizerOutput::default())
        }
    }
}

fn import_paste_with_lemmatize(
    title: &str,
    content: &str,
    lemmatize: &str,
) -> (String, Vec<u8>) {
    multipart_fields(&[
        ("title", "", title.as_bytes()),
        ("content", "", content.as_bytes()),
        ("target_words", "", b"150"),
        ("lemmatize", "", lemmatize.as_bytes()),
    ])
}

#[tokio::test]
async fn import_form_has_checked_lemmatize_checkbox_and_tooltip() {
    let t = test_app_with_lang(Lang::En).await;
    let (status, _h, body) = send(router(t.state), get("/texts/new")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("name=\"lemmatize\""), "body: {body}");
    assert!(body.contains("checked"), "body: {body}");
    assert!(
        body.contains("Lemmatization finds the base form of each word"),
        "body: {body}"
    );
    assert!(body.contains("Recommended: keep this on."), "body: {body}");
    assert!(body.contains("role=\"tooltip\""), "body: {body}");

    let t = test_app_with_lang(Lang::De).await;
    let (_s, _h, body) = send(router(t.state), get("/texts/new")).await;
    assert!(body.contains("Empfohlen: eingeschaltet lassen."), "body: {body}");
}

#[tokio::test]
async fn import_with_checkbox_runs_lemmatization_with_configured_model() {
    let fake = Arc::new(RecordingLemmatizer::new(false));
    let mut t = test_app_with_lang(Lang::En).await;
    t.state = t.state.clone().with_lemmatizer(fake.clone());
    {
        // An older, never-lemmatized book must not be swept up by a later
        // import's automatic lemmatization.
        let mut conn = t.state.pool.get().unwrap();
        wordbytes::services::import_text(&mut conn, "Alt", "Alte Häuser.", 150).unwrap();
    }
    let (content_type, body) = import_paste_with_lemmatize("Buch", "Die Häuser sind groß.", "true");
    let (status, _h, html) = send(
        router(t.state.clone()),
        post_multipart("/texts", &content_type, body),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Import complete"), "html: {html}");
    assert!(
        html.contains("Automatic lemmatization finished"),
        "html: {html}"
    );
    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "de_core_news_md");
    assert_eq!(calls[0].1.len(), 1);
    assert_eq!(calls[0].1[0].0, 2, "only the newly imported book is scanned");
}

#[tokio::test]
async fn import_without_lemmatize_checkbox_skips_scan() {
    let fake = Arc::new(RecordingLemmatizer::new(false));
    let mut t = test_app_with_lang(Lang::En).await;
    t.state = t.state.clone().with_lemmatizer(fake.clone());
    let (content_type, body) = import_paste_with_lemmatize("Buch", "Die Häuser sind groß.", "false");
    let (status, _h, html) = send(
        router(t.state),
        post_multipart("/texts", &content_type, body),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Import complete"), "html: {html}");
    assert!(fake.calls().is_empty());
    assert!(!html.contains("Automatic lemmatization"));
}

#[tokio::test]
async fn import_form_offers_model_dialog_when_large_model_is_installed() {
    let fake = Arc::new(RecordingLemmatizer::new(false).with_large());
    let mut t = test_app_with_lang(Lang::En).await;
    t.state = t.state.clone().with_lemmatizer(fake);
    let (status, _h, body) = send(router(t.state), get("/texts/new")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("data-large-model-available=\"true\""),
        "body: {body}"
    );
    assert!(body.contains("data-model-dialog"), "body: {body}");
    assert!(body.contains("data-model-input"), "body: {body}");
    assert!(
        body.contains("data-model-choice=\"de_core_news_lg\""),
        "body: {body}"
    );
    assert!(
        body.contains("data-model-choice=\"de_core_news_md\""),
        "body: {body}"
    );
    assert!(
        body.contains("Which spaCy model should be used?"),
        "body: {body}"
    );
}

#[tokio::test]
async fn import_without_model_choice_opens_dialog_and_does_not_import() {
    let fake = Arc::new(RecordingLemmatizer::new(false).with_large());
    let mut t = test_app_with_lang(Lang::En).await;
    t.state = t.state.clone().with_lemmatizer(fake.clone());
    let (content_type, body) = import_paste_with_lemmatize("Buch", "Die Häuser sind groß.", "true");
    let (status, _h, html) = send(
        router(t.state.clone()),
        post_multipart("/texts", &content_type, body),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        html.contains("aria-labelledby=\"model-dialog-title\" open>"),
        "dialog should open: {html}"
    );
    assert!(
        html.contains("Please choose a spaCy model to continue."),
        "html: {html}"
    );
    assert!(fake.calls().is_empty());
    let conn = t.state.pool.get().unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM texts", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0, "nothing may be imported before a model is chosen");
}

#[tokio::test]
async fn import_passes_the_chosen_model_to_the_lemmatizer() {
    for (model, expected) in [
        ("de_core_news_lg", "de_core_news_lg"),
        ("de_core_news_md", "de_core_news_md"),
    ] {
        let fake = Arc::new(RecordingLemmatizer::new(false).with_large());
        let mut t = test_app_with_lang(Lang::En).await;
        t.state = t.state.clone().with_lemmatizer(fake.clone());
        let (content_type, body) = multipart_fields(&[
            ("title", "", b"Buch"),
            ("content", "", "Die Häuser sind groß.".as_bytes()),
            ("target_words", "", b"150"),
            ("lemmatize", "", b"true"),
            ("model", "", model.as_bytes()),
        ]);
        let (status, _h, html) = send(
            router(t.state),
            post_multipart("/texts", &content_type, body),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(html.contains("Import complete"), "html: {html}");
        assert!(
            html.contains("Automatic lemmatization finished"),
            "html: {html}"
        );
        let calls = fake.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, expected);
    }
}

#[tokio::test]
async fn import_without_large_model_installed_uses_configured_model_silently() {
    let fake = Arc::new(RecordingLemmatizer::new(false));
    let mut t = test_app_with_lang(Lang::En).await;
    t.state = t.state.clone().with_lemmatizer(fake.clone());
    let (content_type, body) = import_paste_with_lemmatize("Buch", "Die Häuser sind groß.", "true");
    let (status, _h, html) = send(
        router(t.state),
        post_multipart("/texts", &content_type, body),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Import complete"), "html: {html}");
    assert!(
        !html.contains("aria-labelledby=\"model-dialog-title\" open>"),
        "html: {html}"
    );
    assert_eq!(fake.calls().len(), 1);
    assert_eq!(fake.calls()[0].0, "de_core_news_md");
}

#[tokio::test]
async fn lemmatization_failure_after_import_keeps_the_imported_book() {
    let fake = Arc::new(RecordingLemmatizer::new(true));
    let mut t = test_app_with_lang(Lang::En).await;
    t.state = t.state.clone().with_lemmatizer(fake.clone());
    let (content_type, body) = import_paste_with_lemmatize("Buch", "Die Häuser sind groß.", "true");
    let (status, _h, html) = send(
        router(t.state.clone()),
        post_multipart("/texts", &content_type, body),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Import complete"), "html: {html}");
    assert!(
        html.contains("automatic lemmatization failed"),
        "html: {html}"
    );
    let conn = t.state.pool.get().unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM texts", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1);
}
