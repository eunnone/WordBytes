mod common;

use axum::http::StatusCode;
use common::{get, post_form, send, test_app_with_lang};
use wordbytes::i18n::Lang;
use wordbytes::models::{ParentSource, Status};
use wordbytes::repo::TermRepo;
use wordbytes::services::{families, import_text};
use wordbytes::web::router;

fn seed(t: &common::TestApp, text: &str, rank: Option<i64>, status: Status) -> i64 {
    let conn = t.state.pool.get().unwrap();
    let repo = TermRepo::new(&conn);
    repo.upsert_seed(text, "", "", rank, status, &[]).unwrap();
    repo.find_by_lc(text).unwrap().unwrap().id
}

#[tokio::test]
async fn frequency_page_shows_starting_level_and_block_mark_controls() {
    let t = test_app_with_lang(Lang::En).await;
    seed(&t, "Haus", Some(1), Status::Unknown);
    seed(&t, "Baum", Some(2), Status::Unknown);
    let (_status, _headers, body) = send(router(t.state), get("/vocabulary/frequency")).await;

    assert!(body.contains("Starting level"), "body: {body}");
    for (cutoff, label) in [
        ("650", "~A1"),
        ("1250", "~A2"),
        ("2500", "~B1"),
        ("5000", "~B2"),
    ] {
        assert!(body.contains(&format!("data-cutoff=\"{cutoff}\"")), "body: {body}");
        assert!(body.contains(label), "body: {body}");
    }
    assert!(body.contains("data-mark-block"), "body: {body}");
    assert!(body.contains("Mark block Known"), "body: {body}");
    assert!(body.contains("data-frequency-confirm-template"), "body: {body}");
    assert!(body.contains("Linked forms update with their family"), "body: {body}");
    assert!(
        body.contains("Learning, Known, and Ignored words will not be changed"),
        "body: {body}"
    );
    assert!(body.contains("data-msg-error-mark"), "body: {body}");
}

#[tokio::test]
async fn preview_and_apply_mark_unknown_preset_known_and_refresh_stats() {
    let t = test_app_with_lang(Lang::En).await;
    let haus = seed(&t, "Haus", Some(1), Status::Unknown);
    seed(&t, "Hund", Some(2), Status::Unknown);
    seed(&t, "Baum", Some(3), Status::Learning);
    seed(&t, "Katze", Some(4), Status::Unknown);
    seed(&t, "Mond", Some(5), Status::Ignored);
    let haeuser = seed(&t, "Häuser", None, Status::Unknown);
    families::link_parent(
        &t.state.pool.get().unwrap(),
        haeuser,
        haus,
        ParentSource::Manual,
    )
    .unwrap();

    let text_id = {
        let mut conn = t.state.pool.get().unwrap();
        let summary = import_text(
            &mut conn,
            "Buch",
            "Haus Hund Katze Baum Mond Häuser.",
            150,
        )
        .unwrap();
        summary.text_id
    };
    // First Library visit computes the initial snapshot inline.
    let (status, _headers, _body) = send(router(t.state.clone()), get("/")).await;
    assert_eq!(status, StatusCode::OK);
    let initial_known: i64 = {
        let conn = t.state.pool.get().unwrap();
        conn.query_row(
            "SELECT known_count FROM text_word_stats WHERE text_id = ?1",
            [text_id],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert_eq!(initial_known, 0);

    // Preview only counts Unknown base words whose family has no non-Unknown rows.
    let (status, _headers, body) = send(
        router(t.state.clone()),
        post_form("/vocabulary/frequency/mark-known/preview", "cutoff=2"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let preview: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(preview["base_words"], 2);
    assert_eq!(preview["linked_forms"], 1);

    let (status, _headers, body) = send(
        router(t.state.clone()),
        post_form("/vocabulary/frequency/mark-known", "cutoff=2"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let result: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(result["base_words"], 2);
    assert_eq!(result["linked_forms"], 1);
    let keys: Vec<&str> = result["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|key| key.as_str().unwrap())
        .collect();
    assert!(keys.contains(&"haus") && keys.contains(&"hund"), "keys: {keys:?}");

    // The bulk mark only dirties affected stats generations; difficulty
    // snapshots stay clean, and the Library refreshes the bar on load.
    {
        let conn = t.state.pool.get().unwrap();
        let (stats_gen, difficulty_gen): (i64, i64) = conn
            .query_row(
                "SELECT stats_dirty_gen, difficulty_dirty_gen
                   FROM text_stats_dirty WHERE text_id = ?1",
                [text_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert!(stats_gen > 0);
        assert_eq!(difficulty_gen, 0);
    }
    let (status, _headers, _body) = send(router(t.state.clone()), get("/")).await;
    assert_eq!(status, StatusCode::OK);

    {
        let conn = t.state.pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        for (key, expected) in [
            ("haus", Status::Known),
            ("häuser", Status::Known),
            ("hund", Status::Known),
            ("baum", Status::Learning),
            ("katze", Status::Unknown),
            ("mond", Status::Ignored),
        ] {
            assert_eq!(
                repo.find_by_lc(key).unwrap().unwrap().status,
                expected,
                "{key}"
            );
        }
        let known: i64 = conn
            .query_row(
                "SELECT known_count FROM text_word_stats WHERE text_id = ?1",
                [text_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(known, 3, "stored library snapshot should refresh");
    }

    // A block action uses the same Unknown-only rule.
    let (status, _headers, body) = send(
        router(t.state.clone()),
        post_form("/vocabulary/frequency/mark-known", "block=0"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let block: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(block["base_words"], 1);
    assert_eq!(block["keys"], serde_json::json!(["katze"]));

    let (status, _headers, body) = send(
        router(t.state),
        post_form("/vocabulary/frequency/mark-known/preview", "cutoff=nope"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    assert!(body.contains("Invalid frequency range"), "body: {body}");
}
