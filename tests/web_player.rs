mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::mkv::sample_mkv;
use common::{get, seed_terms, send, term_id, test_app_with_lang};
use wordbytes::i18n::Lang;
use wordbytes::models::Status;
use wordbytes::web::router;

fn post_subtitle_bytes(uri: &str, bytes: &[u8]) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/octet-stream")
        .body(Body::from(bytes.to_vec()))
        .expect("valid subtitle request")
}

#[tokio::test]
async fn player_page_renders_session_only_controls_and_nav() {
    let t = test_app_with_lang(Lang::En).await;
    let (status, _headers, body) = send(router(t.state.clone()), get("/player")).await;
    assert_eq!(status, StatusCode::OK);
    for hook in [
        "data-nav=\"player\"",
        "data-player-media-input",
        "data-player-subtitle-input",
        "data-player-translation-input",
        "data-player-toggle-primary",
        "data-player-toggle-translation",
        "data-player-toggle-transcript",
        "data-player-toggle-focus",
        "data-player-focus-exit",
        "data-player-mkv-panel",
        "data-player-mkv-primary",
        "data-player-mkv-translation",
        "data-player-mkv-apply",
        "data-player-mkv-status",
        "data-player-subtitle-stack",
        "data-player-stage",
        "data-player-media",
        "data-player-subtitles",
        "data-player-subtitles-translation",
        "data-player-transcript",
        "data-player-transcript-list",
        "data-player-transcript-empty",
        "data-player-breakdown",
        "data-player-breakdown-bar",
        "data-player-breakdown-known",
        "data-player-breakdown-total",
        "data-player-empty",
        "data-player-fullscreen",
        "id=\"term-panel\"",
        "id=\"shortcut-config\"",
        "/static/player.js",
    ] {
        assert!(body.contains(hook), "missing player hook {hook}: {body}");
    }
    assert!(
        body.contains("clickable subtitles") && body.contains("gets saved"),
        "session-only hint missing: {body}"
    );
    assert!(
        body.contains(
            "accept=\"video/*,audio/*,.mkv,.mka,video/x-matroska,audio/x-matroska\""
        ),
        "media picker missing: {body}"
    );

    let (status, headers, js) = send(router(t.state), get("/static/player.js")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers["content-type"]
        .to_str()
        .unwrap()
        .starts_with("text/javascript"));
    for hook in [
        "/player/subtitles",
        "track=translation",
        "createObjectURL",
        "revokeObjectURL",
        "requestAnimationFrame",
        "htmx.process",
        "data-player-subtitles",
        "data-player-translation-input",
        "data-player-toggle-transcript",
        "data-player-transcript-list",
        "data-transcript-row",
        "scrollTo",
        "prefers-reduced-motion",
        "has-transcript",
        "player-focus-mode",
        "data-player-toggle-focus",
        "data-player-focus-exit",
        "data-player-focus-panel-close",
        "data-player-breakdown",
        "aria-pressed",
        "data-player-fullscreen",
        "/player/mkv/tracks",
        "/player/mkv/extract",
        "data-player-mkv-panel",
        "data-player-mkv-primary",
        "data-player-mkv-translation",
        "data-player-mkv-apply",
        "need_more",
        "AbortController",
        "image_subtitle",
    ] {
        assert!(js.contains(hook), "missing player.js hook {hook}: {js}");
    }
}

#[tokio::test]
async fn tokenizes_srt_subtitles_with_statuses_hover_meaning_and_panel_links() {
    let t = test_app_with_lang(Lang::En).await;
    seed_terms(
        &t,
        &[
            ("Haus", "house", Some(10), Status::Known),
            ("Baum", "tree", None, Status::Learning),
        ],
    )
    .await;
    let subtitle = b"1\n00:00:00,500 --> 00:00:02,500\nDas Haus am Baum.\n\n2\n00:00:03,000 --> 00:00:04,000\nKatze!\n";
    let (status, _headers, body) = send(
        router(t.state.clone()),
        post_subtitle_bytes("/player/subtitles", subtitle),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["ok"], true);
    assert_eq!(json["cue_count"], 2);
    let html = json["html"].as_str().unwrap();

    assert!(html.contains("data-start-ms=\"500\""), "html: {html}");
    assert!(html.contains("data-end-ms=\"2500\""), "html: {html}");
    assert!(html.contains("data-key=\"haus\""), "html: {html}");
    assert!(html.contains("status-known"), "html: {html}");
    assert!(html.contains("title=\"house\""), "hover meaning missing: {html}");
    assert!(html.contains("status-learning"), "html: {html}");
    assert!(html.contains("hx-target=\"#term-panel\""), "html: {html}");
    assert!(
        html.contains("context=player") && !html.contains("text_id="),
        "player panel links must not carry a book text id: {html}"
    );
    assert!(
        html.contains("/terms/panel?key=katze"),
        "unknown word must open the creation panel: {html}"
    );
    assert!(html.contains("player-cue-line"), "html: {html}");
}

#[tokio::test]
async fn translation_track_renders_plain_cues_without_vocabulary_spans() {
    let t = test_app_with_lang(Lang::En).await;
    seed_terms(&t, &[("Haus", "house", Some(10), Status::Known)]).await;
    let subtitle = b"1\n00:00:01,000 --> 00:00:02,500\nHello <i>world</i> &amp; you.\nSecond line.\n";
    let (status, _headers, body) = send(
        router(t.state.clone()),
        post_subtitle_bytes("/player/subtitles?track=translation", subtitle),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["ok"], true);
    assert_eq!(json["cue_count"], 1);
    let html = json["html"].as_str().unwrap();
    assert!(html.contains("player-cue-translation"), "html: {html}");
    assert!(html.contains("data-start-ms=\"1000\""), "html: {html}");
    assert!(html.contains("data-end-ms=\"2500\""), "html: {html}");
    assert!(html.contains("Hello world &#38; you."), "html: {html}");
    assert!(html.contains("Second line."), "html: {html}");
    assert!(html.contains("player-cue-line"), "html: {html}");
    assert!(
        !html.contains("class=\"word") && !html.contains("data-key=") && !html.contains("hx-get="),
        "translation must stay plain text without vocabulary spans: {html}"
    );

    let (status, _headers, body) = send(
        router(t.state),
        post_subtitle_bytes("/player/subtitles?track=unknown", subtitle),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["ok"], false);
    assert!(
        json["error"].as_str().unwrap().contains("track"),
        "body: {body}"
    );
}

#[tokio::test]
async fn tokenized_subtitles_honor_hover_meaning_off() {
    let t = test_app_with_lang(Lang::En).await;
    t.state.set_hover_meaning(false);
    seed_terms(&t, &[("Haus", "house", Some(10), Status::Known)]).await;
    let subtitle = b"1\n00:00:01,000 --> 00:00:02,000\nDas Haus.\n";
    let (status, _headers, body) = send(
        router(t.state.clone()),
        post_subtitle_bytes("/player/subtitles", subtitle),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    let html = json["html"].as_str().unwrap();
    assert!(html.contains("data-key=\"haus\""), "html: {html}");
    assert!(
        !html.contains("title=\"house\""),
        "hover meaning must be omitted when disabled: {html}"
    );
}

#[tokio::test]
async fn tokenizes_vtt_multiline_cues_and_rejects_malformed_subtitles() {
    let t = test_app_with_lang(Lang::En).await;
    let vtt = b"WEBVTT\n\n00:01.500 --> 00:03.250 align:start\nErste Zeile\nZweite <b>Zeile</b>\n\n00:00:04.000 --> 00:00:05.000\nEnde\n";
    let (status, _headers, body) = send(
        router(t.state.clone()),
        post_subtitle_bytes("/player/subtitles", vtt),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    let html = json["html"].as_str().unwrap();
    assert_eq!(json["cue_count"], 2);
    assert_eq!(html.matches("player-cue-line").count(), 3, "html: {html}");
    assert!(html.contains("data-start-ms=\"1500\""), "html: {html}");
    assert!(
        html.contains("data-sentence=\"Erste Zeile Zweite Zeile\""),
        "cue words share the full cue sentence across line breaks: {html}"
    );

    let (status, _headers, body) = send(
        router(t.state.clone()),
        post_subtitle_bytes("/player/subtitles", b""),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["ok"], false);
    assert!(json["error"].as_str().unwrap().contains("subtitle"));

    let (status, _headers, body) = send(
        router(t.state.clone()),
        post_subtitle_bytes("/player/subtitles", b"not a subtitle"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["ok"], false);
    assert!(json["error"].as_str().unwrap().contains("subtitle"));

    // Tokenization is read-only: no book or vocabulary rows were created.
    let conn = t.state.pool.get().unwrap();
    let texts: i64 = conn
        .query_row("SELECT COUNT(*) FROM texts", [], |row| row.get(0))
        .unwrap();
    let terms: i64 = conn
        .query_row("SELECT COUNT(*) FROM terms", [], |row| row.get(0))
        .unwrap();
    assert_eq!((texts, terms), (0, 0));
}

#[tokio::test]
async fn mkv_probe_lists_text_and_bitmap_subtitle_tracks() {
    let t = test_app_with_lang(Lang::En).await;
    let file = sample_mkv(32);
    let (status, _headers, body) = send(
        router(t.state.clone()),
        post_subtitle_bytes("/player/mkv/tracks", &file),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["ok"], true);
    assert_eq!(json["need_more"], false);
    let tracks = json["tracks"].as_array().expect("tracks array");
    assert_eq!(tracks.len(), 4);
    assert_eq!(tracks[0]["track_number"], 2);
    assert_eq!(tracks[0]["codec"], "S_TEXT/UTF8");
    assert_eq!(tracks[0]["language"], "ger");
    assert_eq!(tracks[0]["name"], "Deutsch");
    assert_eq!(tracks[0]["is_default"], true);
    assert_eq!(tracks[0]["supported"], true);
    assert_eq!(tracks[0]["unsupported"], serde_json::Value::Null);
    assert_eq!(tracks[1]["track_number"], 3);
    assert_eq!(tracks[1]["codec"], "S_TEXT/ASS");
    assert_eq!(tracks[1]["supported"], true);
    assert_eq!(tracks[2]["track_number"], 4);
    assert_eq!(tracks[2]["supported"], false);
    assert_eq!(tracks[2]["unsupported"], "image_subtitle");
    assert_eq!(tracks[3]["track_number"], 5);
    assert_eq!(tracks[3]["codec"], "S_TEXT/WEBVTT");
    assert_eq!(tracks[3]["language"], "eng");

    // A short prefix is not an error; the browser retries with more bytes.
    let (status, _headers, body) = send(
        router(t.state.clone()),
        post_subtitle_bytes("/player/mkv/tracks", &file[..8]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["ok"], true);
    assert_eq!(json["need_more"], true);
    assert_eq!(json["tracks"].as_array().unwrap().len(), 0);

    let (status, _headers, body) = send(
        router(t.state.clone()),
        post_subtitle_bytes("/player/mkv/tracks", b"not an mkv"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["ok"], false);
    assert!(json["error"].as_str().unwrap().contains("MKV"));

    let (status, _headers, body) = send(
        router(t.state),
        post_subtitle_bytes("/player/mkv/tracks", b""),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
}

#[tokio::test]
async fn mkv_extract_streams_large_body_and_renders_both_selected_tracks() {
    let t = test_app_with_lang(Lang::En).await;
    seed_terms(
        &t,
        &[
            ("Haus", "house", Some(10), Status::Known),
            ("Baum", "tree", None, Status::Learning),
        ],
    )
    .await;
    // More than the 2 MB sidecar subtitle cap; the video block is skipped.
    let file = sample_mkv(3 * 1024 * 1024);
    let (status, _headers, body) = send(
        router(t.state.clone()),
        post_subtitle_bytes("/player/mkv/extract?primary=2&translation=5", &file),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["ok"], true);
    assert_eq!(json["primary"]["cue_count"], 2);
    assert_eq!(json["translation"]["cue_count"], 1);

    let primary = json["primary"]["html"].as_str().unwrap();
    assert!(primary.contains("data-start-ms=\"1000\""), "primary: {primary}");
    assert!(primary.contains("data-end-ms=\"3000\""), "primary: {primary}");
    assert!(primary.contains("data-key=\"haus\""), "primary: {primary}");
    assert!(primary.contains("status-known"), "primary: {primary}");
    assert!(primary.contains("title=\"house\""), "primary: {primary}");
    assert!(primary.contains("status-learning"), "primary: {primary}");
    assert!(primary.contains("data-key=\"katze\""), "primary: {primary}");
    assert!(
        primary.contains("/terms/panel?key=katze"),
        "primary: {primary}"
    );
    assert!(primary.contains("Die Katze schläft."), "primary: {primary}");
    assert!(!primary.contains("Nur ASS."), "unselected track leaked: {primary}");
    assert!(
        !primary.contains("Hello"),
        "translation leaked into primary: {primary}"
    );

    let translation = json["translation"]["html"].as_str().unwrap();
    assert!(translation.contains("data-start-ms=\"1000\""), "translation: {translation}");
    assert!(translation.contains("data-end-ms=\"2500\""), "translation: {translation}");
    assert!(
        translation.contains("Hello &#38; welcome."),
        "translation: {translation}"
    );
    assert!(
        !translation.contains("class=\"word") && !translation.contains("data-key="),
        "translation must remain plain text: {translation}"
    );
}

#[tokio::test]
async fn mkv_extract_supports_translation_only_and_rejects_bad_selections() {
    let t = test_app_with_lang(Lang::En).await;
    seed_terms(&t, &[("Haus", "house", Some(10), Status::Known)]).await;
    let file = sample_mkv(32);

    let (status, _headers, body) = send(
        router(t.state.clone()),
        post_subtitle_bytes("/player/mkv/extract?translation=5", &file),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["ok"], true);
    assert!(json["primary"].is_null());
    assert_eq!(json["translation"]["cue_count"], 1);
    assert!(json["translation"]["html"]
        .as_str()
        .unwrap()
        .contains("Hello &#38; welcome."));

    for (uri, expected) in [
        ("/player/mkv/extract?primary=4", "text subtitle"),
        ("/player/mkv/extract?primary=99", "subtitle track"),
        ("/player/mkv/extract?primary=5&translation=5", "two different"),
        ("/player/mkv/extract", "at least one"),
        ("/player/mkv/extract?primary=abc", "Invalid"),
    ] {
        let (status, _headers, body) = send(
            router(t.state.clone()),
            post_subtitle_bytes(uri, &file),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri} -> {body}");
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(json["ok"], false, "{uri} -> {body}");
        assert!(
            json["error"].as_str().unwrap().contains(expected),
            "{uri} expected {expected:?} in {body}"
        );
    }

    let (status, _headers, body) = send(
        router(t.state.clone()),
        post_subtitle_bytes("/player/mkv/extract?primary=2", b"not an mkv"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["ok"], false);
    assert!(json["error"].as_str().unwrap().contains("MKV file"));

    let truncated = &file[..file.len() / 2];
    let (status, _headers, body) = send(
        router(t.state.clone()),
        post_subtitle_bytes("/player/mkv/extract?primary=2", truncated),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["ok"], false);
    assert!(json["error"].as_str().unwrap().contains("MKV file"));
}

#[tokio::test]
async fn player_panel_context_hides_editable_frequency_rank() {
    let t = test_app_with_lang(Lang::En).await;
    seed_terms(&t, &[("Haus", "house", Some(10), Status::Known)]).await;
    let haus = term_id(&t, "haus").await;
    let (status, _headers, body) = send(
        router(t.state),
        get(&format!("/terms/{haus}/panel?context=player")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Part of speech"), "body: {body}");
    assert!(body.contains("name=\"context\" value=\"player\""), "body: {body}");
    assert!(
        !body.contains("name=\"frequency_rank\""),
        "player panel behaves like reader and hides frequency rank: {body}"
    );
}
