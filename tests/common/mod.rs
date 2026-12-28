#![allow(dead_code)]

pub mod mkv;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use std::io::{Cursor, Write};
use tower::ServiceExt;
use wordbytes::config::Config;
use wordbytes::i18n::Lang;
use wordbytes::models::Status;
use wordbytes::repo::TermRepo;
use wordbytes::services::import_text;
use wordbytes::shortcuts::Shortcuts;
use wordbytes::text::normalize_key;
use wordbytes::web::state::AppState;

/// A test application with its own temporary database.
///
/// The [`tempfile::TempDir`] must stay alive as long as the database is in
/// use; it is therefore kept in the struct and only dropped at the end.
pub struct TestApp {
    pub state: AppState,
    _dir: tempfile::TempDir,
}

impl TestApp {
    /// Path of a temporary CSV upload stored by the app under its temp dir.
    pub fn upload_path(&self, import_id: &str) -> std::path::PathBuf {
        self.state.config.tmp_dir.join(format!("{import_id}.csv"))
    }
}

/// Creates a test application with a German UI. The existing tests check
/// German texts; English tests use [`test_app_with_lang`].
pub async fn test_app() -> TestApp {
    test_app_with_lang(Lang::De).await
}

/// Creates a test application with the requested UI language.
pub async fn test_app_with_lang(lang: Lang) -> TestApp {
    let dir = tempfile::tempdir().expect("temporäres Verzeichnis");
    let db_path = dir.path().join("test.db");
    let pool = wordbytes::db::init_pool(&db_path).expect("Datenbankpool");
    {
        let mut conn = pool.get().expect("Datenbankverbindung");
        wordbytes::db::run_migrations(&mut conn).expect("Migrationen");
    }
    let tmp_dir = dir.path().join("tmp");
    let config = Config {
        port: 0,
        db_path: db_path.clone(),
        tmp_dir,
        open_browser: false,
        ..Config::default()
    };
    TestApp {
        state: AppState::new(pool, config, lang, Shortcuts::default()),
        _dir: dir,
    }
}

/// A test application with an imported sample text. The word `haus` is
/// known, has the meaning `house`, and the frequency rank 10.
pub async fn seeded_reader_app() -> TestApp {
    let t = test_app().await;
    {
        let mut conn = t.state.pool.get().expect("Datenbankverbindung");
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "house", "", Some(10), Status::Known, &[])
            .expect("haus anlegen");
        import_text(
            &mut conn,
            "Beispiel",
            "Das Haus ist groß. Der Baum ist grün.",
            150,
        )
        .expect("Beispieltext importieren");
    }
    t
}

/// Creates the given vocabulary entries via the repository.
pub async fn seed_terms(t: &TestApp, terms: &[(&str, &str, Option<i64>, Status)]) {
    let conn = t.state.pool.get().expect("Datenbankverbindung");
    let repo = TermRepo::new(&conn);
    for (text, meaning, rank, status) in terms {
        repo.upsert_seed(text, meaning, "", *rank, *status, &[])
            .expect("Vokabel anlegen");
    }
}

/// Returns the IDs of the vocabulary entries in the order of the given keys.
pub async fn term_ids(t: &TestApp, keys: &[&str]) -> Vec<i64> {
    let conn = t.state.pool.get().expect("Datenbankverbindung");
    keys.iter()
        .map(|key| {
            conn.query_row(
                "SELECT id FROM terms WHERE text_lc = ?1",
                [normalize_key(key)],
                |row| row.get(0),
            )
            .expect("Vokabel vorhanden")
        })
        .collect()
}

/// Returns the ID of the vocabulary entry with the normalized key `key`.
pub async fn term_id(t: &TestApp, key: &str) -> i64 {
    let key = normalize_key(key);
    let conn = t.state.pool.get().expect("Datenbankverbindung");
    conn.query_row("SELECT id FROM terms WHERE text_lc = ?1", [key], |row| {
        row.get(0)
    })
    .expect("Vokabel vorhanden")
}

/// Builds a GET request without a body.
pub fn get(uri: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(uri)
        .body(Body::empty())
        .expect("gültige GET-Anfrage")
}

/// Builds a POST request with an `application/x-www-form-urlencoded` body.
pub fn post_form(uri: &str, body: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(body.to_owned()))
        .expect("gültige POST-Anfrage")
}

/// Builds a POST request with a multipart body consisting of exactly one field.
///
/// Returns the `Content-Type` including the boundary and the finished body. For
/// the `paste` field, `filename` stays empty.
pub fn multipart(field: &str, filename: &str, bytes: &[u8]) -> (String, Vec<u8>) {
    const BOUNDARY: &str = "----WordBytesTestBoundary";
    let mut body = Vec::new();
    body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
    body.extend_from_slice(
        format!(
            "Content-Disposition: form-data; name=\"{field}\"; filename=\"{filename}\"\r\n\
             Content-Type: text/csv\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={BOUNDARY}"), body)
}

/// Builds a POST request with the given `Content-Type` and body.
pub fn post_multipart(uri: &str, content_type: &str, body: Vec<u8>) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", content_type)
        .body(Body::from(body))
        .expect("gültige Multipart-POST-Anfrage")
}

/// Builds a multipart body from several fields. A field with an empty
/// filename is sent as a regular text field.
pub fn multipart_fields(fields: &[(&str, &str, &[u8])]) -> (String, Vec<u8>) {
    const BOUNDARY: &str = "----WordBytesMultiFieldBoundary";
    let mut body = Vec::new();
    for (name, filename, bytes) in fields {
        body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        if filename.is_empty() {
            body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{name}\"\r\n").as_bytes(),
            );
        } else {
            body.extend_from_slice(
                format!(
                    "Content-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\n"
                )
                .as_bytes(),
            );
        }
        body.extend_from_slice(b"Content-Type: text/plain; charset=utf-8\r\n\r\n");
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={BOUNDARY}"), body)
}

/// Sends a request through the router and returns the status, headers, and
/// the complete body as a UTF-8 string.
pub async fn send(app: axum::Router, req: Request<Body>) -> (StatusCode, HeaderMap, String) {
    let (status, headers, bytes) = send_bytes(app, req).await;
    let body = String::from_utf8(bytes).expect("Rumpf ist UTF-8");
    (status, headers, body)
}

/// Like [`send`], but for binary responses such as the database backup download.
pub async fn send_bytes(app: axum::Router, req: Request<Body>) -> (StatusCode, HeaderMap, Vec<u8>) {
    let response = app.oneshot(req).await.expect("Router antwortet");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("Rumpf lesbar")
        .to_bytes();
    (status, headers, bytes.to_vec())
}

/// Builds a minimal EPUB with one XHTML document per chapter and an NCX table
/// of contents. Chapter names become both the TOC labels and the file names.
pub fn sample_epub(title: &str, chapters: &[(&str, &str)]) -> Vec<u8> {
    let mut files: Vec<(String, String)> = Vec::new();
    files.push(("mimetype".into(), "application/epub+zip".into()));
    files.push((
        "META-INF/container.xml".into(),
        r#"<?xml version="1.0"?>
        <container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
          <rootfiles>
            <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
          </rootfiles>
        </container>"#
            .into(),
    ));

    let mut manifest = String::new();
    let mut spine = String::new();
    let mut nav_points = String::new();
    for (index, (chapter_title, body)) in chapters.iter().enumerate() {
        let path = format!("chapter{index}.xhtml");
        manifest.push_str(&format!(
            r#"<item id="doc{index}" href="{path}" media-type="application/xhtml+xml"/>"#
        ));
        spine.push_str(&format!(r#"<itemref idref="doc{index}"/>"#));
        nav_points.push_str(&format!(
            r#"<navPoint id="n{index}" playOrder="{order}">
                 <navLabel><text>{chapter_title}</text></navLabel>
                 <content src="{path}"/>
               </navPoint>"#,
            order = index + 1
        ));
        files.push((
            format!("OEBPS/{path}"),
            format!(
                r#"<?xml version="1.0" encoding="utf-8"?>
                <html xmlns="http://www.w3.org/1999/xhtml">
                  <body><h1>{chapter_title}</h1><p>{body}</p></body>
                </html>"#
            ),
        ));
    }

    files.push((
        "OEBPS/content.opf".into(),
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
            <package xmlns="http://www.idpf.org/2007/opf" version="2.0">
              <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
                <dc:title>{title}</dc:title>
              </metadata>
              <manifest>
                {manifest}
                <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
              </manifest>
              <spine toc="ncx">{spine}</spine>
            </package>"#
        ),
    ));
    files.push((
        "OEBPS/toc.ncx".into(),
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
            <ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1">
              <navMap>{nav_points}</navMap>
            </ncx>"#
        ),
    ));

    let cursor = Cursor::new(Vec::new());
    let mut writer = zip::ZipWriter::new(cursor);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, content) in files {
        writer.start_file(name, options).unwrap();
        writer.write_all(content.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}
