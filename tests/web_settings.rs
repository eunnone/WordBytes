mod common;

use axum::http::StatusCode;
use common::{get, post_form, seed_terms, send, send_bytes, test_app_with_lang};
use wordbytes::i18n::Lang;
use wordbytes::models::Status;
use wordbytes::web::router;

// Merged from: english_is_the_default_ui_language (the English case,
// including its vocabulary/stats/settings pages),
// german_mode_keeps_german_status_labels,
// english_mode_uses_english_status_labels.
#[tokio::test]
async fn ui_language_labels_are_localized_in_english_and_german() {
    struct Case {
        name: &'static str,
        lang: Lang,
        home_contains: &'static [&'static str],
        home_not_contains: &'static [&'static str],
        status_labels: &'static [&'static str],
        check_english_pages: bool,
    }
    let cases = [
        Case {
            name: "english",
            lang: Lang::En,
            home_contains: &["Library", "Vocabulary", "Statistics", "Settings"],
            home_not_contains: &["Bibliothek"],
            status_labels: &["Unknown", "Learning", "Known", "Ignored"],
            check_english_pages: true,
        },
        Case {
            name: "german",
            lang: Lang::De,
            home_contains: &["Bibliothek"],
            home_not_contains: &[],
            status_labels: &["Unbekannt", "Lernend", "Bekannt", "Ignoriert"],
            check_english_pages: false,
        },
    ];

    for case in cases {
        // One fresh app per language: the language lives in shared app state.
        let t = test_app_with_lang(case.lang).await;
        let (status, _h, body) = send(router(t.state.clone()), get("/")).await;
        assert_eq!(status, StatusCode::OK, "{}: home status", case.name);
        for needle in case.home_contains {
            assert!(body.contains(needle), "{}: home missing {needle:?}: {body}", case.name);
        }
        for needle in case.home_not_contains {
            assert!(!body.contains(needle), "{}: home must not contain {needle:?}: {body}", case.name);
        }

        let (_s, _h, body) = send(router(t.state.clone()), get("/vocabulary/new")).await;
        for needle in case.status_labels {
            assert!(body.contains(needle), "{}: missing status label {needle:?}: {body}", case.name);
        }

        if case.check_english_pages {
            let case_name = "english-pages";
            let (_s, _h, body) = send(router(t.state.clone()), get("/vocabulary")).await;
            assert!(body.contains("No vocabulary found"), "{case_name}: body: {body}");

            let (_s, _h, body) = send(router(t.state.clone()), get("/stats")).await;
            assert!(body.contains("Words read"), "{case_name}: body: {body}");
            assert!(body.contains("Vocabulary by status"), "{case_name}: body: {body}");

            let (_s, _h, body) = send(router(t.state.clone()), get("/settings")).await;
            assert!(body.contains("Language"), "{case_name}: body: {body}");
            assert!(body.contains("English"), "{case_name}: body: {body}");
            assert!(body.contains("Deutsch"), "{case_name}: body: {body}");
        }
    }
}

// Merged from: switching_language_persists_and_updates_every_page,
// unknown_language_is_rejected. One app, sequenced: the rejected unknown
// language must not disturb the later switch.
#[tokio::test]
async fn switching_language_persists_across_pages_and_unknown_language_is_rejected() {
    let t = test_app_with_lang(Lang::En).await;

    let case = "unknown-language";
    let (status, _h, body) =
        send(router(t.state.clone()), post_form("/settings/language", "lang=fr")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{case}: status");
    assert!(body.contains("Unknown language"), "{case}: body: {body}");

    let case = "switch-to-german";
    let (status, headers, _) = send(
        router(t.state.clone()),
        post_form("/settings/language", "lang=de"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{case}: status");
    assert_eq!(headers["location"], "/settings", "{case}: redirect");

    let (_s, _h, body) = send(router(t.state.clone()), get("/settings")).await;
    assert!(body.contains("Einstellungen"), "{case}: settings page: {body}");
    assert!(body.contains("Sprache"), "{case}: settings page: {body}");

    let (_s, _h, body) = send(router(t.state.clone()), get("/")).await;
    assert!(body.contains("Bibliothek"), "{case}: home page: {body}");
    assert!(body.contains("Text importieren"), "{case}: home page: {body}");

    {
        let conn = t.state.pool.get().unwrap();
        let stored: String = conn
            .query_row("SELECT value FROM settings WHERE key='language'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(stored, "de", "{case}: stored language");
    }

    let case = "switch-back-to-english";
    let (_s, _h, _) = send(
        router(t.state.clone()),
        post_form("/settings/language", "lang=en"),
    )
    .await;
    let (_s, _h, body) = send(router(t.state), get("/")).await;
    assert!(body.contains("Library"), "{case}: home page: {body}");
}

#[tokio::test]
async fn shortcut_defaults_and_custom_values_persist() {
    let t = test_app_with_lang(Lang::En).await;
    let (_s, _h, body) = send(router(t.state.clone()), get("/settings")).await;
    for expected in [
        "name=\"unknown\" maxlength=\"1\" value=\"u\"",
        "name=\"learning\" maxlength=\"1\" value=\"l\"",
        "name=\"known\" maxlength=\"1\" value=\"k\"",
        "name=\"ignored\" maxlength=\"1\" value=\"x\"",
        "name=\"translate\" maxlength=\"1\" value=\"t\"",
    ] {
        assert!(body.contains(expected), "missing {expected}: {body}");
    }

    let (status, headers, _) = send(
        router(t.state.clone()),
        post_form(
            "/settings/shortcuts",
            "unknown=u&learning=l&known=k&ignored=i&translate=r&lookup=off",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/settings");

    let (_s, _h, body) = send(router(t.state.clone()), get("/settings")).await;
    for expected in [
        "value=\"u\"",
        "value=\"l\"",
        "value=\"k\"",
        "value=\"i\"",
        "value=\"r\"",
    ] {
        assert!(body.contains(expected), "missing {expected}: {body}");
    }

    let (_s, _h, body) = send(router(t.state.clone()), get("/vocabulary")).await;
    assert!(body.contains("data-unknown=\"u\""));
    assert!(body.contains("data-learning=\"l\""));
    assert!(body.contains("data-known=\"k\""));
    assert!(body.contains("data-ignored=\"i\""));
    assert!(body.contains("data-translate=\"r\""));

    let conn = t.state.pool.get().unwrap();
    let stored: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key='shortcut_known'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, "k");
    let translate_stored: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key='shortcut_translate'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(translate_stored, "r");
}

// Merged from: duplicate_and_reserved_shortcuts_are_rejected,
// invalid_quick_lookup_shortcut_is_rejected. Every case is rejected without
// persisting, so they share one app; the defaults are checked at the end.
#[tokio::test]
async fn invalid_shortcut_inputs_are_rejected_without_persisting() {
    let t = test_app_with_lang(Lang::En).await;

    let cases: [(&str, &str, &str); 4] = [
        (
            "duplicate-status-shortcuts",
            "unknown=1&learning=1&known=3&ignored=4",
            "different key",
        ),
        (
            "reserved-shortcut",
            "unknown=n&learning=2&known=3&ignored=4",
            "reserved",
        ),
        (
            "duplicate-translate-shortcut",
            "unknown=u&learning=l&known=k&ignored=i&translate=u&lookup=off",
            "different key",
        ),
        (
            "invalid-quick-lookup",
            "unknown=1&learning=2&known=3&ignored=4&lookup=bogus",
            "letter or digit",
        ),
    ];
    for (name, form, expected_error) in cases {
        let (status, _h, body) = send(
            router(t.state.clone()),
            post_form("/settings/shortcuts", form),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{name}: status");
        assert!(
            body.contains(expected_error),
            "{name}: expected {expected_error:?}: {body}"
        );
    }

    let case = "defaults-kept-after-rejections";
    let (_s, _h, body) = send(router(t.state), get("/settings")).await;
    for needle in ["value=\"u\"", "value=\"l\"", "value=\"t\"", "value=\"off\""] {
        assert!(body.contains(needle), "{case}: missing {needle:?}: {body}");
    }
}

#[tokio::test]
async fn settings_page_offers_a_database_backup() {
    let t = test_app_with_lang(Lang::En).await;
    let (status, _h, body) = send(router(t.state), get("/settings")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Download"), "body: {body}");
    assert_eq!(body.matches("/settings/backup").count(), 1, "body: {body}");
}

#[tokio::test]
async fn settings_page_offers_system_light_and_dark_themes() {
    let t = test_app_with_lang(Lang::En).await;
    let (status, _h, body) = send(router(t.state), get("/settings")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Appearance"), "body: {body}");
    assert!(body.contains("data-theme-choice"));
    for value in ["system", "light", "dark"] {
        assert!(
            body.contains(&format!("name=\"theme\" value=\"{value}\"")),
            "missing theme {value}: {body}"
        );
    }
}

#[tokio::test]
async fn settings_page_shows_diagnostics_and_key_capture_hints() {
    let t = test_app_with_lang(Lang::En).await;
    let (status, _h, body) = send(router(t.state.clone()), get("/settings")).await;
    assert_eq!(status, StatusCode::OK);
    // Language applies instantly now; Save is only the no-JS fallback.
    assert!(body.contains("data-instant-language"), "body: {body}");
    assert!(body.contains("Applies immediately."), "body: {body}");
    assert!(body.contains("<noscript>"), "body: {body}");
    // Shortcut fields are key-capture widgets with an explanation.
    assert!(body.contains("data-key-capture"), "body: {body}");
    assert!(
        body.contains("Click a box, then press a key."),
        "body: {body}"
    );
    // Diagnostics card: version, database, lemmatizer configuration.
    assert!(body.contains("About and diagnostics"), "body: {body}");
    assert!(body.contains(env!("CARGO_PKG_VERSION")), "body: {body}");
    assert!(body.contains("test.db"), "body: {body}");
    // The single download button sits in the database row, after the path.
    let db_at = body.find("test.db").unwrap();
    let download_at = body.find("/settings/backup").unwrap();
    assert!(db_at < download_at, "body: {body}");
    assert!(!body.contains("Temp directory"), "body: {body}");
    assert!(!body.contains("data/tmp"), "body: {body}");
    assert!(body.contains("Python"), "body: {body}");
    assert!(body.contains("de_core_news_md"), "body: {body}");
    assert!(body.contains("Embedded script"), "body: {body}");
}

#[tokio::test]
async fn backup_download_is_a_consistent_sqlite_copy() {
    let t = test_app_with_lang(Lang::En).await;
    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('backup_probe', 'yes')",
            [],
        )
        .unwrap();
    }

    let (status, headers, bytes) = send_bytes(router(t.state), get("/settings/backup")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers["content-type"].to_str().unwrap().contains("sqlite"));
    assert!(headers["content-disposition"]
        .to_str()
        .unwrap()
        .contains("wordbytes-backup-"));
    assert!(bytes.starts_with(b"SQLite format 3\0"));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("backup.db");
    std::fs::write(&path, &bytes).unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    let probe: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key='backup_probe'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(probe, "yes");
}

#[tokio::test]
async fn quick_lookup_shortcut_defaults_persists_and_can_be_disabled() {
    let t = test_app_with_lang(Lang::En).await;
    let (_s, _h, body) = send(router(t.state.clone()), get("/settings")).await;
    assert!(body.contains("name=\"lookup\""), "body: {body}");
    assert!(body.contains("data-modifier-value"), "body: {body}");
    assert!(body.contains("data-modifier-capture"), "body: {body}");
    assert!(body.contains("value=\"off\""), "body: {body}");

    let (status, _h, _) = send(
        router(t.state.clone()),
        post_form(
            "/settings/shortcuts",
            "unknown=u&learning=l&known=k&ignored=i&lookup=right_ctrl",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);

    let (_s, _h, body) = send(router(t.state.clone()), get("/settings")).await;
    assert!(body.contains("value=\"right_ctrl\""), "body: {body}");
    assert!(body.contains("Right Ctrl"), "body: {body}");

    let (_s, _h, body) = send(router(t.state.clone()), get("/vocabulary")).await;
    assert!(body.contains("data-lookup=\"right_ctrl\""), "body: {body}");

    let (status, _h, _) = send(
        router(t.state.clone()),
        post_form(
            "/settings/shortcuts",
            "unknown=u&learning=l&known=k&ignored=i&lookup=off",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (_s, _h, body) = send(router(t.state.clone()), get("/settings")).await;
    assert!(body.contains("value=\"off\""), "body: {body}");

    let conn = t.state.pool.get().unwrap();
    let stored: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key='shortcut_lookup'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, "off");
}

#[tokio::test]
async fn hover_meaning_defaults_on_and_persists_when_toggled() {
    let t = test_app_with_lang(Lang::En).await;
    let (_s, _h, body) = send(router(t.state.clone()), get("/settings")).await;
    assert!(body.contains("Show meaning on hover"), "body: {body}");
    assert!(
        body.contains("value=\"true\" checked data-hover-meaning-toggle"),
        "hover meaning should default to on: {body}"
    );

    // An unchecked checkbox sends no field: that is the off state.
    let (status, headers, _) = send(
        router(t.state.clone()),
        post_form("/settings/hover-meaning", ""),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/settings");

    let (_s, _h, body) = send(router(t.state.clone()), get("/settings")).await;
    assert!(
        body.contains("value=\"true\" data-hover-meaning-toggle"),
        "hover meaning should stay off: {body}"
    );
    assert!(
        !body.contains("checked data-hover-meaning-toggle"),
        "body: {body}"
    );

    let conn = t.state.pool.get().unwrap();
    let stored: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key='reader_hover_meaning'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, "0");

    let (status, _h, _) = send(
        router(t.state.clone()),
        post_form("/settings/hover-meaning", "hover_meaning=true"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (_s, _h, body) = send(router(t.state), get("/settings")).await;
    assert!(
        body.contains("value=\"true\" checked data-hover-meaning-toggle"),
        "hover meaning should be back on: {body}"
    );
}

#[tokio::test]
async fn dictionary_template_defaults_validates_and_updates_lookup_links() {
    let t = test_app_with_lang(Lang::En).await;
    seed_terms(&t, &[("Übung", "", None, Status::Unknown)]).await;

    let (_s, _h, body) = send(router(t.state.clone()), get("/settings")).await;
    assert!(
        body.contains("https://www.dict.cc/?s={WORD}"),
        "default dictionary template missing: {body}"
    );
    assert!(
        body.contains("data-dictionary-templates data-max-templates=\"5\""),
        "dictionary template list missing: {body}"
    );
    assert!(
        body.contains("name=\"dictionary_active\" value=\"0\" checked"),
        "default template should be active: {body}"
    );
    assert!(
        body.contains("data-dictionary-row-template"),
        "add-template row template missing: {body}"
    );
    assert!(
        body.contains("data-dictionary-add"),
        "add-template button missing: {body}"
    );

    let (_s, _h, body) = send(router(t.state.clone()), get("/vocabulary")).await;
    assert!(
        body.contains("href=\"https://www.dict.cc/?s=%C3%9Cbung\""),
        "default lookup link missing: {body}"
    );

    let (status, headers, _) = send(
        router(t.state.clone()),
        post_form(
            "/settings/dictionary",
            "dictionary_template=https%3A%2F%2Fexample.org%2F%3Fq%3D%7BWORD%7D",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/settings");

    let (_s, _h, body) = send(router(t.state.clone()), get("/vocabulary")).await;
    assert!(
        body.contains("href=\"https://example.org/?q=%C3%9Cbung\""),
        "custom lookup link missing: {body}"
    );

    // Missing the placeholder: redisplays the form with an error and keeps
    // the previously saved template.
    let (status, _h, body) = send(
        router(t.state.clone()),
        post_form(
            "/settings/dictionary",
            "dictionary_template=https%3A%2F%2Fexample.org%2Fsearch",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("placeholder {WORD}"), "body: {body}");
    assert!(
        body.contains("value=\"https://example.org/search\""),
        "submitted invalid value should stay in the field: {body}"
    );
    let (_s, _h, body) = send(router(t.state.clone()), get("/vocabulary")).await;
    assert!(body.contains("href=\"https://example.org/?q=%C3%9Cbung\""));

    // Unsafe schemes are rejected too.
    let (status, _h, body) = send(
        router(t.state.clone()),
        post_form(
            "/settings/dictionary",
            "dictionary_template=javascript%3Aalert%28%7BWORD%7D%29",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("http:// or https://"), "body: {body}");

    // Blank restores the default.
    let (status, _h, _) = send(
        router(t.state.clone()),
        post_form("/settings/dictionary", "dictionary_template="),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (_s, _h, body) = send(router(t.state), get("/vocabulary")).await;
    assert!(body.contains("href=\"https://www.dict.cc/?s=%C3%9Cbung\""));
}

#[tokio::test]
async fn multiple_dictionary_templates_choose_the_active_lookup_link() {
    let t = test_app_with_lang(Lang::En).await;
    seed_terms(&t, &[("Übung", "", None, Status::Unknown)]).await;

    let first = "https%3A%2F%2Fexample.org%2F%3Fq%3D%7BWORD%7D";
    let second = "https%3A%2F%2Fexample.net%2F%3Fw%3D%7BWORD%7D";
    let body = format!(
        "dictionary_template={first}&dictionary_template={second}&dictionary_active=1"
    );
    let (status, headers, _) = send(
        router(t.state.clone()),
        post_form("/settings/dictionary", &body),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/settings");

    let (_s, _h, settings_body) = send(router(t.state.clone()), get("/settings")).await;
    assert!(
        settings_body.contains("value=\"https://example.org/?q={WORD}\""),
        "first template missing: {settings_body}"
    );
    assert!(
        settings_body.contains("value=\"https://example.net/?w={WORD}\""),
        "second template missing: {settings_body}"
    );
    assert!(
        settings_body.contains("name=\"dictionary_active\" value=\"1\" checked"),
        "second template should be active: {settings_body}"
    );

    let (_s, _h, body) = send(router(t.state.clone()), get("/vocabulary")).await;
    assert!(
        body.contains("href=\"https://example.net/?w=%C3%9Cbung\""),
        "active lookup link missing: {body}"
    );

    // Switching the active radio uses the first template again without
    // changing the saved list.
    let body = format!(
        "dictionary_template={first}&dictionary_template={second}&dictionary_active=0"
    );
    let (status, _, _) = send(
        router(t.state.clone()),
        post_form("/settings/dictionary", &body),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (_s, _h, body) = send(router(t.state.clone()), get("/vocabulary")).await;
    assert!(body.contains("href=\"https://example.org/?q=%C3%9Cbung\""));

    let conn = t.state.pool.get().unwrap();
    let stored_list: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key='dictionary_templates'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        stored_list,
        "https://example.org/?q={WORD}\nhttps://example.net/?w={WORD}"
    );
    let stored_active: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key='dictionary_template'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored_active, "https://example.org/?q={WORD}");
    drop(conn);

    // Blank rows are dropped and an active blank row falls back to the first
    // remaining template.
    let body = format!(
        "dictionary_template=&dictionary_template={second}&dictionary_template=&dictionary_active=0"
    );
    let (status, _, _) = send(
        router(t.state.clone()),
        post_form("/settings/dictionary", &body),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (_s, _h, body) = send(router(t.state.clone()), get("/vocabulary")).await;
    assert!(
        body.contains("href=\"https://example.net/?w=%C3%9Cbung\""),
        "blank active row should fall back to the only template: {body}"
    );
    let (_s, _h, settings_body) = send(router(t.state.clone()), get("/settings")).await;
    assert_eq!(
        settings_body
            .matches("name=\"dictionary_template\" value=\"https://")
            .count(),
        1,
        "blank rows must not be saved: {settings_body}"
    );

    // Six non-empty templates are rejected and the previous configuration
    // remains active.
    let mut too_many = String::new();
    for index in 0..6 {
        if !too_many.is_empty() {
            too_many.push('&');
        }
        too_many.push_str(&format!(
            "dictionary_template=https%3A%2F%2Fexample.org%2F{index}%3Fq%3D%7BWORD%7D"
        ));
    }
    too_many.push_str("&dictionary_active=0");
    let (status, _h, error_body) = send(
        router(t.state.clone()),
        post_form("/settings/dictionary", &too_many),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        error_body.contains("up to 5 dictionary templates"),
        "too-many error missing: {error_body}"
    );
    assert!(
        error_body.contains("https://example.org/5?q={WORD}"),
        "draft row missing after too-many error: {error_body}"
    );
    let (_s, _h, body) = send(router(t.state.clone()), get("/vocabulary")).await;
    assert!(body.contains("href=\"https://example.net/?w=%C3%9Cbung\""));

    // Exactly five templates are accepted and hide the add button.
    let mut five = String::new();
    for index in 0..5 {
        if !five.is_empty() {
            five.push('&');
        }
        five.push_str(&format!(
            "dictionary_template=https%3A%2F%2Fexample.org%2F{index}%3Fq%3D%7BWORD%7D"
        ));
    }
    five.push_str("&dictionary_active=4");
    let (status, _, _) = send(
        router(t.state.clone()),
        post_form("/settings/dictionary", &five),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (_s, _h, settings_body) = send(router(t.state), get("/settings")).await;
    assert_eq!(
        settings_body
            .matches("name=\"dictionary_template\" value=\"https://")
            .count(),
        5,
        "five template rows expected: {settings_body}"
    );
    assert!(
        settings_body.contains("data-dictionary-add hidden"),
        "add button should be hidden at the limit: {settings_body}"
    );
    assert!(
        settings_body.contains("name=\"dictionary_active\" value=\"4\" checked"),
        "fifth template should be active: {settings_body}"
    );
}

#[tokio::test]
async fn stretch_multiplier_defaults_validates_and_persists() {
    let t = test_app_with_lang(Lang::En).await;
    seed_terms(
        &t,
        &[
            ("Haus", "", Some(10), Status::Known),
            ("Baum", "", Some(20), Status::Known),
        ],
    )
    .await;

    let (_s, _h, body) = send(router(t.state.clone()), get("/settings")).await;
    assert!(body.contains("Violet underline"), "body: {body}");
    assert!(
        body.contains("name=\"multiplier\" min=\"0\" max=\"10\" step=\"0.1\" value=\"2\""),
        "default multiplier should be 2: {body}"
    );
    assert!(
        body.contains("2 known base words → words up to rank 4"),
        "preview missing: {body}"
    );

    // More than one decimal digit and out-of-range values are rejected.
    for invalid in ["11", "10.1", "-1", "abc", "2.55", "2.", ".5"] {
        let (status, _h, body) = send(
            router(t.state.clone()),
            post_form(
                "/settings/stretch-multiplier",
                &format!("multiplier={invalid}"),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            body.contains("at most one decimal place"),
            "invalid value {invalid} should be rejected: {body}"
        );
    }

    let (status, headers, _) = send(
        router(t.state.clone()),
        post_form("/settings/stretch-multiplier", "multiplier=1.5"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/settings");
    assert_eq!(t.state.stretch_multiplier_tenths(), 15);

    let conn = t.state.pool.get().unwrap();
    let stored: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key='reader_stretch_multiplier'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored, "1.5");
    drop(conn);

    let (_s, _h, body) = send(router(t.state.clone()), get("/settings")).await;
    assert!(
        body.contains("name=\"multiplier\" min=\"0\" max=\"10\" step=\"0.1\" value=\"1.5\""),
        "body: {body}"
    );
    assert!(
        body.contains("2 known base words → words up to rank 3"),
        "body: {body}"
    );

    // Zero is allowed and turns the band off.
    let (status, _h, _) = send(
        router(t.state.clone()),
        post_form("/settings/stretch-multiplier", "multiplier=0"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (_s, _h, body) = send(router(t.state), get("/settings")).await;
    assert!(
        body.contains("Currently off: no violet underline."),
        "body: {body}"
    );
}
