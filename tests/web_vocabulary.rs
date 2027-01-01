mod common;

use axum::http::{HeaderValue, StatusCode};
use common::{
    get, post_form, seed_terms, seeded_reader_app, send, term_id, term_ids, test_app,
    test_app_with_lang,
};
use wordbytes::i18n::Lang;
use wordbytes::models::{ParentSource, Status};
use wordbytes::services::families;
use wordbytes::web::router;

#[tokio::test]
async fn lists_terms_with_frequency_and_status() {
    let t = test_app().await;
    seed_terms(
        &t,
        &[
            ("Haus", "house", Some(10), Status::Unknown),
            ("gehen", "go", Some(5), Status::Known),
        ],
    )
    .await;
    let (status, _h, body) = send(router(t.state), get("/vocabulary")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Haus"));
    assert!(body.contains("gehen"));
    assert!(body.contains("house"));
    assert!(body.contains("Unbekannt"));
    assert!(body.contains("Bekannt"));
    assert!(body.contains("data-vocabulary-filters"));
}

// Consolidates filters_by_status_and_search, filters_by_part_of_speech and
// invalid_status_and_sort_fall_back_to_defaults (shared seed).
#[tokio::test]
async fn vocabulary_filters_by_status_search_and_pos_with_invalid_fallback() {
    let t = test_app().await;
    seed_terms(
        &t,
        &[
            ("Haus", "house", Some(10), Status::Unknown),
            ("gehen", "go", Some(5), Status::Known),
            ("schön", "beautiful", Some(900), Status::Learning),
            ("der", "the", Some(10), Status::Known),
            ("die", "the", Some(11), Status::Known),
            ("das", "the", Some(12), Status::Known),
        ],
    )
    .await;
    {
        let conn = t.state.pool.get().unwrap();
        for (key, pos) in [
            ("haus", "noun"),
            ("gehen", "verb"),
            ("schön", "adjective"),
            ("der", "article"),
            ("die", "article"),
            ("das", "article"),
        ] {
            conn.execute("UPDATE terms SET pos = ?1 WHERE text_lc = ?2", [pos, key])
                .unwrap();
        }
    }

    // filters_by_status_and_search: status filter.
    let (_s, _h, body) = send(router(t.state.clone()), get("/vocabulary?status=known")).await;
    assert!(body.contains("gehen"), "case status=known: {body}");
    assert!(!body.contains("Haus"), "case status=known: {body}");

    // filters_by_status_and_search: text search.
    let (_s, _h, body) = send(router(t.state.clone()), get("/vocabulary?q=house")).await;
    assert!(body.contains("Haus"), "case q=house: {body}");
    assert!(!body.contains("gehen"), "case q=house: {body}");

    // filters_by_part_of_speech: noun.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/vocabulary?kind=all&pos=noun"),
    )
    .await;
    assert!(body.contains("Wortart"), "case pos=noun: {body}");
    let expected = ">Haus</button></td>";
    assert!(body.contains(expected), "case pos=noun missing {expected}: {body}");
    for unexpected in [
        ">gehen</button></td>",
        ">schön</button></td>",
        ">der</button></td>",
        ">die</button></td>",
        ">das</button></td>",
    ] {
        assert!(
            !body.contains(unexpected),
            "case pos=noun unexpected {unexpected}: {body}"
        );
    }

    // filters_by_part_of_speech: article.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/vocabulary?kind=all&pos=article"),
    )
    .await;
    for expected in [
        ">der</button></td>",
        ">die</button></td>",
        ">das</button></td>",
    ] {
        assert!(body.contains(expected), "case pos=article missing {expected}: {body}");
    }
    assert!(!body.contains(">Haus</button></td>"), "case pos=article: {body}");

    // filters_by_part_of_speech: adjective.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/vocabulary?kind=all&pos=adjective"),
    )
    .await;
    assert!(body.contains(">schön</button></td>"), "case pos=adjective: {body}");
    assert!(!body.contains(">Haus</button></td>"), "case pos=adjective: {body}");

    // invalid_status_and_sort_fall_back_to_defaults.
    let (status, _h, body) = send(
        router(t.state),
        get("/vocabulary?status=unbekannt&sort=zufall"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "case invalid status/sort");
    assert!(body.contains("Haus"), "case invalid status/sort: {body}");
    assert!(body.contains("gehen"), "case invalid status/sort: {body}");
}

#[tokio::test]
async fn shows_colored_articles_for_gendered_nouns() {
    let t = test_app().await;
    seed_terms(
        &t,
        &[
            ("Haus", "house", Some(10), Status::Unknown),
            ("Häuser", "houses", Some(11), Status::Unknown),
            ("Baum", "tree", Some(20), Status::Unknown),
            ("Kind", "child", Some(30), Status::Unknown),
            ("gehen", "go", Some(5), Status::Known),
        ],
    )
    .await;
    {
        let conn = t.state.pool.get().unwrap();
        for (key, gender, pos) in [
            ("haus", "neuter", "noun"),
            ("baum", "masculine", "noun"),
            ("kind", "neuter", "noun"),
            ("gehen", "masculine", "verb"),
        ] {
            let id: i64 = conn
                .query_row("SELECT id FROM terms WHERE text_lc = ?1", [key], |row| {
                    row.get(0)
                })
                .unwrap();
            conn.execute(
                "UPDATE terms SET pos = ?1 WHERE id = ?2",
                rusqlite::params![pos, id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, 'gender', ?2)",
                rusqlite::params![id, gender],
            )
            .unwrap();
        }
        let haus: i64 = conn
            .query_row("SELECT id FROM terms WHERE text_lc = 'haus'", [], |row| {
                row.get(0)
            })
            .unwrap();
        let haeuser: i64 = conn
            .query_row("SELECT id FROM terms WHERE text_lc = 'häuser'", [], |row| {
                row.get(0)
            })
            .unwrap();
        conn.execute("UPDATE terms SET pos = 'noun' WHERE id = ?1", [haeuser])
            .unwrap();
        families::link_parent(&conn, haeuser, haus, ParentSource::Manual).unwrap();
    }
    let (_s, _h, body) = send(router(t.state.clone()), get("/vocabulary?kind=all")).await;
    assert!(
        !body.contains("<th>Artikel</th>"),
        "article column removed: {body}"
    );
    assert!(
        !body.contains("<th>Beispiel</th>"),
        "example column removed: {body}"
    );
    let das = body.find("article-badge article-das").expect("das badge");
    let haus = body.find(">Haus</button></td>").expect("haus word cell");
    assert!(das < haus, "article badge precedes the noun: {body}");
    assert!(
        body.contains("article-badge article-der\">der</span>"),
        "body: {body}"
    );
    assert!(
        body.contains("article-badge article-das\">das</span>"),
        "body: {body}"
    );
    assert!(!body.contains("article-badge article-die"), "body: {body}");

    let (_s, _h, body) = send(router(t.state), get("/vocabulary?kind=form")).await;
    assert!(body.contains(">Häuser</button></td>"), "body: {body}");
    assert!(
        body.contains("article-badge article-das\">das</span>"),
        "form did not inherit its base article: {body}"
    );
}

#[tokio::test]
async fn htmx_filter_returns_results_and_oob_tabs() {
    let t = test_app().await;
    seed_terms(
        &t,
        &[
            ("Haus", "house", Some(10), Status::Unknown),
            ("gehen", "go", Some(5), Status::Known),
        ],
    )
    .await;
    let mut request = get("/vocabulary?q=house&kind=all");
    request
        .headers_mut()
        .insert("hx-request", HeaderValue::from_static("true"));
    let (status, _h, body) = send(router(t.state), request).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body.contains("<!DOCTYPE html>"), "body: {body}");
    assert!(
        !body.contains("class=\"vocabulary-filters\""),
        "body: {body}"
    );
    assert!(body.contains("id=\"vocab-tabs\""), "body: {body}");
    assert!(body.contains("href=\"/vocabulary/frequency\""), "body: {body}");
    assert!(body.contains("id=\"export-link\""), "body: {body}");
    assert!(body.contains("hx-swap-oob=\"true\""), "body: {body}");
    assert!(body.contains(">Haus</button></td>"), "body: {body}");
    assert!(!body.contains(">gehen</button></td>"), "body: {body}");
}

#[tokio::test]
async fn full_page_renders_tabs_and_export_link_once() {
    let t = test_app().await;
    seed_terms(&t, &[("Haus", "house", Some(10), Status::Unknown)]).await;
    let (_status, _h, body) = send(router(t.state), get("/vocabulary")).await;
    assert_eq!(body.matches("id=\"vocab-tabs\"").count(), 1, "body: {body}");
    assert_eq!(
        body.matches("id=\"export-link\"").count(),
        1,
        "body: {body}"
    );
    assert!(!body.contains("hx-swap-oob"), "body: {body}");
}

// Consolidates paginates_at_100_per_page,
// out_of_range_page_clamps_to_last_page, pagination_links_preserve_filters
// and invalid_page_falls_back_to_the_first_page (one seed of 150 terms).
#[tokio::test]
async fn vocabulary_pagination_covers_pages_clamping_filters_and_invalid_page() {
    let t = test_app().await;
    let words: Vec<String> = (0..150).map(|i| format!("wort{i:03}")).collect();
    let refs: Vec<(&str, &str, Option<i64>, Status)> = words
        .iter()
        .map(|w| (w.as_str(), "", None, Status::Unknown))
        .collect();
    seed_terms(&t, &refs).await;

    // paginates_at_100_per_page.
    let (_s, _h, body1) = send(router(t.state.clone()), get("/vocabulary?page=1")).await;
    let (_s, _h, body2) = send(router(t.state.clone()), get("/vocabulary?page=2")).await;
    assert!(body1.contains("wort000"), "case paginates page=1: {body1}");
    assert!(!body1.contains("wort100"), "case paginates page=1: {body1}");
    assert!(body2.contains("wort100"), "case paginates page=2: {body2}");
    assert!(!body2.contains("wort000"), "case paginates page=2: {body2}");
    assert!(
        body1.contains("1\u{2013}100 von 150"),
        "case paginates range page 1: {body1}"
    );
    assert!(body1.contains("pagination-next"), "case paginates next link: {body1}");
    assert!(
        body1.contains("pagination-jump-input"),
        "case paginates page jump input: {body1}"
    );
    assert!(
        !body1.contains("pagination-prev"),
        "case paginates no previous link on page 1: {body1}"
    );
    assert!(
        body2.contains("101\u{2013}150 von 150"),
        "case paginates range page 2: {body2}"
    );
    assert!(
        body2.contains("pagination-prev"),
        "case paginates previous link on page 2: {body2}"
    );

    // out_of_range_page_clamps_to_last_page.
    let (status, _h, body) = send(router(t.state.clone()), get("/vocabulary?page=99")).await;
    assert_eq!(status, StatusCode::OK, "case out-of-range page=99");
    assert!(body.contains("wort100"), "case out-of-range page=99: {body}");
    assert!(body.contains("Seite 2 von 2"), "case out-of-range page=99: {body}");
    assert!(
        !body.contains("Keine Vokabeln gefunden"),
        "case out-of-range page=99: {body}"
    );

    // pagination_links_preserve_filters.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/vocabulary?q=wort&status=unknown&sort=alphabetical&page=1"),
    )
    .await;
    assert!(
        body.contains(
            "href=\"/vocabulary?q=wort&#38;status=unknown&#38;sort=alphabetical&#38;dir=asc&#38;kind=base&#38;page=2\""
        ),
        "case pagination links preserve filters: {body}"
    );

    // invalid_page_falls_back_to_the_first_page (first of two pages here).
    let (status, _h, body) = send(router(t.state), get("/vocabulary?page=abc")).await;
    assert_eq!(status, StatusCode::OK, "case invalid page=abc");
    assert!(body.contains("wort000"), "case invalid page=abc: {body}");
    assert!(!body.contains("wort100"), "case invalid page=abc: {body}");
    assert!(body.contains("Seite 1 von 2"), "case invalid page=abc: {body}");
}

#[tokio::test]
async fn bulk_status_updates_only_selected_ids() {
    let t = test_app().await;
    seed_terms(
        &t,
        &[
            ("a", "", None, Status::Unknown),
            ("b", "", None, Status::Unknown),
        ],
    )
    .await;
    let ids = term_ids(&t, &["a", "b"]).await;
    let (a, b) = (ids[0], ids[1]);

    let body = format!("term_ids={a}&status=2");
    let (status, headers, _r) = send(
        router(t.state.clone()),
        post_form("/vocabulary/bulk-status", &body),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/vocabulary");

    let conn = t.state.pool.get().unwrap();
    let sa: i64 = conn
        .query_row("SELECT status FROM terms WHERE id=?1", [a], |r| r.get(0))
        .unwrap();
    let sb: i64 = conn
        .query_row("SELECT status FROM terms WHERE id=?1", [b], |r| r.get(0))
        .unwrap();
    assert_eq!((sa, sb), (2, 0));
}

#[tokio::test]
async fn bulk_status_preserves_filter_sort_and_page() {
    let t = test_app().await;
    seed_terms(&t, &[("Haus", "", None, Status::Unknown)]).await;
    let ids = term_ids(&t, &["Haus"]).await;

    let (status, headers, _r) = send(
        router(t.state.clone()),
        post_form(
            "/vocabulary/bulk-status",
            &format!(
                "term_ids={}&status=2&q=Haus&filter_status=unknown&sort=alphabetical&page=2",
                ids[0]
            ),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        headers["location"],
        "/vocabulary?q=Haus&status=unknown&sort=alphabetical&page=2"
    );
}

#[tokio::test]
async fn bulk_status_all_updates_every_filtered_term_only() {
    let t = test_app().await;

    // 120 unknown matches (> one page), 5 known matches, and one
    // non-matching exclusion.
    let mut seeds: Vec<(String, String, Option<i64>, Status)> = Vec::new();
    for i in 0..120 {
        seeds.push((
            format!("treffer{i:03}"),
            String::new(),
            None,
            Status::Unknown,
        ));
    }
    for i in 0..5 {
        seeds.push((
            format!("treffer-bekannt{i}"),
            String::new(),
            None,
            Status::Known,
        ));
    }
    seeds.push(("ausschluss".into(), String::new(), None, Status::Unknown));
    let refs: Vec<(&str, &str, Option<i64>, Status)> = seeds
        .iter()
        .map(|(word, meaning, rank, status)| (word.as_str(), meaning.as_str(), *rank, *status))
        .collect();
    seed_terms(&t, &refs).await;

    let (status, _h, _body) = send(
        router(t.state.clone()),
        post_form(
            "/vocabulary/bulk-status",
            "all=1&q=treffer&filter_status=unknown&sort=alphabetical&status=3",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);

    let conn = t.state.pool.get().unwrap();
    let ignored: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM terms WHERE text_lc LIKE 'treffer%' AND status=3",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let known: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM terms WHERE text_lc LIKE 'treffer%' AND status=2",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let excluded: i64 = conn
        .query_row(
            "SELECT status FROM terms WHERE text_lc='ausschluss'",
            [],
            |r| r.get(0),
        )
        .unwrap();

    assert_eq!(ignored, 120, "alle 120 gefilterten Treffer ändern");
    assert_eq!(known, 5, "bereits bekannte Treffer bleiben unberührt");
    assert_eq!(excluded, 0, "nicht passende Vokabel bleibt unberührt");
}

// Consolidates manual_add_creates_term_and_redirects,
// manual_add_with_empty_rank_stores_null,
// manual_add_applies_status_to_existing_term and
// manual_add_rejects_invalid_status_without_creating_a_term (distinct words).
#[tokio::test]
async fn manual_add_covers_create_empty_rank_existing_and_invalid_status() {
    let t = test_app().await;
    // Pre-seeded for the existing-term case (word "Katze").
    seed_terms(&t, &[("Katze", "cat", Some(20), Status::Known)]).await;

    // manual_add_creates_term_and_redirects ("Haus").
    let (status, headers, _r) = send(
        router(t.state.clone()),
        post_form(
            "/vocabulary",
            "text=Haus&meaning=house&example_sentence=&frequency_rank=10&status=1",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER, "case manual-add creates Haus");
    assert_eq!(headers["location"], "/vocabulary", "case manual-add creates Haus");
    {
        let conn = t.state.pool.get().unwrap();
        let (m, s, rank): (String, i64, Option<i64>) = conn
            .query_row(
                "SELECT meaning, status, frequency_rank FROM terms WHERE text_lc='haus'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            (m.as_str(), s, rank),
            ("house", 1, Some(10)),
            "case manual-add creates Haus"
        );
    }

    // manual_add_with_empty_rank_stores_null ("Baum").
    let (_s, _h, _r) = send(
        router(t.state.clone()),
        post_form(
            "/vocabulary",
            "text=Baum&meaning=tree&example_sentence=&frequency_rank=&status=0",
        ),
    )
    .await;
    {
        let conn = t.state.pool.get().unwrap();
        let rank: Option<i64> = conn
            .query_row(
                "SELECT frequency_rank FROM terms WHERE text_lc='baum'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(rank, None, "case manual-add empty rank Baum");
    }

    // manual_add_applies_status_to_existing_term ("Katze": Known -> Learning).
    let (status, headers, _r) = send(
        router(t.state.clone()),
        post_form(
            "/vocabulary",
            "text=Katze&meaning=cat2&example_sentence=&frequency_rank=20&status=1",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER, "case manual-add existing Katze");
    assert_eq!(
        headers["location"], "/vocabulary",
        "case manual-add existing Katze"
    );
    {
        let conn = t.state.pool.get().unwrap();
        let (m, s): (String, i64) = conn
            .query_row(
                "SELECT meaning, status FROM terms WHERE text_lc='katze'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((m.as_str(), s), ("cat2", 1), "case manual-add existing Katze");
    }

    // manual_add_rejects_invalid_status_without_creating_a_term ("Vogel").
    let (status, _h, body) = send(
        router(t.state.clone()),
        post_form(
            "/vocabulary",
            "text=Vogel&meaning=bird&example_sentence=&frequency_rank=&status=9",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "case manual-add invalid status Vogel");
    assert!(body.contains("Ungültiger Status"), "case manual-add invalid status Vogel: {body}");
    {
        let conn = t.state.pool.get().unwrap();
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM terms WHERE text_lc='vogel'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 0, "case manual-add invalid status Vogel must not create a term");
    }
}

// Consolidates bulk_status_rejects_invalid_status_without_changing_rows,
// bulk_status_rejects_non_numeric_status_without_changing_rows and
// bulk_status_rejects_missing_status_without_changing_rows.
#[tokio::test]
async fn bulk_status_rejects_bad_status_payloads_without_changing_rows() {
    let t = test_app().await;
    seed_terms(&t, &[("a", "", None, Status::Unknown)]).await;
    let ids = term_ids(&t, &["a"]).await;

    let cases: Vec<(&str, String)> = vec![
        (
            "invalid status=9",
            format!("term_ids={}&status=9", ids[0]),
        ),
        (
            "non-numeric status=abc",
            format!("term_ids={}&status=abc", ids[0]),
        ),
        ("missing status", format!("term_ids={}", ids[0])),
    ];
    for (case, payload) in cases {
        // Reset before each case so a change cannot leak into the next one.
        {
            let conn = t.state.pool.get().unwrap();
            conn.execute(
                "UPDATE terms SET status = 0 WHERE id = ?1",
                [ids[0]],
            )
            .unwrap();
        }
        let (status, _h, body) = send(
            router(t.state.clone()),
            post_form("/vocabulary/bulk-status", &payload),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "case bulk-status rejects {case}");
        assert!(
            body.contains("Ungültiger Status"),
            "case bulk-status rejects {case}: {body}"
        );
        let conn = t.state.pool.get().unwrap();
        let stored: i64 = conn
            .query_row("SELECT status FROM terms WHERE id=?1", [ids[0]], |r| r.get(0))
            .unwrap();
        assert_eq!(stored, 0, "case bulk-status rejects {case} must not change rows");
    }
}

#[tokio::test]
async fn empty_state_is_german() {
    let t = test_app().await;
    let (status, _h, body) = send(router(t.state), get("/vocabulary")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Keine Vokabeln"));
}

#[tokio::test]
async fn column_headers_sort_the_list() {
    let t = test_app().await;
    seed_terms(
        &t,
        &[
            ("bwort", "", Some(2), Status::Known),
            ("awort", "", Some(1), Status::Unknown),
            ("cwort", "", Some(3), Status::Learning),
        ],
    )
    .await;

    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/vocabulary?sort=alphabetical&dir=asc"),
    )
    .await;
    let a = body.find(">awort</button></td>").expect("awort row");
    let b = body.find(">bwort</button></td>").expect("bwort row");
    let c = body.find(">cwort</button></td>").expect("cwort row");
    assert!(a < b && b < c, "word asc order: {body}");
    assert!(
        body.contains("sort=alphabetical&#38;dir=desc"),
        "word header toggles: {body}"
    );

    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/vocabulary?sort=alphabetical&dir=desc"),
    )
    .await;
    let a = body.find(">awort</button></td>").expect("awort row");
    let c = body.find(">cwort</button></td>").expect("cwort row");
    assert!(c < a, "word desc order: {body}");

    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/vocabulary?sort=status&dir=asc"),
    )
    .await;
    let a = body.find(">awort</button></td>").expect("awort row");
    let b = body.find(">bwort</button></td>").expect("bwort row");
    let c = body.find(">cwort</button></td>").expect("cwort row");
    assert!(a < c && c < b, "status asc order: {body}");

    let (_s, _h, body) = send(router(t.state), get("/vocabulary")).await;
    let a = body.find(">awort</button></td>").expect("awort row");
    let b = body.find(">bwort</button></td>").expect("bwort row");
    assert!(a < b, "frequency default order: {body}");
    assert!(
        body.contains("sort=frequency&#38;dir=desc"),
        "frequency header toggles: {body}"
    );
}

#[tokio::test]
async fn screen_uses_german_labels_and_actions() {
    let t = test_app().await;
    seed_terms(&t, &[("Haus", "house", Some(10), Status::Unknown)]).await;
    let (_s, _h, body) = send(router(t.state), get("/vocabulary")).await;
    for label in [
        "Vokabeln",
        "Suchen",
        "Status",
        "Hinzufügen",
        "CSV importieren",
        "CSV exportieren",
        "Unbekannt",
        "Lernend",
        "Bekannt",
        "Ignoriert",
    ] {
        assert!(
            body.contains(label),
            "fehlende deutsche Beschriftung: {label}"
        );
    }
    assert!(
        !body.contains("<select name=\"sort\"") && body.contains("sort-header"),
        "sorting lives on the column headers: {body}"
    );
}

#[tokio::test]
async fn rows_open_the_reused_term_panel() {
    let t = test_app().await;
    seed_terms(&t, &[("Haus", "house", Some(10), Status::Unknown)]).await;
    let ids = term_ids(&t, &["Haus"]).await;
    let (_s, _h, body) = send(router(t.state), get("/vocabulary")).await;
    assert!(body.contains(&format!("hx-get=\"/terms/{}/panel\"", ids[0])));
    assert!(body.contains("hx-target=\"#term-panel\""));
    assert!(body.contains("id=\"term-panel\""));
    assert!(body.contains("class=\"link-button vocabulary-word-button\""));
    assert!(
        !body.contains(">Edit<"),
        "edit button column is gone: {body}"
    );
    assert!(
        !body.contains(">Bearbeiten<"),
        "edit button column is gone: {body}"
    );
}

#[tokio::test]
async fn bulk_controls_are_neutral_and_confirmed_and_rows_carry_status_data() {
    let t = test_app().await;
    seed_terms(&t, &[("Haus", "house", Some(10), Status::Unknown)]).await;
    let ids = term_ids(&t, &["Haus"]).await;
    let (_s, _h, body) = send(router(t.state), get("/vocabulary")).await;

    assert!(body.contains("data-confirm-bulk"));
    assert!(body.contains("data-count=\"1\""));
    assert!(body.contains(">Status wählen</option>"));
    assert!(body.contains("name=\"filter_status\""));
    assert!(body.contains("name=\"page\""));
    assert!(body.contains("class=\"advanced-settings\""));
    assert!(body.contains("advanced-warning"));
    assert!(body.contains("mit Vorsicht"));
    assert!(body.contains("Ausgewählte setzen"));
    assert!(!body.contains("class=\"advanced-settings\" open"));
    assert!(body.contains(&format!("data-term-id=\"{}\"", ids[0])));
    assert!(body.contains("data-key=\"haus\""));
    assert!(body.contains("data-status=\"status-unknown\""));
    assert!(body.contains("class=\"panel-layout\""));
}

#[tokio::test]
async fn new_term_form_renders_fields() {
    let t = test_app().await;
    let (status, _h, body) = send(router(t.state), get("/vocabulary/new")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("name=\"text\""));
    assert!(body.contains("name=\"meaning\""));
    assert!(body.contains("name=\"example_sentence\""));
    assert!(body.contains("name=\"frequency_rank\""));
    assert!(body.contains("name=\"status\""));
    assert!(body.contains("name=\"parent\""));
    assert!(body.contains("Hinzufügen"));
}

#[tokio::test]
async fn adding_a_word_with_a_base_word_links_and_inherits() {
    let t = test_app().await;
    seed_terms(&t, &[("Junge", "boy", Some(500), Status::Known)]).await;
    let base_id = term_id(&t, "junge").await;

    let (status, _h, _body) = send(
        router(t.state.clone()),
        post_form(
            "/vocabulary",
            "text=Jungen&meaning=&example_sentence=&frequency_rank=&parent=Junge&status=0",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);

    let conn = t.state.pool.get().unwrap();
    let (parent_id, status): (Option<i64>, i64) = conn
        .query_row(
            "SELECT parent_id, status FROM terms WHERE text_lc = 'jungen'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(parent_id, Some(base_id), "Jungen must link to Junge");
    assert_eq!(status, 2, "the form inherits the family's Known status");
}

#[tokio::test]
async fn cleanup_button_counts_and_deletes_only_untouched_unknowns() {
    let t = test_app().await;
    seed_terms(
        &t,
        &[
            ("Haus", "", None, Status::Unknown),
            ("Baum", "tree", None, Status::Unknown),
            ("Katze", "", None, Status::Known),
        ],
    )
    .await;

    let (_s, _h, body) = send(router(t.state.clone()), get("/vocabulary")).await;
    assert!(
        body.contains("Unberührte Unbekannte löschen (1)"),
        "body: {body}"
    );
    assert!(
        body.contains("auch aus CSV importierte Wörter ohne Inhalt"),
        "cleanup hint must warn about bare CSV rows: {body}"
    );

    let (status, headers, _) = send(
        router(t.state.clone()),
        post_form("/vocabulary/cleanup-unknown", ""),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/vocabulary?cleaned=1");

    let (_s, _h, body) = send(router(t.state.clone()), get("/vocabulary?cleaned=1")).await;
    assert!(
        body.contains("1 unberührtes unbekanntes Wort entfernt"),
        "body: {body}"
    );
    assert!(!body.contains("Unberührte Unbekannte löschen"));

    let conn = t.state.pool.get().unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM terms", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 2);
}

#[tokio::test]
async fn base_and_form_tabs_split_word_families() {
    let t = test_app_with_lang(Lang::En).await;
    seed_terms(
        &t,
        &[
            ("Haus", "house", Some(1), Status::Known),
            ("Häuser", "", None, Status::Unknown),
        ],
    )
    .await;
    let ids = term_ids(&t, &["Haus", "Häuser"]).await;
    {
        let conn = t.state.pool.get().unwrap();
        families::link_parent(&conn, ids[1], ids[0], ParentSource::Manual).unwrap();
    }

    let (_s, _h, base) = send(router(t.state.clone()), get("/vocabulary?kind=base")).await;
    assert!(base.contains(&format!("data-term-id=\"{}\"", ids[0])));
    assert!(!base.contains(&format!("data-term-id=\"{}\"", ids[1])));
    assert!(base.contains("1 form"));

    let (_s, _h, form) = send(router(t.state.clone()), get("/vocabulary?kind=form")).await;
    assert!(form.contains(&format!("data-term-id=\"{}\"", ids[1])));
    assert!(!form.contains(&format!("data-term-id=\"{}\"", ids[0])));
    assert!(form.contains(">Haus</button>"));
    assert!(form.contains("name=\"kind\" value=\"form\""));

    let (_s, _h, all) = send(router(t.state), get("/vocabulary?kind=all")).await;
    assert!(all.contains(&format!("data-term-id=\"{}\"", ids[0])));
    assert!(all.contains(&format!("data-term-id=\"{}\"", ids[1])));
}

#[tokio::test]
async fn base_form_count_links_to_that_bases_forms() {
    let t = test_app_with_lang(Lang::En).await;
    seed_terms(
        &t,
        &[
            ("Haus", "house", Some(1), Status::Known),
            ("Häuser", "", None, Status::Unknown),
            ("Häusern", "", None, Status::Unknown),
            ("Baum", "tree", Some(2), Status::Known),
            ("Bäume", "", None, Status::Unknown),
        ],
    )
    .await;
    let ids = term_ids(&t, &["Haus", "Häuser", "Häusern", "Baum", "Bäume"]).await;
    {
        let conn = t.state.pool.get().unwrap();
        families::link_parent(&conn, ids[1], ids[0], ParentSource::Manual).unwrap();
        families::link_parent(&conn, ids[2], ids[0], ParentSource::Manual).unwrap();
        families::link_parent(&conn, ids[4], ids[3], ParentSource::Manual).unwrap();
    }

    let (_s, _h, base) = send(router(t.state.clone()), get("/vocabulary?kind=base")).await;
    let link = base
        .lines()
        .find(|line| line.contains("base=haus"))
        .unwrap_or_default();
    assert!(link.contains("kind=form"));
    assert!(link.contains("base=haus"));
    assert!(base.contains("2 forms"));

    let (_s, _h, forms) = send(
        router(t.state.clone()),
        get("/vocabulary?kind=form&base=haus"),
    )
    .await;
    // The scoped Forms view needs no "Forms of … / Show all forms" banner:
    // the Forms tab above already clears the base filter.
    assert!(!forms.contains("Show all forms"), "body: {forms}");
    assert!(!forms.contains("Forms of"), "body: {forms}");
    assert!(forms.contains(&format!("data-term-id=\"{}\"", ids[1])));
    assert!(forms.contains(&format!("data-term-id=\"{}\"", ids[2])));
    assert!(!forms.contains(&format!("data-term-id=\"{}\"", ids[4])));
    assert!(!forms.contains(&format!("data-term-id=\"{}\"", ids[3])));

    let (_s, _h, exported) = send(router(t.state), get("/export.csv?kind=form&base=haus")).await;
    assert!(exported.contains("Häuser"));
    assert!(exported.contains("Häusern"));
    assert!(!exported.contains("Bäume"));
}

#[tokio::test]
async fn form_rows_show_the_base_frequency_rank_not_their_own() {
    let t = test_app_with_lang(Lang::En).await;
    seed_terms(
        &t,
        &[
            ("Haus", "house", Some(10), Status::Known),
            ("Häuser", "", Some(999), Status::Unknown),
        ],
    )
    .await;
    let ids = term_ids(&t, &["Haus", "Häuser"]).await;
    {
        let conn = t.state.pool.get().unwrap();
        // A legacy rank stored directly on the form must not be shown.
        conn.execute(
            "UPDATE terms SET parent_id = ?1, frequency_rank = 999 WHERE id = ?2",
            [ids[0], ids[1]],
        )
        .unwrap();
    }
    let (_s, _h, body) = send(router(t.state), get("/vocabulary?kind=form&base=haus")).await;
    assert!(body.contains("<td>10</td>"), "base rank missing: {body}");
    assert!(!body.contains("999"), "form's own rank leaked: {body}");
}

#[tokio::test]
async fn form_export_only_contains_form_rows() {
    let t = test_app().await;
    seed_terms(
        &t,
        &[
            ("Haus", "house", Some(1), Status::Known),
            ("Häuser", "", None, Status::Unknown),
        ],
    )
    .await;
    let ids = term_ids(&t, &["Haus", "Häuser"]).await;
    {
        let conn = t.state.pool.get().unwrap();
        families::link_parent(&conn, ids[1], ids[0], ParentSource::Manual).unwrap();
    }
    let (_s, _h, body) = send(router(t.state), get("/export.csv?kind=form")).await;
    assert!(body.contains("Häuser"));
    assert!(!body.contains("Haus,"));
}

#[tokio::test]
async fn manual_parent_link_promotes_and_can_be_detached() {
    let t = seeded_reader_app().await;
    seed_terms(&t, &[("Häuser", "", None, Status::Unknown)]).await;
    let haus = term_id(&t, "haus").await;
    let haeuser = term_id(&t, "häuser").await;

    let (status, headers, _) = send(
        router(t.state.clone()),
        post_form(&format!("/terms/{haeuser}/parent"), "parent=Haus"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["hx-refresh"], "true");
    {
        let conn = t.state.pool.get().unwrap();
        let (parent, stored): (Option<i64>, i64) = conn
            .query_row(
                "SELECT parent_id, status FROM terms WHERE id=?1",
                [haeuser],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(parent, Some(haus));
        assert_eq!(stored, 2);
    }

    let (_s, _h, panel) = send(
        router(t.state.clone()),
        get(&format!("/terms/{haeuser}/panel")),
    )
    .await;
    assert!(panel.contains("Aktuelles Basiswort:"));
    // The form shares the base's meaning: it is pre-filled in the field,
    // and the base name links to the base's panel.
    assert!(
        panel.contains("name=\"meaning\">house</textarea>"),
        "{panel}"
    );
    assert!(!panel.contains("Bedeutung des Basisworts:"));
    assert!(panel.contains(&format!(r#"href="/terms/{haus}/panel?context="#)));

    let (status, headers, _) = send(
        router(t.state.clone()),
        post_form(&format!("/terms/{haeuser}/parent/detach"), ""),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["hx-refresh"], "true");
    let conn = t.state.pool.get().unwrap();
    let parent: Option<i64> = conn
        .query_row("SELECT parent_id FROM terms WHERE id=?1", [haeuser], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(parent, None);
}

#[tokio::test]
async fn dictionary_lookup_buttons_are_prominent_without_meaning() {
    let t = test_app_with_lang(Lang::En).await;
    seed_terms(
        &t,
        &[
            ("Apfel", "", None, Status::Unknown),
            ("Haus", "house", Some(1), Status::Known),
        ],
    )
    .await;

    let (_s, _h, body) = send(router(t.state), get("/vocabulary")).await;
    assert!(
        body.contains(
            "class=\"dict-lookup dict-lookup-prominent\" href=\"https://www.dict.cc/?s=Apfel\""
        ),
        "missing-meaning lookup should be prominent: {body}"
    );
    assert!(
        !body.contains("No meaning"),
        "no repeated missing-meaning phrase in table rows: {body}"
    );
    assert!(
        body.contains("class=\"meaning-missing\""),
        "muted empty marker missing: {body}"
    );
    assert!(
        body.contains(
            "class=\"dict-lookup dict-lookup-compact\" href=\"https://www.dict.cc/?s=Haus\""
        ),
        "known word lookup should be compact: {body}"
    );
    assert_eq!(
        body.matches("data-dict-lookup").count(),
        2,
        "every word row should have a lookup link: {body}"
    );
}

#[tokio::test]
async fn rows_per_page_limits_the_list_and_keeps_the_setting_in_links() {
    let t = test_app().await;
    let mut terms: Vec<(String, String, Option<i64>, Status)> = Vec::new();
    for index in 0..30 {
        terms.push((format!("Wort{index:02}"), format!("meaning {index}"), None, Status::Unknown));
    }
    let refs: Vec<(&str, &str, Option<i64>, Status)> = terms
        .iter()
        .map(|(word, meaning, rank, status)| (word.as_str(), meaning.as_str(), *rank, *status))
        .collect();
    seed_terms(&t, &refs).await;
    let (status, _h, body) = send(router(t.state), get("/vocabulary?per_page=25&kind=all")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("1–25 von 30"), "range missing: {body}");
    assert!(body.contains("per_page=25"), "page size lost in links: {body}");
}
