mod common;

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use common::{
    get, multipart_fields, post_form, post_multipart, send, test_app_with_lang,
};
use wordbytes::services::lemmas::{Lemmatizer, LemmatizerError, LemmatizerOutput};
use wordbytes::i18n::Lang;
use wordbytes::web::router;

type RecordedCall = (String, Vec<(i64, String)>);

/// Shared stub for every lemmatize flow: records the model each call was made
/// with (and the records it was given), and lets a case toggle whether the
/// large model is installed and whether lemmatization fails.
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

/// A fresh English app whose lemmatizer is the given stub.
async fn app_with_lemmatizer(fake: Arc<RecordingLemmatizer>) -> common::TestApp {
    let mut t = test_app_with_lang(Lang::En).await;
    t.state = t.state.clone().with_lemmatizer(fake.clone());
    t
}

fn lemmatizer(large: bool, fail: bool) -> Arc<RecordingLemmatizer> {
    let stub = RecordingLemmatizer::new(fail);
    Arc::new(if large { stub.with_large() } else { stub })
}

fn text_count(t: &common::TestApp) -> i64 {
    let conn = t.state.pool.get().unwrap();
    conn.query_row("SELECT COUNT(*) FROM texts", [], |row| row.get(0))
        .unwrap()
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

// Merged from: lemmatize_url_redirects_to_settings_word_forms_section,
// settings_word_forms_section_renders_in_german,
// word_forms_section_shows_index_count_and_last_built_time,
// navigation_no_longer_shows_lemmatize_tab.
#[tokio::test]
async fn settings_word_forms_redirect_render_and_navigation() {
    // English: redirect target, empty-section render, then the same section
    // after seeding the index (count, last-built, busy affordance).
    let case = "word-forms-en";
    let t = test_app_with_lang(Lang::En).await;
    let (status, headers, _body) = send(router(t.state.clone()), get("/lemmatize")).await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{case}: redirect status");
    assert_eq!(headers["location"], "/settings#word-forms", "{case}: redirect target");

    let (status, _h, body) = send(router(t.state.clone()), get("/settings")).await;
    assert_eq!(status, StatusCode::OK, "{case}: settings status");
    for needle in ["Word forms", "Scan all books", "0 mappings", "de_core_news_md"] {
        assert!(body.contains(needle), "{case}: missing {needle:?}: {body}");
    }
    assert!(!body.contains("pip install"), "{case}: setup instructions removed: {body}");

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
    let (_s, _h, body) = send(router(t.state.clone()), get("/settings")).await;
    // Grouped count and relative build time instead of raw values.
    for needle in [
        "3 mappings",
        "just now",
        "title=\"20",
        // Busy affordance for the long-running scan.
        "data-scan-form",
        "data-scan-label-busy",
        "class=\"spinner\"",
    ] {
        assert!(body.contains(needle), "{case}: missing {needle:?} after seeding: {body}");
    }

    // German: the section renders in German and the home navigation has no
    // Lemmatize tab (checked on the German app, as before).
    let case = "word-forms-de";
    let t = test_app_with_lang(Lang::De).await;
    let (_s, _h, body) = send(router(t.state.clone()), get("/settings")).await;
    for needle in ["Wortformen", "Alle Bücher scannen", "Zuordnungen"] {
        assert!(body.contains(needle), "{case}: missing {needle:?}: {body}");
    }
    let (_s, _h, body) = send(router(t.state), get("/")).await;
    assert!(!body.contains("href=\"/lemmatize\""), "{case}: nav link removed: {body}");
    assert!(!body.contains("data-nav=\"lemmatize\""), "{case}: nav tab removed: {body}");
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

// Merged from: lemmatize_page_offers_large_model_dialog_when_installed,
// lemmatize_page_uses_small_model_without_a_dialog_when_large_is_missing,
// scan_without_a_model_choice_returns_the_dialog_when_large_is_installed,
// scan_passes_the_selected_large_model_to_the_lemmatizer,
// scan_rejects_the_large_model_when_it_is_not_installed.
#[tokio::test]
async fn settings_scan_model_dialog_matrix() {
    enum Request {
        SettingsPage,
        Scan(Option<&'static str>),
    }
    struct Case {
        name: &'static str,
        large: bool,
        seed_book: bool,
        request: Request,
        dialog_open: Option<bool>,
        expected_model: Option<&'static str>,
        contains: &'static [&'static str],
        not_contains: &'static [&'static str],
    }
    let cases = [
        Case {
            name: "settings-page-large-installed",
            large: true,
            seed_book: false,
            request: Request::SettingsPage,
            dialog_open: None,
            expected_model: None,
            contains: &[
                "data-model-dialog",
                "data-large-model-available=\"true\"",
                "data-model-input",
                "data-model-choice=\"de_core_news_lg\"",
                "data-model-choice=\"de_core_news_md\"",
                "Which spaCy model should be used?",
            ],
            not_contains: &[],
        },
        Case {
            name: "settings-page-large-missing",
            large: false,
            seed_book: false,
            request: Request::SettingsPage,
            dialog_open: None,
            expected_model: None,
            contains: &[],
            not_contains: &["data-model-dialog", "data-large-model-available"],
        },
        Case {
            name: "scan-no-choice-large-installed",
            large: true,
            seed_book: false,
            request: Request::Scan(None),
            dialog_open: Some(true),
            expected_model: None,
            contains: &["data-model-dialog"],
            not_contains: &[],
        },
        Case {
            name: "scan-chosen-large-model",
            large: true,
            seed_book: true,
            request: Request::Scan(Some("de_core_news_lg")),
            dialog_open: Some(false),
            expected_model: Some("de_core_news_lg"),
            contains: &["lemmatize-result", "Scanned"],
            not_contains: &[],
        },
        Case {
            name: "scan-chosen-large-model-not-installed",
            large: false,
            seed_book: false,
            request: Request::Scan(Some("de_core_news_lg")),
            dialog_open: None,
            expected_model: None,
            contains: &["not installed"],
            not_contains: &[],
        },
    ];

    for case in cases {
        let fake = lemmatizer(case.large, false);
        let t = app_with_lemmatizer(fake.clone()).await;
        if case.seed_book {
            let mut conn = t.state.pool.get().unwrap();
            wordbytes::services::import_text(&mut conn, "T", "Haus Baum", 150).unwrap();
        }
        let request = match case.request {
            Request::SettingsPage => get("/settings"),
            Request::Scan(None) => post_form("/settings/lemmatize", ""),
            Request::Scan(Some(model)) => {
                post_form("/settings/lemmatize", &format!("model={model}"))
            }
        };
        let (status, _h, body) = send(router(t.state), request).await;
        assert_eq!(status, StatusCode::OK, "{}: status", case.name);
        for needle in case.contains {
            assert!(body.contains(needle), "{}: missing {needle:?}: {body}", case.name);
        }
        for needle in case.not_contains {
            assert!(!body.contains(needle), "{}: must not contain {needle:?}: {body}", case.name);
        }
        if let Some(open) = case.dialog_open {
            let needle = "aria-labelledby=\"model-dialog-title\" open>";
            assert_eq!(
                body.contains(needle),
                open,
                "{}: dialog should {}be open: {body}",
                case.name,
                if open { "" } else { "not " }
            );
        }
        match case.expected_model {
            Some(model) => {
                let calls = fake.calls();
                assert_eq!(calls.len(), 1, "{}: exactly one call: {calls:?}", case.name);
                assert_eq!(calls[0].0, model, "{}: model passed to lemmatizer", case.name);
            }
            None => assert!(
                fake.calls().is_empty(),
                "{}: no lemmatizer call expected: {:?}",
                case.name,
                fake.calls()
            ),
        }
    }
}

// Merged from: import_form_has_checked_lemmatize_checkbox_and_tooltip,
// import_without_lemmatize_checkbox_skips_scan.
#[tokio::test]
async fn import_lemmatize_checkbox_form_and_skip_without_it() {
    let case = "import-form-en";
    let fake = lemmatizer(false, false);
    let t = app_with_lemmatizer(fake.clone()).await;
    let (status, _h, body) = send(router(t.state.clone()), get("/texts/new")).await;
    assert_eq!(status, StatusCode::OK, "{case}: form status");
    for needle in [
        "name=\"lemmatize\"",
        "checked",
        "Lemmatization finds the base form of each word",
        "Recommended: keep this on.",
        "role=\"tooltip\"",
    ] {
        assert!(body.contains(needle), "{case}: missing {needle:?}: {body}");
    }

    // Same app, distinct title: without the checkbox the scan is skipped.
    let case = "import-without-checkbox";
    let (content_type, body) = import_paste_with_lemmatize(
        "OhneLemmatisierung",
        "Die Häuser sind groß.",
        "false",
    );
    let (status, _h, html) = send(
        router(t.state.clone()),
        post_multipart("/texts", &content_type, body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{case}: status");
    assert!(html.contains("Import complete"), "{case}: html: {html}");
    assert!(fake.calls().is_empty(), "{case}: no lemmatizer call expected");
    assert!(!html.contains("Automatic lemmatization"), "{case}: html: {html}");

    // German tooltip text, on its own German app as before.
    let case = "import-form-de";
    let t = test_app_with_lang(Lang::De).await;
    let (_s, _h, body) = send(router(t.state), get("/texts/new")).await;
    assert!(
        body.contains("Empfohlen: eingeschaltet lassen."),
        "{case}: missing German tooltip: {body}"
    );
}

// Merged from: import_form_offers_model_dialog_when_large_model_is_installed,
// import_without_model_choice_opens_dialog_and_does_not_import,
// import_passes_the_chosen_model_to_the_lemmatizer,
// import_without_large_model_installed_uses_configured_model_silently,
// import_with_checkbox_runs_lemmatization_with_configured_model (its
// older-book assertion is the silent-configured case below),
// lemmatization_failure_after_import_keeps_the_imported_book.
#[tokio::test]
async fn import_model_dialog_matrix() {
    enum Request {
        FormPage,
        Import {
            lemmatize: &'static str,
            model: Option<&'static str>,
        },
    }
    struct Case {
        name: &'static str,
        title: &'static str,
        large: bool,
        fail: bool,
        seed_older_book: bool,
        request: Request,
        dialog_open: Option<bool>,
        expected_model: Option<&'static str>,
        expected_first_record_id: Option<i64>,
        expected_text_count: i64,
        contains: &'static [&'static str],
        not_contains: &'static [&'static str],
    }
    let cases = [
        Case {
            name: "import-form-large-installed",
            title: "FormCase",
            large: true,
            fail: false,
            seed_older_book: false,
            request: Request::FormPage,
            dialog_open: None,
            expected_model: None,
            expected_first_record_id: None,
            expected_text_count: 0,
            contains: &[
                "data-large-model-available=\"true\"",
                "data-model-dialog",
                "data-model-input",
                "data-model-choice=\"de_core_news_lg\"",
                "data-model-choice=\"de_core_news_md\"",
                "Which spaCy model should be used?",
            ],
            not_contains: &[],
        },
        Case {
            name: "import-no-choice-opens-dialog",
            title: "NoChoiceBook",
            large: true,
            fail: false,
            seed_older_book: false,
            request: Request::Import {
                lemmatize: "true",
                model: None,
            },
            dialog_open: Some(true),
            expected_model: None,
            expected_first_record_id: None,
            expected_text_count: 0,
            contains: &["Please choose a spaCy model to continue."],
            not_contains: &[],
        },
        Case {
            name: "import-chosen-large-model",
            title: "ChosenLargeBook",
            large: true,
            fail: false,
            seed_older_book: false,
            request: Request::Import {
                lemmatize: "true",
                model: Some("de_core_news_lg"),
            },
            dialog_open: None,
            expected_model: Some("de_core_news_lg"),
            expected_first_record_id: None,
            expected_text_count: 1,
            contains: &["Import complete", "Automatic lemmatization finished"],
            not_contains: &[],
        },
        Case {
            name: "import-chosen-medium-model",
            title: "ChosenMediumBook",
            large: true,
            fail: false,
            seed_older_book: false,
            request: Request::Import {
                lemmatize: "true",
                model: Some("de_core_news_md"),
            },
            dialog_open: None,
            expected_model: Some("de_core_news_md"),
            expected_first_record_id: None,
            expected_text_count: 1,
            contains: &["Import complete", "Automatic lemmatization finished"],
            not_contains: &[],
        },
        // No large model installed: the configured model is used silently.
        // An older, never-lemmatized book must not be swept up by this
        // import's automatic lemmatization, so only the new book (id 2)
        // may appear in the recorded call.
        Case {
            name: "import-silent-configured-model",
            title: "SilentConfiguredBook",
            large: false,
            fail: false,
            seed_older_book: true,
            request: Request::Import {
                lemmatize: "true",
                model: None,
            },
            dialog_open: Some(false),
            expected_model: Some("de_core_news_md"),
            expected_first_record_id: Some(2),
            expected_text_count: 2,
            contains: &["Import complete", "Automatic lemmatization finished"],
            not_contains: &[],
        },
        Case {
            name: "import-failure-keeps-book",
            title: "FailureBook",
            large: false,
            fail: true,
            seed_older_book: false,
            request: Request::Import {
                lemmatize: "true",
                model: None,
            },
            dialog_open: None,
            expected_model: Some("de_core_news_md"),
            expected_first_record_id: None,
            expected_text_count: 1,
            contains: &["Import complete", "automatic lemmatization failed"],
            not_contains: &[],
        },
    ];

    for case in cases {
        let fake = lemmatizer(case.large, case.fail);
        let t = app_with_lemmatizer(fake.clone()).await;
        if case.seed_older_book {
            let mut conn = t.state.pool.get().unwrap();
            wordbytes::services::import_text(&mut conn, "Alt", "Alte Häuser.", 150).unwrap();
        }
        let (status, _h, html) = match case.request {
            Request::FormPage => send(router(t.state.clone()), get("/texts/new")).await,
            Request::Import { lemmatize, model } => {
                let mut fields: Vec<(&str, &str, &[u8])> = vec![
                    ("title", "", case.title.as_bytes()),
                    ("content", "", "Die Häuser sind groß.".as_bytes()),
                    ("target_words", "", b"150"),
                    ("lemmatize", "", lemmatize.as_bytes()),
                ];
                if let Some(model) = model {
                    fields.push(("model", "", model.as_bytes()));
                }
                let (content_type, body) = multipart_fields(&fields);
                send(
                    router(t.state.clone()),
                    post_multipart("/texts", &content_type, body),
                )
                .await
            }
        };
        assert_eq!(status, StatusCode::OK, "{}: status", case.name);
        for needle in case.contains {
            assert!(html.contains(needle), "{}: missing {needle:?}: {html}", case.name);
        }
        for needle in case.not_contains {
            assert!(!html.contains(needle), "{}: must not contain {needle:?}: {html}", case.name);
        }
        if let Some(open) = case.dialog_open {
            let needle = "aria-labelledby=\"model-dialog-title\" open>";
            assert_eq!(
                html.contains(needle),
                open,
                "{}: dialog should {}be open: {html}",
                case.name,
                if open { "" } else { "not " }
            );
        }
        match case.expected_model {
            Some(model) => {
                let calls = fake.calls();
                assert_eq!(calls.len(), 1, "{}: exactly one call: {calls:?}", case.name);
                assert_eq!(calls[0].0, model, "{}: model passed to lemmatizer", case.name);
                if let Some(record_id) = case.expected_first_record_id {
                    assert_eq!(
                        calls[0].1.len(),
                        1,
                        "{}: only the newly imported book is scanned",
                        case.name
                    );
                    assert_eq!(
                        calls[0].1[0].0, record_id,
                        "{}: recorded book id",
                        case.name
                    );
                }
            }
            None => assert!(
                fake.calls().is_empty(),
                "{}: no lemmatizer call expected: {:?}",
                case.name,
                fake.calls()
            ),
        }
        assert_eq!(
            text_count(&t),
            case.expected_text_count,
            "{}: imported text count",
            case.name
        );
    }
}
