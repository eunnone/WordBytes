mod common;

use axum::http::StatusCode;
use common::{
    get, multipart_fields, post_form, post_multipart, sample_epub, seed_terms, send, test_app,
    test_app_with_lang,
};
use wordbytes::i18n::Lang;
use wordbytes::models::Status;
use wordbytes::web::router;

const MAX_UPLOAD_BYTES: usize = 10 * 1024 * 1024;

fn position(body: &str, title: &str) -> usize {
    let marker = format!(">{title}</a>");
    body.find(&marker)
        .unwrap_or_else(|| panic!("missing title {title:?} in body"))
}

/// Number of dirty library snapshot rows still pending.
fn pending_dirty_rows(t: &common::TestApp) -> i64 {
    let conn = t.state.pool.get().unwrap();
    conn.query_row(
        "SELECT COUNT(*) FROM text_stats_dirty
          WHERE stats_dirty_gen <> 0 OR difficulty_dirty_gen <> 0",
        [],
        |row| row.get(0),
    )
    .unwrap()
}

/// Waits until a background or inline library refresh has cleared every
/// dirty generation.
async fn wait_for_dirty_refresh(t: &common::TestApp) {
    for _ in 0..300 {
        if pending_dirty_rows(t) == 0 {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("library snapshot refresh did not finish");
}

/// Loads the library and waits for any background worker it started.
async fn refresh_library(t: &common::TestApp) {
    let (status, _h, _body) = send(router(t.state.clone()), get("/")).await;
    assert_eq!(status, StatusCode::OK);
    wait_for_dirty_refresh(t).await;
}

/// Imports a pasted text via the multipart form.
async fn import_paste(
    t: &common::TestApp,
    title: &str,
    content: &str,
    target_words: &str,
) -> (StatusCode, String) {
    let (content_type, body) = multipart_fields(&[
        ("title", "", title.as_bytes()),
        ("content", "", content.as_bytes()),
        ("target_words", "", target_words.as_bytes()),
    ]);
    let (status, _h, html) = send(
        router(t.state.clone()),
        post_multipart("/texts", &content_type, body),
    )
    .await;
    (status, html)
}

#[tokio::test]
async fn root_lists_empty_library_and_import_link() {
    let t = test_app().await;
    let (status, _h, body) = send(router(t.state), get("/")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Bibliothek"));
    assert!(body.contains("Text importieren"));
    assert!(body.contains("Vokabeln"));
    assert!(body.contains("Statistik"));
}

#[tokio::test]
async fn library_search_filters_by_title_and_shows_no_match_state() {
    let t = test_app().await;
    import_paste(&t, "Momo", "Ein Mädchen bleibt.", "150").await;
    import_paste(&t, "Harry Potter", "Ein Junge bleibt.", "150").await;
    refresh_library(&t).await;

    let (status, _h, body) = send(router(t.state.clone()), get("/?q=momo")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("site-search-input"), "body: {body}");
    assert!(body.contains("name=\"q\""), "body: {body}");
    assert!(body.contains("M21 21l-6 -6"), "search icon fehlt: {body}");
    assert!(body.contains(">Momo</a>"), "body: {body}");
    assert!(!body.contains(">Harry Potter</a>"), "body: {body}");

    let (status, _h, body) = send(router(t.state.clone()), get("/?q=gibtesnicht")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Keine Treffer"), "body: {body}");
    assert!(!body.contains("Noch keine Texte"), "body: {body}");
}

#[tokio::test]
async fn import_page_renders_the_form_with_paste_and_file_input() {
    let t = test_app().await;
    let (status, _h, body) = send(router(t.state), get("/texts/new")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Text importieren"));
    assert!(body.contains("name=\"content\""));
    assert!(body.contains("name=\"file\""));
    assert!(body.contains("enctype=\"multipart/form-data\""));
    assert!(body.contains("accept=\".txt,.md"));
}

#[tokio::test]
async fn preview_page_view_does_not_update_progress_or_library() {
    let t = test_app_with_lang(Lang::En).await;
    let (status, _body) = import_paste(
        &t,
        "Buch",
        "Erster Satz ist hier ziemlich lang und hat viele Wörter im Text. Zweiter Satz ist auch recht lang und enthält noch mehr Wörter. Dritter Satz folgt danach mit weiteren Wörtern für die Seite. Vierter Satz schließt den Text ab.",
        "20",
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _h, body) = send(
        router(t.state.clone()),
        get("/texts/1/pages/2?peek=1"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Preview only"), "body: {body}");
    assert!(body.contains("Open normally"), "body: {body}");
    assert!(body.contains("data-reader-peek=\"true\""), "body: {body}");
    assert!(body.contains("?peek=1"), "body: {body}");

    {
        let conn = t.state.pool.get().unwrap();
        let (current_page, last_read): (i64, Option<String>) = conn
            .query_row(
                "SELECT current_page, last_read_at FROM texts WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(current_page, 1, "peek must not change current page");
        assert!(last_read.is_none(), "peek must not update last read");
        let (read_at, seconds_viewed, bottom_reached): (Option<String>, i64, i64) = conn
            .query_row(
                "SELECT read_at, seconds_viewed, bottom_reached
                   FROM pages WHERE text_id = 1 AND page_number = 2",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert!(read_at.is_none());
        assert_eq!(seconds_viewed, 0);
        assert_eq!(bottom_reached, 0);
    }

    let (status, _h, _body) = send(router(t.state.clone()), get("/texts/1/pages/2")).await;
    assert_eq!(status, StatusCode::OK);
    let conn = t.state.pool.get().unwrap();
    let (current_page, last_read): (i64, Option<String>) = conn
        .query_row(
            "SELECT current_page, last_read_at FROM texts WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(current_page, 2);
    assert!(last_read.is_some());
}

#[tokio::test]
async fn static_stylesheet_is_served() {
    let t = test_app().await;
    let (status, headers, body) = send(router(t.state), get("/static/app.css")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers["content-type"]
        .to_str()
        .unwrap()
        .starts_with("text/css"));
    assert!(!body.trim().is_empty(), "CSS ist leer");
    assert!(body.contains("--accent"));
}

#[tokio::test]
async fn unknown_route_renders_the_german_404_page() {
    let t = test_app().await;
    let (status, headers, body) = send(router(t.state), get("/gibt-es-nicht")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(headers["content-type"]
        .to_str()
        .unwrap()
        .starts_with("text/html"));
    assert!(body.contains("Fehler 404"), "body: {body}");
    assert!(body.contains("Nicht gefunden"), "body: {body}");
}

#[tokio::test]
async fn creating_a_text_shows_summary_and_persists() {
    let t = test_app().await;
    let (status, body) = import_paste(&t, "Test", "Das Haus ist groß.", "150").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Import abgeschlossen"));
    assert!(body.contains("Seiten"));
    assert!(body.contains("Wörter"));
    assert!(body.contains("Vokabeln entstehen erst, wenn du beim Lesen ein Wort speicherst"));
    assert!(
        body.contains("href=\"/texts/1\""),
        "Leser-Link fehlt: {body}"
    );

    let conn = t.state.pool.get().unwrap();
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM texts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
    let terms: i64 = conn
        .query_row("SELECT COUNT(*) FROM terms", [], |r| r.get(0))
        .unwrap();
    assert_eq!(terms, 0);
}

#[tokio::test]
async fn import_summary_shows_counts_and_reader_link() {
    let t = test_app().await;
    let (status, body) =
        import_paste(&t, "Zwei Seiten", "Eins zwei drei. Vier fünf sechs.", "150").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<dt>Seiten</dt><dd>1</dd>"));
    assert!(body.contains("<dt>Wörter</dt><dd>6</dd>"));
    assert!(body.contains("href=\"/texts/1\""));
}

#[tokio::test]
async fn empty_text_is_rejected() {
    let t = test_app().await;
    let (status, body) = import_paste(&t, "T", "   ", "150").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Der Text ist leer."));
}

#[tokio::test]
async fn multipart_txt_upload_defaults_title_to_filename_stem() {
    let t = test_app().await;
    let (content_type, body) = multipart_fields(&[
        ("title", "", b""),
        ("target_words", "", b"150"),
        (
            "file",
            "Kapitel Eins.txt",
            b"Das Haus ist gro\xc3\x9f. Der Baum ist gr\xc3\xbcn.",
        ),
    ]);
    let (status, _h, html) = send(
        router(t.state.clone()),
        post_multipart("/texts", &content_type, body),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Kapitel Eins"), "Titel fehlt: {html}");
    assert!(html.contains("Import abgeschlossen"));

    let conn = t.state.pool.get().unwrap();
    let title: String = conn
        .query_row("SELECT title FROM texts LIMIT 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(title, "Kapitel Eins");
}

#[tokio::test]
async fn oversized_text_upload_is_rejected_in_german() {
    let t = test_app().await;
    let payload = vec![b'a'; MAX_UPLOAD_BYTES + 1];
    let (content_type, body) = multipart_fields(&[("file", "gross.txt", &payload)]);
    let (status, _h, html) = send(
        router(t.state),
        post_multipart("/texts", &content_type, body),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(html.contains("zu groß"), "deutsche Meldung fehlt: {html}");
}

#[tokio::test]
async fn invalid_utf8_text_upload_is_rejected_in_german() {
    let t = test_app().await;
    let (content_type, body) = multipart_fields(&[("file", "kaputt.txt", &[0xff, 0xfe, 0x00])]);
    let (status, _h, html) = send(
        router(t.state),
        post_multipart("/texts", &content_type, body),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(html.contains("UTF-8"), "deutsche Meldung fehlt: {html}");
}

#[tokio::test]
async fn long_titles_are_capped_server_side() {
    let t = test_app().await;
    let long = "ä".repeat(250);
    let (status, _body) = import_paste(&t, &long, "Hallo Welt.", "150").await;
    assert_eq!(status, StatusCode::OK);

    let conn = t.state.pool.get().unwrap();
    let title: String = conn
        .query_row("SELECT title FROM texts WHERE id=1", [], |r| r.get(0))
        .unwrap();
    assert!(title.chars().count() <= 200, "Titel zu lang: {title}");
    assert!(title.ends_with('…'));

    let (_s, _h, _b) = send(
        router(t.state.clone()),
        common::post_form("/texts/1/rename", &format!("title={long}")),
    )
    .await;
    let renamed: String = conn
        .query_row("SELECT title FROM texts WHERE id=1", [], |r| r.get(0))
        .unwrap();
    assert!(renamed.chars().count() <= 200, "Titel zu lang: {renamed}");
}

#[tokio::test]
async fn library_lists_imported_text() {
    let t = test_app().await;
    let _ = import_paste(&t, "Mein Text", "Hallo Welt.", "150").await;
    let (_s, _h, body) = send(router(t.state), get("/")).await;
    assert!(body.contains("Mein Text"));
    assert!(body.contains("class=\"library-number-header\""));
    assert!(body.contains("<td class=\"library-number\">"));
    assert!(!body.contains("menu-rename"));
    assert!(body.contains("class=\"rename-inline\""));
    assert!(body.contains("data-rename-trigger"));
    assert!(body.contains("data-delete-start"));
    assert!(body.contains("name=\"title\" value=\"Mein Text\""));
}

#[tokio::test]
async fn library_sorts_by_title_and_word_count() {
    let t = test_app().await;
    import_paste(&t, "Zeta", "Haus Baum Katze Hund.", "150").await;
    import_paste(&t, "Alpha", "Haus Baum.", "150").await;
    import_paste(&t, "Middle", "Haus Baum Katze.", "150").await;
    refresh_library(&t).await;

    let (_s, _h, body) = send(router(t.state.clone()), get("/?sort=title&dir=asc")).await;
    assert!(position(&body, "Alpha") < position(&body, "Middle"));
    assert!(position(&body, "Middle") < position(&body, "Zeta"));

    let (_s, _h, body) = send(router(t.state.clone()), get("/?sort=words&dir=desc")).await;
    assert!(position(&body, "Zeta") < position(&body, "Middle"));
    assert!(position(&body, "Middle") < position(&body, "Alpha"));

    let (_s, _h, body) = send(router(t.state), get("/?sort=words&dir=asc")).await;
    assert!(position(&body, "Alpha") < position(&body, "Middle"));
    assert!(position(&body, "Middle") < position(&body, "Zeta"));
}

#[tokio::test]
async fn library_remembers_the_sort_order() {
    let t = test_app().await;
    import_paste(&t, "Zeta", "Haus Baum Katze Hund.", "150").await;
    import_paste(&t, "Alpha", "Haus Baum.", "150").await;
    import_paste(&t, "Middle", "Haus Baum Katze.", "150").await;
    refresh_library(&t).await;

    let (_s, _h, body) = send(router(t.state.clone()), get("/?sort=title&dir=asc")).await;
    assert!(position(&body, "Alpha") < position(&body, "Middle"));

    // Returning to the library without query parameters keeps the choice.
    let (_s, _h, body) = send(router(t.state.clone()), get("/")).await;
    assert!(position(&body, "Alpha") < position(&body, "Middle"));
    assert!(position(&body, "Middle") < position(&body, "Zeta"));

    // A different explicit sort is remembered too.
    let (_s, _h, _body) = send(router(t.state.clone()), get("/?sort=words&dir=desc")).await;
    let (_s, _h, body) = send(router(t.state), get("/")).await;
    assert!(position(&body, "Zeta") < position(&body, "Middle"));
    assert!(position(&body, "Middle") < position(&body, "Alpha"));
}

#[tokio::test]
async fn library_sorts_by_level() {
    let t = test_app().await;
    seed_terms(
        &t,
        &[
            ("Haus", "", Some(10), Status::Unknown),
            ("Katze", "", Some(500), Status::Unknown),
            ("Baum", "", Some(3_000), Status::Unknown),
        ],
    )
    .await;
    import_paste(&t, "Schwer", "Baum.", "150").await;
    import_paste(&t, "Leicht", "Haus.", "150").await;
    import_paste(&t, "Mittel", "Katze.", "150").await;
    refresh_library(&t).await;

    let (_s, _h, body) = send(router(t.state.clone()), get("/?sort=level&dir=asc")).await;
    assert!(position(&body, "Leicht") < position(&body, "Mittel"));
    assert!(position(&body, "Mittel") < position(&body, "Schwer"));

    let (_s, _h, body) = send(router(t.state), get("/?sort=level&dir=desc")).await;
    assert!(position(&body, "Schwer") < position(&body, "Mittel"));
    assert!(position(&body, "Mittel") < position(&body, "Leicht"));
}

#[tokio::test]
async fn library_sorts_by_known_share() {
    let t = test_app().await;
    seed_terms(
        &t,
        &[
            ("Haus", "", None, Status::Known),
            ("Baum", "", None, Status::Known),
            ("Katze", "", None, Status::Known),
            ("Hund", "", None, Status::Unknown),
        ],
    )
    .await;
    import_paste(&t, "AllKnown", "Haus Baum.", "150").await;
    import_paste(&t, "HalfKnown", "Katze Hund.", "150").await;
    import_paste(&t, "NoneKnown", "Maus Vogel.", "150").await;
    refresh_library(&t).await;

    let (_s, _h, body) = send(router(t.state.clone()), get("/?sort=status&dir=desc")).await;
    assert!(position(&body, "AllKnown") < position(&body, "HalfKnown"));
    assert!(position(&body, "HalfKnown") < position(&body, "NoneKnown"));

    let (_s, _h, body) = send(router(t.state), get("/?sort=status&dir=asc")).await;
    assert!(position(&body, "NoneKnown") < position(&body, "HalfKnown"));
    assert!(position(&body, "HalfKnown") < position(&body, "AllKnown"));
}

#[tokio::test]
async fn library_sorts_by_last_read() {
    let t = test_app().await;
    import_paste(&t, "Erst", "Haus.", "150").await;
    import_paste(&t, "Zweit", "Baum.", "150").await;
    import_paste(&t, "Dritt", "Katze.", "150").await;
    refresh_library(&t).await;
    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "UPDATE texts SET last_read_at = '2026-01-01T10:00:00Z' WHERE id = 1",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE texts SET last_read_at = '2026-01-02T10:00:00Z' WHERE id = 2",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE texts SET last_read_at = '2026-01-03T10:00:00Z' WHERE id = 3",
            [],
        )
        .unwrap();
    }

    let (_s, _h, body) = send(router(t.state.clone()), get("/?sort=last_read&dir=desc")).await;
    assert!(position(&body, "Dritt") < position(&body, "Zweit"));
    assert!(position(&body, "Zweit") < position(&body, "Erst"));

    let (_s, _h, body) = send(router(t.state), get("/?sort=last_read&dir=asc")).await;
    assert!(position(&body, "Erst") < position(&body, "Zweit"));
    assert!(position(&body, "Zweit") < position(&body, "Dritt"));
}

#[tokio::test]
async fn library_shows_an_estimated_vocabulary_level() {
    let t = test_app().await;
    seed_terms(
        &t,
        &[
            ("Haus", "", Some(10), Status::Unknown),
            ("Baum", "", Some(260), Status::Unknown),
        ],
    )
    .await;
    import_paste(&t, "Level", "Haus Haus Baum.", "150").await;

    let (_s, _h, body) = send(router(t.state.clone()), get("/")).await;
    assert!(body.contains("library-level-cell"), "body: {body}");
    assert!(body.contains("level-badge level-a"), "body: {body}");
    assert!(body.contains(">A1.2</span>"), "body: {body}");
    assert!(body.contains("häufigsten 260 Lemmata"), "body: {body}");

    let conn = t.state.pool.get().unwrap();
    let (p90, unlisted): (Option<i64>, i64) = conn
        .query_row(
            "SELECT p90_rank, unlisted_hits FROM text_difficulty WHERE text_id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(p90, Some(260));
    assert_eq!(unlisted, 0);
}

#[tokio::test]
async fn library_shows_a_dash_when_no_word_is_ranked() {
    let t = test_app().await;
    import_paste(&t, "Ohne Rang", "Haus Baum.", "150").await;

    let (_s, _h, body) = send(router(t.state), get("/")).await;
    assert!(body.contains("level-badge level-none"), "body: {body}");
    assert!(body.contains("Zu wenige gelistete Wörter"), "body: {body}");
}

#[tokio::test]
async fn rename_and_delete_update_the_library() {
    let t = test_app().await;
    let _ = import_paste(&t, "Alter Titel", "Hallo Welt.", "150").await;

    let (status, headers, _) = send(
        router(t.state.clone()),
        common::post_form("/texts/1/rename", "title=Neuer+Titel"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/");
    let (_s, _h, body) = send(router(t.state.clone()), get("/")).await;
    assert!(body.contains("Neuer Titel"));

    let (status, headers, _) = send(
        router(t.state.clone()),
        common::post_form("/texts/1/delete", ""),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/");
    let (_s, _h, body) = send(router(t.state), get("/")).await;
    assert!(!body.contains(">Neuer Titel</a>"), "body: {body}");
    assert!(body.contains(">Guide Book</a>"), "body: {body}");
}

#[tokio::test]
async fn library_shows_word_status_distribution_after_inline_refresh() {
    let t = test_app().await;
    import_paste(&t, "Test", "Haus Haus Baum.", "150").await;

    let (_s, _h, body) = send(router(t.state.clone()), get("/")).await;
    assert!(body.contains("Wörter"), "missing word count header: {body}");
    assert!(body.contains("<td class=\"library-number\">3</td>"));
    assert!(body.contains("class=\"row-menu-panel\""));
    assert!(body.contains("menu-item-danger"));
    assert!(!body.contains("class=\"inline-form\""));
    assert!(body.contains("bar-unknown"));
    assert!(body.contains("Unbekannt: 2 (100%)"));
    assert!(body.contains("von 2 verschiedenen Wörtern"));
    assert!(!body.contains("bar-known"));
    // Manual calculation controls are gone.
    assert!(!body.contains("/calculate"), "body: {body}");
    assert!(!body.contains("Neu berechnen"), "body: {body}");
    assert!(!body.contains("Alle berechnen"), "body: {body}");
    assert_eq!(pending_dirty_rows(&t), 0, "single dirty book clears inline");

    let conn = t.state.pool.get().unwrap();
    let (total, unique, unknown): (i64, i64, i64) = conn
        .query_row(
            "SELECT total_words, unique_words, unknown_count FROM text_word_stats WHERE text_id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((total, unique, unknown), (3, 2, 2));
}

#[tokio::test]
async fn library_status_bar_explains_excluded_likely_names() {
    let t = test_app().await;
    import_paste(&t, "Test", "Anna Haus Baum.", "150").await;
    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "INSERT INTO lemma_text_index
                 (text_id, surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES (1, 'anna', 'anna', 'Anna', 'PROPN', 1, '2026-12-08T00:00:00Z')",
            [],
        )
        .unwrap();
    }

    let (_s, _h, body) = send(router(t.state.clone()), get("/")).await;
    assert!(body.contains("Unbekannt: 2 (100%)"), "body: {body}");
    assert!(
        body.contains("2 gezählt von 3 verschiedenen Wörtern"),
        "body: {body}"
    );
    assert!(
        body.contains("1 wahrscheinlicher Name nicht als unbekannt gezählt"),
        "body: {body}"
    );

    let conn = t.state.pool.get().unwrap();
    let (unique, unknown, likely_names): (i64, i64, i64) = conn
        .query_row(
            "SELECT unique_words, unknown_count, likely_names_count
               FROM text_word_stats WHERE text_id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((unique, unknown, likely_names), (3, 2, 1));
}

#[tokio::test]
async fn library_refreshes_multiple_dirty_books_in_the_background() {
    let t = test_app().await;
    import_paste(&t, "Eins", "Haus Baum.", "150").await;
    import_paste(&t, "Zwei", "Katze Hund.", "150").await;
    assert_eq!(pending_dirty_rows(&t), 2);

    let (status, _h, body) = send(router(t.state.clone()), get("/")).await;
    assert_eq!(status, StatusCode::OK);
    // Existing snapshots (none yet) are rendered while the worker runs.
    assert!(body.contains("status-bar-empty"), "body: {body}");
    assert!(!body.contains("Berechnen"), "body: {body}");

    wait_for_dirty_refresh(&t).await;
    {
        let conn = t.state.pool.get().unwrap();
        let stats: i64 = conn
            .query_row("SELECT COUNT(*) FROM text_word_stats", [], |r| r.get(0))
            .unwrap();
        let difficulty: i64 = conn
            .query_row("SELECT COUNT(*) FROM text_difficulty", [], |r| r.get(0))
            .unwrap();
        assert_eq!(stats, 2);
        assert_eq!(difficulty, 2);
    }

    let (_s, _h, body) = send(router(t.state), get("/")).await;
    assert!(body.contains("bar-unknown"), "body: {body}");
}

#[tokio::test]
async fn status_change_refreshes_only_the_affected_book_inline() {
    let t = test_app().await;
    import_paste(&t, "Hausbuch", "Haus Baum.", "150").await;
    import_paste(&t, "Katzenbuch", "Katze Hund.", "150").await;
    refresh_library(&t).await;

    let (status, _h, _body) = send(
        router(t.state.clone()),
        post_form("/terms/quick-status", "key=haus&text=Haus&status=2"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    {
        let conn = t.state.pool.get().unwrap();
        let rows: Vec<(i64, i64, i64)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT text_id, stats_dirty_gen, difficulty_dirty_gen
                       FROM text_stats_dirty
                      WHERE stats_dirty_gen <> 0 OR difficulty_dirty_gen <> 0
                      ORDER BY text_id",
                )
                .unwrap();
            let mapped = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .unwrap();
            mapped.map(std::result::Result::unwrap).collect()
        };
        assert_eq!(rows, vec![(1, 1, 0)], "only the book with Haus is dirty for stats");
    }

    let (_s, _h, body) = send(router(t.state.clone()), get("/")).await;
    assert!(body.contains("Bekannt: 1 (50%)"), "body: {body}");
    assert_eq!(pending_dirty_rows(&t), 0);
}

#[tokio::test]
async fn background_refresh_guard_prevents_overlapping_workers() {
    let t = test_app().await;
    import_paste(&t, "Eins", "Haus Baum.", "150").await;
    import_paste(&t, "Zwei", "Katze Hund.", "150").await;
    assert_eq!(pending_dirty_rows(&t), 2);

    // Simulate a worker already running: the Library request renders the
    // existing snapshots without starting another worker or clearing flags.
    let guard = t
        .state
        .try_begin_library_refresh()
        .expect("first refresh guard");
    let (status, _h, _body) = send(router(t.state.clone()), get("/")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(pending_dirty_rows(&t), 2);
    drop(guard);

    refresh_library(&t).await;
    assert_eq!(pending_dirty_rows(&t), 0);
    let conn = t.state.pool.get().unwrap();
    let stats: i64 = conn
        .query_row("SELECT COUNT(*) FROM text_word_stats", [], |r| r.get(0))
        .unwrap();
    assert_eq!(stats, 2);
}

#[tokio::test]
async fn manual_recalculation_routes_are_removed() {
    let t = test_app_with_lang(Lang::En).await;
    import_paste(&t, "Book", "House.", "150").await;
    let (_s, _h, body) = send(router(t.state.clone()), get("/")).await;
    assert!(!body.contains("Calculate all"), "body: {body}");
    assert!(!body.contains("Recalculate"), "body: {body}");
    assert!(!body.contains("/calculate"), "body: {body}");

    let (status, _h, _body) =
        send(router(t.state.clone()), post_form("/texts/1/calculate", "")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _h, _body) =
        send(router(t.state), post_form("/texts/calculate-all", "")).await;
    assert!(
        matches!(status, StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED),
        "manual calculate-all route must stay gone, got {status}"
    );
}

#[tokio::test]
async fn epub_upload_imports_chapters_and_reader_navigation() {
    let t = test_app().await;
    let epub = sample_epub(
        "Testbuch",
        &[
            ("Eins", "Der erste Satz. Der zweite Satz. Der dritte Satz."),
            ("Zwei", "Der vierte Satz. Der fünfte Satz."),
        ],
    );
    let (content_type, body) = multipart_fields(&[
        ("title", "", b""),
        ("target_words", "", b"3"),
        ("file", "Testbuch.epub", &epub),
    ]);
    let (status, _h, html) = send(
        router(t.state.clone()),
        post_multipart("/texts", &content_type, body),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Import abgeschlossen"));
    assert!(
        html.contains("Kapitel"),
        "chapters missing from summary: {html}"
    );

    let conn = t.state.pool.get().unwrap();
    let (title, chapter_count, page_count): (String, i64, i64) = conn
        .query_row(
            "SELECT t.title,
                    (SELECT COUNT(*) FROM chapters c WHERE c.text_id = t.id),
                    (SELECT COUNT(*) FROM pages p WHERE p.text_id = t.id)
               FROM texts t LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(title, "Testbuch");
    assert_eq!(chapter_count, 2);
    assert!(page_count >= 2);
    drop(conn);

    let (status, _h, reader) = send(router(t.state), get("/texts/1/pages/1")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(reader.contains("reader-chapter-heading"));
    assert!(reader.contains("Eins"));
    assert!(reader.contains("chapter-menu"));
    assert!(reader.contains("Nächstes Kapitel"));
    assert!(reader.contains("Nächste Seite") || reader.contains("Weiter"));
}

#[tokio::test]
async fn markdown_upload_keeps_formatting_in_reader() {
    let t = test_app().await;
    let md = "# Titel\n\nDer **Hund** schläft und die *Katze* wacht.\n\n- eins\n- zwei\n";
    let (content_type, body) = multipart_fields(&[
        ("title", "", b""),
        ("target_words", "", b"150"),
        ("file", "buch.md", md.as_bytes()),
    ]);
    let (status, _h, html) = send(
        router(t.state.clone()),
        post_multipart("/texts", &content_type, body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "import failed: {html}");

    let (status, _h, reader) = send(router(t.state), get("/texts/1/pages/1")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(reader.contains("fmt-bold"), "bold formatting missing: {reader}");
    assert!(reader.contains("fmt-italic"), "italic formatting missing: {reader}");
    assert!(reader.contains("reader-heading-1"), "heading block missing: {reader}");
    assert!(reader.contains("reader-list-item"), "list block missing: {reader}");
    assert!(!reader.contains("**Hund**"), "markdown markers leaked: {reader}");
    assert!(
        reader.contains("data-sentence=\"Der Hund schläft und die Katze wacht.\""),
        "sentence context must stay plain: {reader}"
    );
}

#[tokio::test]
async fn main_navigation_shows_icons_and_active_highlight_hooks() {
    let t = test_app_with_lang(Lang::En).await;
    let (_s, _h, body) = send(router(t.state.clone()), get("/")).await;
    // Every nav entry carries its section hook and an inline Tabler icon.
    for section in [
        "library",
        "grammar",
        "vocabulary",
        "study-list",
        "player",
        "stats",
        "lab",
        "settings",
    ] {
        assert!(
            body.contains(&format!("data-nav=\"{section}\"")),
            "missing nav section {section}: {body}"
        );
    }
    let nav_end = body.find("</nav>").expect("nav missing");
    assert_eq!(
        body[..nav_end].matches("class=\"nav-icon\"").count(),
        8,
        "expected eight nav icons (help lives outside the nav): {body}"
    );
    assert!(!body.contains("nav-undo-button"), "body: {body}");
    assert!(body.contains("data-help-toggle"), "body: {body}");
    // Help sits at the header's right edge with a visible label.
    assert!(
        body.find("data-help-toggle").unwrap() > nav_end,
        "help button should follow the nav: {body}"
    );
    assert!(body.contains(">Help</button>"), "body: {body}");
    assert!(body.contains("id=\"help-panel\""), "body: {body}");
    assert!(body.contains("stroke=\"currentColor\""), "body: {body}");
    assert!(body.contains(">Library</a>"), "body: {body}");

    let (_s, _h, js) = send(router(t.state), get("/static/app.js")).await;
    assert!(
        js.contains("initNavHighlight"),
        "app.js missing nav highlight"
    );
    assert!(js.contains("aria-current"), "app.js missing aria-current");
    assert!(js.contains("is-active"), "app.js missing active class");
}

#[tokio::test]
async fn library_shows_continue_hero_without_row_extras() {
    let t = common::seeded_reader_app().await;
    {
        let conn = t.state.pool.get().unwrap();
        for page in 2..=4 {
            conn.execute(
                "INSERT INTO pages (text_id, page_number, content, word_count, read_at) VALUES (1, ?1, 'Text.', 1, NULL)",
                [page],
            )
            .unwrap();
        }
        conn.execute(
            "UPDATE pages SET read_at = '2026-12-01T09:00:00Z' WHERE text_id = 1 AND page_number = 1",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE pages SET read_at = '2026-12-01T09:30:00Z' WHERE text_id = 1 AND page_number = 2",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE texts SET current_page = 3, last_read_at = '2026-12-01T10:00:00Z' WHERE id = 1",
            [],
        )
        .unwrap();
    }

    let (_s, _h, body) = send(router(t.state.clone()), get("/")).await;
    // Continue hero for the most recently read unfinished text (De UI).
    assert!(body.contains("continue-hero"), "body: {body}");
    assert!(body.contains("Weiterlesen"), "body: {body}");
    assert!(body.contains("Beispiel"), "body: {body}");
    assert!(body.contains("50%"), "body: {body}");
    assert!(body.contains("progress-bar"), "body: {body}");
    // Minimal page: no stats strip, per-book progress bars or known-share.
    assert!(!body.contains("library-stats"), "body: {body}");
    assert!(!body.contains("text-progress-bar"), "body: {body}");
    assert!(!body.contains("known-share"), "body: {body}");
}

#[tokio::test]
async fn library_hides_hero_without_an_unfinished_started_text() {
    let t = common::seeded_reader_app().await;
    // The seeded text was never started (0 pages read, page 1): no hero,
    // but the stats strip still shows.
    let (_s, _h, body) = send(router(t.state.clone()), get("/")).await;
    assert!(!body.contains("continue-hero"), "body: {body}");
    assert!(!body.contains("library-stats"), "body: {body}");

    // A finished text is not a continue candidate either.
    {
        let conn = t.state.pool.get().unwrap();
        for page in 2..=4 {
            conn.execute(
                "INSERT INTO pages (text_id, page_number, content, word_count, read_at) VALUES (1, ?1, 'Text.', 1, '2026-12-01T09:00:00Z')",
                [page],
            )
            .unwrap();
        }
        conn.execute(
            "UPDATE pages SET read_at = '2026-12-01T09:00:00Z' WHERE text_id = 1 AND page_number = 1",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE texts SET current_page = 4, last_read_at = '2026-12-01T10:00:00Z' WHERE id = 1",
            [],
        )
        .unwrap();
    }
    let (_s, _h, body) = send(router(t.state), get("/")).await;
    assert!(!body.contains("continue-hero"), "body: {body}");
    assert!(!body.contains("library-stats"), "body: {body}");
}

#[tokio::test]
async fn help_panel_shows_quick_start_with_configured_keys() {
    let t = test_app_with_lang(Lang::En).await;
    let (status, _h, body) = send(router(t.state.clone()), get("/help")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("help-steps"), "body: {body}");
    assert!(body.contains("Import a text."), "body: {body}");
    assert!(body.contains("Set its status."), "body: {body}");
    // The configured status keys and default quick-lookup key are shown.
    for key in [
        "<kbd>u</kbd>",
        "<kbd>l</kbd>",
        "<kbd>k</kbd>",
        "<kbd>x</kbd>",
        "<kbd>t</kbd>",
    ] {
        assert!(body.contains(key), "missing {key}: {body}");
    }
    assert!(body.contains("data-help-close"), "body: {body}");
}

#[tokio::test]
async fn empty_library_shows_onboarding_guide_book() {
    let t = test_app_with_lang(Lang::En).await;
    let (_s, _h, body) = send(router(t.state.clone()), get("/")).await;
    assert!(body.contains(">Guide Book</a>"), "body: {body}");
    assert!(body.contains("(1/1)"), "one-page guide progress: {body}");
    assert!(!body.contains("No texts yet"), "body: {body}");

    // The guide is a real one-page book: opening it lands on page 1 of the
    // reader and a larger reader layout is applied for it.
    let (status, headers, _body) = send(router(t.state.clone()), get("/texts/1")).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/texts/1/pages/1");

    let (_s, _h, page1) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;
    assert!(page1.contains("Guide Book"), "page: {page1}");
    assert!(page1.contains("reader-guide"), "page: {page1}");
    assert!(page1.contains("Welcome to WordBytes"), "page: {page1}");
    assert!(page1.contains("Die Katze wohnt in einem Haus."), "page: {page1}");
    assert!(page1.contains("Jetzt schlafen die Katze und der Hund zusammen in der Sonne."), "page: {page1}");

    // Instructions are static UI text, never vocabulary spans.
    for english in [
        "Unknown</span>", "Learning</span>", "Known</span>", "Ignored</span>",
    ] {
        assert!(page1.contains(english), "status legend missing {english}: {page1}");
    }
    assert!(page1.contains("dotted blue underline"), "page: {page1}");
    assert!(page1.contains("solid amber underline"), "page: {page1}");
    assert!(page1.contains("no underline or highlight"), "page: {page1}");
    assert!(page1.contains("Try it:"), "page: {page1}");
    assert!(page1.contains("Hund"), "page: {page1}");
    assert!(page1.contains("Katze"), "page: {page1}");
    assert!(page1.contains("Library tab"), "page: {page1}");
    assert!(page1.contains("Import text"), "page: {page1}");
    assert!(page1.contains("Vocabulary → Frequency"), "page: {page1}");
    assert!(page1.contains("Starting level"), "page: {page1}");
    assert!(page1.contains("mark them as Known"), "page: {page1}");
    assert!(page1.contains("change these shortcuts"), "page: {page1}");
    assert!(page1.contains("Settings"), "page: {page1}");
    assert!(page1.contains("Click a word to look it up."), "page: {page1}");
    let guide_start = page1.find("data-guide-instructions").expect("guide instructions");
    let guide_end = page1[guide_start..]
        .find("</section>")
        .map(|offset| guide_start + offset)
        .expect("guide instructions close");
    let guide_html = &page1[guide_start..guide_end];
    assert!(!guide_html.contains("Left Alt"), "guide must not mention Left Alt: {guide_html}");
    assert!(!page1.contains("mark-read-form"), "guide has no Page read form: {page1}");
    assert!(!page1.contains("Page read"), "guide has no Page read control/copy: {page1}");
    for shortcut in ["<kbd>u</kbd>", "<kbd>l</kbd>", "<kbd>k</kbd>", "<kbd>x</kbd>"] {
        assert!(page1.contains(shortcut), "missing {shortcut}: {page1}");
    }
    assert!(!page1.contains("data-key=\"welcome\""), "instructions must not be tokens: {page1}");
    assert!(!page1.contains("data-key=\"library\""), "instructions must not be tokens: {page1}");
    assert!(!page1.contains("data-key=\"wordbytes\""), "instructions must not be tokens: {page1}");

    // The German story is inside its own card and is the only .reader-text
    // content, so Read aloud only speaks the story.
    assert!(page1.contains("guide-story-card"), "page: {page1}");
    let story_start = page1.find("reader-guide-story").expect("story wrapper");
    let story_end = page1[story_start..]
        .find("</article>")
        .map(|offset| story_start + offset)
        .expect("story close");
    let story_html = &page1[story_start..story_end];
    assert!(story_html.contains("Die Katze wohnt in einem Haus."));
    assert!(!story_html.contains("Welcome to WordBytes"));
    assert!(!story_html.contains("Library tab"));

    // Repeated German words render as clickable spans so status colors update
    // for every occurrence at once.
    assert!(
        page1.matches("data-key=\"hund\"").count() >= 2,
        "repeated words should share a key: {page1}"
    );
    assert!(
        page1.matches("data-key=\"katze\"").count() >= 2,
        "repeated words should share a key: {page1}"
    );

    // Marking one repeated word Learning updates every occurrence on the page.
    let (status, _h, _json) = send(
        router(t.state.clone()),
        post_form("/terms/quick-status", "key=hund&text=Hund&status=1"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_s, _h, updated) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;
    assert!(
        updated.matches("class=\"word status-learning\"").count() >= 2,
        "repeated word should change color together: {updated}"
    );

    // "Page read" marks only story words known, never English instructions.
    let (status, _h, _body) = send(
        router(t.state.clone()),
        post_form("/texts/1/pages/1/read", "set_unknowns_known=true"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    {
        let conn = t.state.pool.get().unwrap();
        let cat: i64 = conn
            .query_row(
                "SELECT status FROM terms WHERE text_lc = 'katze'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(cat, Status::Known.as_i32() as i64);
        let english_terms: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM terms
                  WHERE text_lc IN ('welcome','library','wordbytes','instructions','story')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(english_terms, 0, "English instructions must not become vocabulary");
    }

    // It is genuinely one page: no second page exists.
    let (status, _h, _body) = send(router(t.state.clone()), get("/texts/1/pages/2")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Importing a real book removes the onboarding guide from the library.
    import_paste(&t, "Mein Buch", "Das Haus ist groß.", "150").await;
    let (_s, _h, body) = send(router(t.state), get("/")).await;
    assert!(body.contains(">Mein Buch</a>"), "body: {body}");
    assert!(!body.contains(">Guide Book</a>"), "body: {body}");
}

#[tokio::test]
async fn library_row_menu_is_streamlined_with_inline_rename() {
    let t = test_app().await;
    let _ = import_paste(&t, "Mein Text", "Hallo Welt.", "150").await;
    let (_s, _h, body) = send(router(t.state.clone()), get("/")).await;

    // Rename lives inline in the title cell, not in the menu popup.
    assert!(body.contains("id=\"rename-form-1\""), "body: {body}");
    assert!(body.contains("hidden"), "body: {body}");
    assert!(body.contains("data-rename-cancel"), "body: {body}");
    assert!(!body.contains("rename-form\""), "body: {body}");
    // Rename lives only on the pencil next to the title, not in the menu
    // popup; the menu keeps Delete with a two-step confirmation instead of a
    // browser confirm().
    assert_eq!(
        body.matches("data-rename-trigger=").count(),
        1,
        "only the title pencil should open inline rename: {body}"
    );
    assert!(!body.contains("Recalculate"), "body: {body}");
    assert!(!body.contains("Calculate"), "body: {body}");
    assert!(body.contains("data-delete-form"), "body: {body}");
    assert!(body.contains("delete-confirm"), "body: {body}");
    assert!(!body.contains("menu-divider"), "body: {body}");
    assert!(!body.contains("onsubmit=\"return confirm("), "body: {body}");
    // Glyph icons replaced by inline Tabler SVGs.
    assert!(body.contains("stroke=\"currentColor\""), "body: {body}");
    assert!(!body.contains("↻"), "body: {body}");

    let (_s, _h, js) = send(router(t.state), get("/static/app.js")).await;
    assert!(js.contains("initLibraryRowActions"), "app.js: {js}");
    assert!(js.contains("data-rename-trigger"), "app.js: {js}");
    assert!(js.contains("data-delete-start"), "app.js: {js}");
}
