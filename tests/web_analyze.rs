mod common;

use axum::http::{HeaderValue, StatusCode};
use common::{get, post_form, seeded_reader_app, send};
use wordbytes::models::Status;
use wordbytes::web::router;

#[tokio::test]
async fn analyze_page_shows_rows_and_defaults_to_unknown_min_five() {
    let t = seeded_reader_app().await;
    let (_s, _h, body) = send(router(t.state.clone()), get("/study-list?book=1")).await;
    assert!(
        body.contains("Unbekannte Wörter in diesem Buch"),
        "book-scope subtitle missing: {body}"
    );
    assert!(body.contains("Gesamte Bibliothek"), "scope switch missing: {body}");
    assert!(body.contains("Beispiel"), "book title missing: {body}");
    assert!(
        body.contains("class=\"study-book-picker active\""),
        "book picker missing active scope state: {body}"
    );
    assert!(
        !body.contains("<span class=\"hint\">Beispiel</span>"),
        "scope switch repeats the selected book title: {body}"
    );
    assert!(
        !body.contains("Häufigste Wörter in diesem Buch"),
        "body: {body}"
    );
    assert!(body.contains("Keine passenden Wörter"), "body: {body}");
    assert!(
        !body.contains("<select name=\"names\">"),
        "names filter without index: {body}"
    );
    assert!(
        body.contains("name=\"min\" value=\"5\""),
        "min count defaults to editable 5: {body}"
    );

    let (_s, _h, body) = send(router(t.state), get("/study-list?book=1&status=all&min=1")).await;
    assert!(body.contains("id=\"analyze-bulk\""), "body: {body}");
    assert!(body.contains("data-analyze-select-all"), "body: {body}");
    assert!(body.contains(">Baum</button>"), "body: {body}");
    assert!(body.contains(">Haus</button>"), "body: {body}");
    assert!(body.contains("2×"), "count missing: {body}");
    assert!(body.contains("term-rank rank-500"), "rank missing: {body}");
    assert!(body.contains(">#10</span>"), "rank value missing: {body}");
    assert!(body.contains("Basiswort"), "base header missing: {body}");
    assert!(body.contains("Bedeutung"), "meaning header missing: {body}");
    assert!(body.contains(">house</span>"), "meaning missing: {body}");
    assert!(
        body.contains("class=\"dict-lookup dict-lookup-compact\" href=\"https://www.dict.cc/?s=Haus\""),
        "known word lookup missing: {body}"
    );
    assert!(
        body.contains("class=\"dict-lookup dict-lookup-prominent\" href=\"https://www.dict.cc/?s=Baum\""),
        "missing-meaning lookup missing: {body}"
    );
    assert!(body.contains("Ausgewählte als bekannt"), "body: {body}");
    assert!(
        body.contains("Ausgewählte als lernend"),
        "bulk learning missing: {body}"
    );
    assert!(body.contains("Ausgewählte ignorieren"), "body: {body}");
    assert!(
        body.contains("name=\"status\" value=\"1\">Lernend</button>"),
        "row learning button missing: {body}"
    );
    assert!(
        body.contains("name=\"min\" value=\"1\""),
        "min count reflects the requested number: {body}"
    );
    assert!(
        body.contains("<option value=\"100\" selected>100</option>"),
        "limit defaults to 100: {body}"
    );
    assert!(body.contains("value=\"250\""), "limit 250 option: {body}");
    assert!(
        body.contains("status-pill-learning"),
        "status pill colors: {body}"
    );
    assert!(
        body.contains("sort-arrow"),
        "sort arrow on default column: {body}"
    );
}

#[tokio::test]
async fn htmx_filter_returns_only_the_results_fragment() {
    let t = seeded_reader_app().await;
    let mut request = get("/study-list?book=1&status=all&min=1");
    request
        .headers_mut()
        .insert("hx-request", HeaderValue::from_static("true"));
    let (_s, _h, body) = send(router(t.state), request).await;
    assert!(!body.contains("<!DOCTYPE html>"), "body: {body}");
    assert!(body.contains("id=\"analyze-bulk\""), "body: {body}");
    assert!(
        body.contains("class=\"table analyze-table\""),
        "body: {body}"
    );
    assert!(!body.contains("class=\"analyze-filters\""), "body: {body}");
}

#[tokio::test]
async fn analyze_names_filter_uses_the_index() {
    let t = seeded_reader_app().await;
    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "INSERT INTO lemma_text_scans (text_id, fingerprint, model, scanned_at)
             VALUES (1, 'fp', 'model', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO lemma_text_index
                (text_id, surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES (1, 'baum', 'baum', 'Baum', 'PROPN', 1, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO lemma_text_entities (text_id, surface_key, ent_type, hits)
             VALUES (1, 'baum', 'PER', 1)",
            [],
        )
        .unwrap();
    }

    // Without an explicit names parameter, likely names stay hidden.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/study-list?book=1&status=all&min=1"),
    )
    .await;
    assert!(
        !body.contains(">Baum</button>"),
        "names hidden by default: {body}"
    );
    assert!(
        body.contains("Namen ausgeblendet"),
        "hidden names count shown: {body}"
    );

    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/study-list?book=1&status=all&min=1&names=all"),
    )
    .await;
    assert!(body.contains("<select name=\"names\">"), "body: {body}");
    assert!(body.contains("Wahrscheinlicher Name"), "body: {body}");

    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/study-list?book=1&status=all&min=1&names=hide"),
    )
    .await;
    assert!(!body.contains(">Baum</button>"), "body: {body}");

    let (_s, _h, body) = send(
        router(t.state),
        get("/study-list?book=1&status=all&min=1&names=only"),
    )
    .await;
    assert!(body.contains(">Baum</button>"), "body: {body}");
    assert!(!body.contains(">Haus</button>"), "body: {body}");
}

#[tokio::test]
async fn quick_and_bulk_actions_update_and_create_terms() {
    let t = seeded_reader_app().await;
    let (status, headers, _body) = send(
        router(t.state.clone()),
        post_form("/study-list/status", "book=1&key=baum&text=Baum&status=2"),
    )
    .await;
    // Non-HTMX posts redirect back to the book scope (the template posts via
    // HTMX, which gets an empty 200 instead).
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"].to_str().unwrap(), "/study-list?book=1");

    let conn = t.state.pool.get().unwrap();
    let status: i64 = conn
        .query_row(
            "SELECT status FROM terms WHERE text_lc = 'baum'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, Status::Known.as_i32() as i64);
    drop(conn);

    let (status, headers, _body) = send(
        router(t.state.clone()),
        post_form(
            "/study-list/bulk",
            "book=1&selected=ist&action=ignore&status=unknown&min=1&names=all",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(headers["location"]
        .to_str()
        .unwrap()
        .contains("/study-list?book=1&status=unknown&min=1&names=all"));

    let conn = t.state.pool.get().unwrap();
    let status: i64 = conn
        .query_row(
            "SELECT status FROM terms WHERE text_lc = 'ist'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, Status::Ignored.as_i32() as i64);

    let (_s, _h, body) = send(
        router(t.state),
        get("/study-list?book=1&status=known&min=1&names=all"),
    )
    .await;
    assert!(body.contains(">Baum</button>"), "body: {body}");
    assert!(!body.contains(">ist</button>"), "body: {body}");
}

#[tokio::test]
async fn learning_quick_and_bulk_actions_update_terms() {
    let t = seeded_reader_app().await;
    // Per-row Learning button (status=1) sits between Known and Ignore.
    let (status, headers, _body) = send(
        router(t.state.clone()),
        post_form("/study-list/status", "book=1&key=baum&text=Baum&status=1"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"].to_str().unwrap(), "/study-list?book=1");

    let conn = t.state.pool.get().unwrap();
    let status: i64 = conn
        .query_row(
            "SELECT status FROM terms WHERE text_lc = 'baum'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, Status::Learning.as_i32() as i64);
    drop(conn);

    // Bulk Learning button (action=learning), as for a checked Haus row.
    let (status, headers, _body) = send(
        router(t.state.clone()),
        post_form(
            "/study-list/bulk",
            "book=1&selected=haus&action=learning&status=all&min=1&names=all",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(headers["location"]
        .to_str()
        .unwrap()
        .contains("/study-list?book=1&status=all&min=1&names=all"));

    let conn = t.state.pool.get().unwrap();
    let status: i64 = conn
        .query_row(
            "SELECT status FROM terms WHERE text_lc = 'haus'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, Status::Learning.as_i32() as i64);
    drop(conn);

    let (_s, _h, body) = send(
        router(t.state),
        get("/study-list?book=1&status=learning&min=1&names=all"),
    )
    .await;
    assert!(body.contains(">Baum</button>"), "body: {body}");
    assert!(body.contains(">Haus</button>"), "body: {body}");
}

#[tokio::test]
async fn analyze_supports_limit_sort_and_custom_min_count() {
    let t = seeded_reader_app().await;

    // Custom min count: only "ist" occurs twice in the seed text, and
    // limit=all marks the All option selected.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/study-list?book=1&status=all&min=2&limit=all"),
    )
    .await;
    assert!(body.contains(">ist</button>"), "body: {body}");
    assert!(!body.contains(">Baum</button>"), "body: {body}");
    assert!(
        body.contains("<option value=\"all\" selected>Alle</option>"),
        "limit all selected: {body}"
    );

    // Word A-Z sort puts Baum before Haus, shows the arrow, and the
    // header link toggles the direction.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/study-list?book=1&status=all&min=1&sort=word&dir=asc"),
    )
    .await;
    let baum = body.find(">Baum</button>").expect("baum row");
    let haus = body.find(">Haus</button>").expect("haus row");
    assert!(baum < haus, "word sort order: {body}");
    assert!(body.contains("sort-arrow"), "sort arrow: {body}");
    assert!(
        body.contains("sort=word&#38;dir=desc"),
        "toggle dir: {body}"
    );

    // Count ascending puts the 1x words before "ist" (2x).
    let (_s, _h, body) = send(
        router(t.state),
        get("/study-list?book=1&status=all&min=1&sort=count&dir=asc"),
    )
    .await;
    let ist = body.find(">ist</button>").expect("ist row");
    let baum = body.find(">Baum</button>").expect("baum row");
    assert!(baum < ist, "count asc order: {body}");
}

#[tokio::test]
async fn legacy_analyze_url_redirects_to_study_list_book_scope() {
    let t = seeded_reader_app().await;
    let (status, headers, _body) = send(
        router(t.state.clone()),
        get("/texts/1/analyze?status=all&min=1"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        headers["location"].to_str().unwrap(),
        "/study-list?book=1&status=all&min=1"
    );

    // The redirect target renders the book scope.
    let (_s, _h, body) = send(router(t.state), get("/study-list?book=1&status=all&min=1")).await;
    assert!(body.contains(">Baum</button>"), "book scope rows: {body}");
}

#[tokio::test]
async fn library_row_links_to_analyze() {
    let t = seeded_reader_app().await;
    let (_s, _h, body) = send(router(t.state), get("/")).await;
    assert!(body.contains("href=\"/study-list?book=1\""), "body: {body}");
    assert!(body.contains("Wörter lernen"), "body: {body}");
}
