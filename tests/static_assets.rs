//! The static files are embedded in the binary and must not depend on the
//! process's working directory.

mod common;

use std::path::PathBuf;
use std::sync::Mutex;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::{get, seeded_reader_app, send, send_bytes, test_app};
use wordbytes::web::router;

/// Serializes tests in this binary that temporarily change the process cwd.
static CWD_LOCK: Mutex<()> = Mutex::new(());

/// Restores the original working directory even when a test panics.
struct RestoreCwd(PathBuf);

impl Drop for RestoreCwd {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.0);
    }
}

#[tokio::test]
#[allow(clippy::await_holding_lock)] // intentionally serializes the two cwd-sensitive tests in this file
async fn static_assets_are_served_regardless_of_the_working_directory() {
    let _lock = CWD_LOCK.lock().expect("cwd lock");
    let original = std::env::current_dir().expect("Arbeitsverzeichnis");
    let _restore = RestoreCwd(original.clone());
    let elsewhere = tempfile::tempdir().expect("temporäres Verzeichnis");
    std::env::set_current_dir(elsewhere.path()).expect("Arbeitsverzeichnis wechseln");

    let t = test_app().await;
    let (status, headers, body) = send(router(t.state), get("/static/app.css")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "text/css; charset=utf-8");
    assert!(!body.is_empty(), "CSS ist leer");
    assert!(body.contains("--accent"), "CSS wurde nicht ausgeliefert");
    assert!(
        body.contains(".page-jump-form[hidden]"),
        "the hidden page-jump form would be visible again"
    );
}

#[tokio::test]
async fn static_assets_support_etag_revalidation() {
    let t = test_app().await;
    let (status, headers, body) = send(router(t.state.clone()), get("/static/app.css")).await;
    assert_eq!(status, StatusCode::OK);
    let etag = headers["etag"]
        .to_str()
        .expect("ETag ist ASCII")
        .to_string();
    assert!(etag.starts_with('"') && etag.ends_with('"'), "etag: {etag}");
    assert_eq!(headers["cache-control"], "no-cache");
    assert!(!body.is_empty());

    let request = Request::builder()
        .method("GET")
        .uri("/static/app.css")
        .header("if-none-match", &etag)
        .body(Body::empty())
        .unwrap();
    let (status, headers, body) = send_bytes(router(t.state), request).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert_eq!(headers["etag"].to_str().unwrap(), etag);
    assert!(body.is_empty(), "304 must not repeat the asset body");
}

#[tokio::test]
#[allow(clippy::await_holding_lock)] // intentionally serializes the two cwd-sensitive tests in this file
async fn bundled_fonts_are_served_without_external_requests() {
    let _lock = CWD_LOCK.lock().expect("cwd lock");
    let t = test_app().await;
    let (status, headers, body) = send_bytes(
        router(t.state.clone()),
        get("/static/fonts/literata-400-normal.woff2"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "font/woff2");
    assert!(body.len() > 1_000, "font payload is suspiciously small");

    let (status, _headers, css) = send(router(t.state.clone()), get("/static/app.css")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        css.contains("@font-face"),
        "CSS must declare the bundled fonts"
    );
    assert!(css.contains("fonts/literata-400-normal.woff2"));
    assert!(!css.contains("fonts.googleapis"));

    let reader = seeded_reader_app().await;
    let (status, _headers, html) = send(router(reader.state), get("/texts/1/pages/1")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !html.contains("fonts.googleapis"),
        "reader must not call Google Fonts"
    );
    assert!(
        !html.contains("fonts.gstatic"),
        "reader must not preconnect to Google Fonts"
    );
}

/// Consolidated from web_reader.rs::vendored_htmx_is_served.
#[tokio::test]
async fn vendored_htmx_is_served() {
    let t = test_app().await;
    let (status, _h, body) = send(router(t.state.clone()), get("/static/htmx.min.js")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.len() > 1000, "HTMX-Datei ist leer oder abgeschnitten");
    assert!(body.to_lowercase().contains("htmx"));
}

/// Consolidated from web_library.rs::static_stylesheet_is_served (the
/// cwd-independent serving case above asserts the same payload).
#[tokio::test]
async fn stylesheet_is_served() {
    let t = test_app().await;
    let (status, headers, body) = send(router(t.state), get("/static/app.css")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers["content-type"]
        .to_str()
        .unwrap()
        .starts_with("text/css"));
    assert!(!body.trim().is_empty(), "CSS ist leer");
}

#[tokio::test]
async fn app_js_is_served() {
    let t = test_app().await;
    let (status, headers, body) = send(router(t.state), get("/static/app.js")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers["content-type"].to_str().unwrap().contains("javascript"),
        "content-type: {:?}",
        headers["content-type"]
    );
    assert!(body.contains("wordbytes"), "app.js payload suspiciously small");
}
