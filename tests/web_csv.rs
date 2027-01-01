mod common;

use std::fs;

use axum::http::StatusCode;
use common::{get, multipart, post_form, post_multipart, seed_terms, send, test_app};
use wordbytes::models::Status;
use wordbytes::web::router;

const MAX_UPLOAD_BYTES: usize = 20 * 1024 * 1024;

/// Reads the value of a hidden input field from the HTML.
fn extract_hidden_value(html: &str, name: &str) -> String {
    let name_marker = format!("name=\"{name}\"");
    let position = html
        .find(&name_marker)
        .unwrap_or_else(|| panic!("verstecktes Feld {name} fehlt"));
    let after_name = &html[position..];
    let value_marker = "value=\"";
    let start = after_name.find(value_marker).expect("value-Attribut fehlt") + value_marker.len();
    let rest = &after_name[start..];
    let end = rest.find('"').expect("value-Attribut endet nicht");
    rest[..end].to_string()
}

#[tokio::test]
async fn import_page_shows_german_form() {
    let t = test_app().await;
    let (status, _h, html) = send(router(t.state), get("/import")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("CSV importieren"));
    assert!(html.contains("action=\"/import/preview\""));
    assert!(html.contains("enctype=\"multipart/form-data\""));
    assert!(html.contains("name=\"file\""));
    assert!(html.contains("name=\"paste\""));
    assert!(html.contains("Vorschau"));
}

#[tokio::test]
async fn preview_shows_counts_without_committing() {
    let t = test_app().await;
    let (ct, body) = multipart("file", "words.csv", b"word,meaning\r\nHaus,house\r\n");
    let (status, _h, html) = send(
        router(t.state.clone()),
        post_multipart("/import/preview", &ct, body),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("1"));
    assert!(html.contains("import_id"));
    assert!(html.contains("Vorschau"));
    assert!(html.contains("Importieren"));
    assert!(html.contains("<dd>1</dd>"), "Vorschau zeigt einen Treffer");

    let conn = t.state.pool.get().unwrap();
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM terms", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0);

    let id = extract_hidden_value(&html, "import_id");
    let path = t.upload_path(&id);
    assert!(path.exists(), "Vorschau speichert den Upload zwischen");
    let _ = fs::remove_file(path);
}

#[tokio::test]
async fn commit_imports_the_saved_upload() {
    let t = test_app().await;
    let (ct, body) = multipart("file", "words.csv", b"word,meaning\r\nHaus,house\r\n");
    let (_s, _h, html) = send(
        router(t.state.clone()),
        post_multipart("/import/preview", &ct, body),
    )
    .await;
    let id = extract_hidden_value(&html, "import_id");

    let (status, _h, result) = send(
        router(t.state.clone()),
        post_form("/import/commit", &format!("import_id={id}")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(result.contains("Import abgeschlossen"));

    let conn = t.state.pool.get().unwrap();
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM terms", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
    assert!(
        !t.upload_path(&id).exists(),
        "Commit entfernt die Zwischendatei"
    );
}

#[tokio::test]
async fn preview_accepts_pasted_csv() {
    let t = test_app().await;
    let (ct, body) = multipart("paste", "", b"word,meaning\r\nBaum,tree\r\n");
    let (status, _h, html) = send(
        router(t.state.clone()),
        post_multipart("/import/preview", &ct, body),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Baum"));

    let id = extract_hidden_value(&html, "import_id");
    let _ = fs::remove_file(t.upload_path(&id));
}

#[tokio::test]
async fn export_returns_csv_attachment() {
    let t = test_app().await;
    seed_terms(&t, &[("Haus", "house", Some(10), Status::Known)]).await;
    let (status, headers, body) = send(router(t.state), get("/export.csv")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers["content-type"]
        .to_str()
        .unwrap()
        .contains("text/csv"));
    assert!(headers["content-disposition"]
        .to_str()
        .unwrap()
        .contains("attachment"));
    assert!(body.starts_with('\u{feff}'), "Export beginnt mit UTF-8-BOM");
    assert!(body.contains("Haus"));
}

#[tokio::test]
async fn export_reuses_vocabulary_filters() {
    let t = test_app().await;
    seed_terms(
        &t,
        &[
            ("Haus", "house", Some(10), Status::Known),
            ("Baum", "tree", Some(20), Status::Unknown),
        ],
    )
    .await;
    let (status, _h, body) = send(router(t.state), get("/export.csv?status=known")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Haus"));
    assert!(!body.contains("Baum"));
}

#[tokio::test]
async fn commit_rejects_path_traversal_import_id() {
    let t = test_app().await;

    // If the intermediate file were located under tmp_dir/../<name>.csv, an
    // attacking import_id would hit exactly this file.
    let sentinel_name = format!("wb_traversal_{}", std::process::id());
    let sentinel = t
        .state
        .config
        .tmp_dir
        .parent()
        .expect("temp dir parent")
        .join(format!("{sentinel_name}.csv"));
    fs::write(&sentinel, b"word,meaning\r\nHaus,house\r\n").expect("Sentinel schreiben");

    let (status, _h, body) = send(
        router(t.state.clone()),
        post_form("/import/commit", &format!("import_id=..%2F{sentinel_name}")),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("Ungültige Import-ID"));
    assert_eq!(
        fs::read(&sentinel).expect("Sentinel unverändert lesbar"),
        b"word,meaning\r\nHaus,house\r\n"
    );

    let conn = t.state.pool.get().unwrap();
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM terms", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0);

    let _ = fs::remove_file(sentinel);
}

#[tokio::test]
async fn oversized_upload_is_rejected_in_german() {
    let t = test_app().await;
    let payload = vec![b'a'; MAX_UPLOAD_BYTES + 1];
    let (ct, body) = multipart("file", "gross.csv", &payload);
    let (status, _h, html) = send(
        router(t.state),
        post_multipart("/import/preview", &ct, body),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        html.contains("zu groß"),
        "Fehlermeldung ist deutsch: {html}"
    );
}

#[tokio::test]
async fn preview_caps_warnings_at_fifty() {
    let t = test_app().await;
    let mut csv = String::from("word,frequency_rank\r\n");
    for i in 0..60 {
        csv.push_str(&format!("wort{i},abc\r\n"));
    }
    let (ct, body) = multipart("file", "warnungen.csv", csv.as_bytes());
    let (status, _h, html) = send(
        router(t.state.clone()),
        post_multipart("/import/preview", &ct, body),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        html.matches("ungültiger Frequenzrang").count(),
        50,
        "nur 50 Warnungen anzeigen"
    );
    assert!(html.contains("… und 10 weitere Warnungen."));

    let id = extract_hidden_value(&html, "import_id");
    let _ = fs::remove_file(t.upload_path(&id));
}

#[tokio::test]
async fn export_respects_sort_direction() {
    let t = test_app().await;
    seed_terms(
        &t,
        &[
            ("Apfel", "apple", Some(1), Status::Known),
            ("Baum", "tree", Some(2), Status::Known),
        ],
    )
    .await;
    let (status, _h, body) = send(
        router(t.state),
        get("/export.csv?sort=alphabetical&dir=desc"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let apfel = body.find("Apfel").expect("Apfel row");
    let baum = body.find("Baum").expect("Baum row");
    assert!(baum < apfel, "descending export should list Baum before Apfel: {body}");
}
