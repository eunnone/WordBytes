//! HTTP layer: router, state, errors, and handlers.

pub mod error;
pub mod forms;
pub mod handlers;
pub mod state;
pub mod views;
pub mod vocabulary_view;

use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;

use crate::web::state::AppState;

pub use error::AppError;

/// Builds the HTTP router with all application routes.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/help", get(handlers::help::help))
        .route("/grammar", get(handlers::grammar::grammar_index))
        .route("/grammar/{slug}", get(handlers::grammar::grammar_topic))
        .route("/", get(handlers::library::library))
        .route("/texts/new", get(handlers::library_import::new_text_form))
        .route("/texts/{id}", get(handlers::reader::open_text))
        .route("/texts/{id}/analyze", get(handlers::analyze::analyze_redirect))
        .route("/texts/{id}/pages/{n}", get(handlers::reader::reader_page))
        .route(
            "/texts/{id}/pages/{n}/fragment",
            get(handlers::reader::reader_page_fragment),
        )
        .route(
            "/texts/{id}/pages/{n}/visit",
            post(handlers::reader::visit_reader_page),
        )
        .route(
            "/texts/{id}/pages/{n}/read",
            post(handlers::reader::mark_page_read),
        )
        .route(
            "/texts/{id}/pages/{n}/edit",
            get(handlers::reader::edit_page_form).post(handlers::reader::save_page_edit),
        )
        .route(
            "/texts",
            post(handlers::library_import::create_text)
                .layer(DefaultBodyLimit::max(handlers::library_import::BODY_LIMIT_BYTES)),
        )
        .route("/texts/{id}/rename", post(handlers::library::rename_text))
        .route("/texts/{id}/delete", post(handlers::library::delete_text))
        .route("/player", get(handlers::player::player_page))
        .route(
            "/player/subtitles",
            post(handlers::player::tokenize_subtitles)
                .layer(DefaultBodyLimit::max(handlers::player::SUBTITLE_BODY_LIMIT_BYTES)),
        )
        .route(
            "/player/mkv/tracks",
            post(handlers::player::mkv_subtitle_tracks)
                .layer(DefaultBodyLimit::max(handlers::player::MKV_PROBE_BODY_LIMIT_BYTES)),
        )
        .route(
            "/player/mkv/extract",
            post(handlers::player::mkv_extract_subtitles),
        )
        .route("/terms/panel", get(handlers::reader::term_panel_by_key))
        .route("/terms/quick-lookup", get(handlers::reader::quick_lookup))
        .route("/terms/compound-hint", get(handlers::reader::compound_hint))
        .route(
            "/terms/base-suggestions",
            get(handlers::reader::base_suggestions),
        )
        .route("/terms/quick-status", post(handlers::reader::quick_status))
        .route("/undo", post(handlers::reader::undo_status_change))
        .route("/terms/{id}/status", post(handlers::reader::update_status))
        .route("/terms/{id}/panel", get(handlers::reader::term_panel))
        .route(
            "/terms/{id}/parent",
            post(handlers::reader::set_term_parent),
        )
        .route(
            "/terms/{id}/parent/detach",
            post(handlers::reader::detach_term_parent),
        )
        .route("/terms/{id}", post(handlers::reader::update_term))
        .route("/terms/{id}/delete", post(handlers::reader::delete_term))
        .route("/terms", post(handlers::reader::create_term))
        .route(
            "/vocabulary",
            get(handlers::vocabulary::vocabulary).post(handlers::vocabulary::create_term),
        )
        .route(
            "/vocabulary/frequency",
            get(handlers::vocabulary_frequency::frequency_page),
        )
        .route(
            "/vocabulary/frequency/mark-known/preview",
            post(handlers::vocabulary_frequency::mark_known_preview),
        )
        .route(
            "/vocabulary/frequency/mark-known",
            post(handlers::vocabulary_frequency::mark_known_apply),
        )
        .route("/vocabulary/new", get(handlers::vocabulary::new_term_form))
        .route(
            "/vocabulary/bulk-status",
            post(handlers::vocabulary::bulk_status),
        )
        .route(
            "/vocabulary/cleanup-unknown",
            post(handlers::vocabulary::cleanup_unknown_terms),
        )
        .route("/import", get(handlers::csv::import_page))
        .route(
            "/import/preview",
            post(handlers::csv::preview)
                .layer(DefaultBodyLimit::max(handlers::csv::BODY_LIMIT_BYTES)),
        )
        .route("/import/commit", post(handlers::csv::commit))
        .route("/export.csv", get(handlers::csv::export))
        .route("/stats", get(handlers::stats::stats))
        .route(
            "/stats/reading-time",
            post(handlers::stats::record_reading_time),
        )
        .route("/settings", get(handlers::settings::settings))
        .route("/settings/language", post(handlers::settings::set_language))
        .route(
            "/settings/hover-meaning",
            post(handlers::settings::set_hover_meaning),
        )
        .route(
            "/settings/stretch-multiplier",
            post(handlers::settings::set_stretch_multiplier),
        )
        .route(
            "/settings/dictionary",
            post(handlers::settings::set_dictionary_template),
        )
        .route(
            "/settings/shortcuts",
            post(handlers::settings::set_shortcuts),
        )
        .route("/settings/backup", get(handlers::settings::download_backup))
        .route(
            "/settings/lemmatize",
            post(handlers::lemmatize::run_lemmatize),
        )
        .route("/lemmatize", get(handlers::lemmatize::lemmatize_redirect))
        .route("/lab", get(handlers::lab::lab_home))
        .route(
            "/lab/frequency",
            get(handlers::vocabulary_frequency::frequency_redirect),
        )
        .route("/study-list", get(handlers::study::study_list_page))
        .route(
            "/study-list/status",
            post(handlers::study::set_study_status),
        )
        .route(
            "/study-list/bulk",
            post(handlers::study::bulk_status),
        )
        .route("/lab/study-list", get(handlers::study::study_list_redirect))
        .route("/lab/anki-export", get(handlers::lab::anki::anki_page))
        .route(
            "/lab/anki-export/download",
            get(handlers::lab::anki::anki_download),
        )
        .route("/lab/review", get(handlers::lab::review::review_page))
        .route(
            "/lab/review/sentences",
            get(handlers::lab::review::review_sentences),
        )
        .route("/lab/review/grade", post(handlers::lab::review::grade))
        .route("/lab/review/delete", post(handlers::lab::review::delete))
        .route("/lab/review/suspend", post(handlers::lab::review::suspend))
        .route("/lab/review/enroll", post(handlers::lab::review::enroll))
        .route("/static/{*path}", get(static_asset))
        .merge(
            Router::new()
                .route(
                    "/api/ext/tokenize",
                    post(handlers::ext::tokenize)
                        .layer(DefaultBodyLimit::max(2 * 1024 * 1024)),
                )
                .route("/api/ext/panel", get(handlers::ext::panel))
                .route("/api/ext/quick-lookup", get(handlers::ext::quick_lookup_ext))
                .route("/api/ext/terms", post(handlers::ext::create_term_ext))
                .route("/api/ext/terms/{id}", post(handlers::ext::update_term_ext))
                .route(
                    "/api/ext/quick-status",
                    post(handlers::ext::quick_status_ext),
                )
                .layer(axum::middleware::from_fn(handlers::ext::ext_cors)),
        )
        .fallback(unknown_route)
        .with_state(state)
}

async fn health() -> &'static str {
    "ok"
}

/// `app.css` assembled from its banner-section parts in
/// `static/css_parts/` (cascade order unchanged — see that directory's
/// README).
const APP_CSS: &str = concat!(
    include_str!("../../static/css_parts/01-header.css"),
    include_str!("../../static/css_parts/02-design-tokens.css"),
    include_str!("../../static/css_parts/03-states-responsive-adjustments.css"),
    include_str!("../../static/css_parts/04-fonts-self-hosted.css"),
    include_str!("../../static/css_parts/05-shared-primitives-used.css"),
    include_str!("../../static/css_parts/06-reader-calm-reading.css"),
    include_str!("../../static/css_parts/07-library-quiet-list.css"),
    include_str!("../../static/css_parts/08-vocabulary-and-analyze.css"),
    include_str!("../../static/css_parts/09-settings-flat-rows.css"),
    include_str!("../../static/css_parts/10-statistics-flat-summary.css"),
    include_str!("../../static/css_parts/11-forms-and-remaining.css"),
    include_str!("../../static/css_parts/12-lab-experimental-study.css"),
    include_str!("../../static/css_parts/13-responsive-print-and.css"),
    include_str!("../../static/css_parts/14-narrow-screens-final.css"),
    include_str!("../../static/css_parts/15-player-session-only.css"),
);

/// `app.js` assembled from its feature parts in `static/app_parts/`
/// (contiguous slices of one IIFE — see that directory's README).
const APP_JS: &str = concat!(
    include_str!("../../static/app_parts/01-core.js"),
    include_str!("../../static/app_parts/02-nav-library.js"),
    include_str!("../../static/app_parts/03-help.js"),
    include_str!("../../static/app_parts/04-term-updates.js"),
    include_str!("../../static/app_parts/05-quick-lookup.js"),
    include_str!("../../static/app_parts/06-undo-panel.js"),
    include_str!("../../static/app_parts/07-chapters-reader.js"),
    include_str!("../../static/app_parts/08-vocabulary.js"),
    include_str!("../../static/app_parts/09-analyze-settings.js"),
    include_str!("../../static/app_parts/10-frequency-review.js"),
    include_str!("../../static/app_parts/11-import-scan.js"),
    include_str!("../../static/app_parts/12-reader-continuous.js"),
    include_str!("../../static/app_parts/13-pagejump-misc.js"),
    include_str!("../../static/app_parts/14-stats.js"),
);

/// Embedded static assets: (URL path, content type, bytes).
const STATIC_ASSETS: &[(&str, &str, &[u8])] = &[
    (
        "app.css",
        "text/css; charset=utf-8",
        APP_CSS.as_bytes(),
    ),
    (
        "app.js",
        "text/javascript; charset=utf-8",
        APP_JS.as_bytes(),
    ),
    (
        "player.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../../static/player.js"),
    ),
    (
        "htmx.min.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../../static/htmx.min.js"),
    ),
    (
        "fonts/atkinson-hyperlegible-400-italic.woff2",
        "font/woff2",
        include_bytes!("../../static/fonts/atkinson-hyperlegible-400-italic.woff2"),
    ),
    (
        "fonts/atkinson-hyperlegible-700-italic.woff2",
        "font/woff2",
        include_bytes!("../../static/fonts/atkinson-hyperlegible-700-italic.woff2"),
    ),
    (
        "fonts/atkinson-hyperlegible-400-normal.woff2",
        "font/woff2",
        include_bytes!("../../static/fonts/atkinson-hyperlegible-400-normal.woff2"),
    ),
    (
        "fonts/atkinson-hyperlegible-700-normal.woff2",
        "font/woff2",
        include_bytes!("../../static/fonts/atkinson-hyperlegible-700-normal.woff2"),
    ),
    (
        "fonts/literata-400-italic.woff2",
        "font/woff2",
        include_bytes!("../../static/fonts/literata-400-italic.woff2"),
    ),
    (
        "fonts/literata-400-normal.woff2",
        "font/woff2",
        include_bytes!("../../static/fonts/literata-400-normal.woff2"),
    ),
    (
        "fonts/lora-400-italic.woff2",
        "font/woff2",
        include_bytes!("../../static/fonts/lora-400-italic.woff2"),
    ),
    (
        "fonts/lora-400-normal.woff2",
        "font/woff2",
        include_bytes!("../../static/fonts/lora-400-normal.woff2"),
    ),
    (
        "fonts/merriweather-400-italic.woff2",
        "font/woff2",
        include_bytes!("../../static/fonts/merriweather-400-italic.woff2"),
    ),
    (
        "fonts/merriweather-400-normal.woff2",
        "font/woff2",
        include_bytes!("../../static/fonts/merriweather-400-normal.woff2"),
    ),
];

/// Serves the static files embedded in the binary.
///
/// Embedding makes the server independent of the working directory: even a
/// release binary started outside the project folder finds CSS, JavaScript,
/// and HTMX.
async fn static_asset(
    State(state): State<AppState>,
    Path(path): Path<String>,
    request_headers: HeaderMap,
) -> Response {
    let lang = state.lang();
    let Some(&(_, content_type, body)) = STATIC_ASSETS
        .iter()
        .find(|&&(asset_path, _, _)| asset_path == path.as_str())
    else {
        return AppError::not_found(
            lang,
            lang.pick("This file does not exist.", "Diese Datei gibt es nicht."),
        )
        .into_response();
    };

    let etag = format!("\"{}\"", crate::text::stable_hash_hex(body));
    let not_modified = request_headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(',')
                .any(|candidate| candidate.trim() == etag || candidate.trim() == "*")
        });
    let mut response = if not_modified {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        body.into_response()
    };
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    if let Ok(value) = HeaderValue::from_str(&etag) {
        headers.insert(header::ETAG, value);
    }
    response
}

/// Answers unknown routes with the error page in the current language.
async fn unknown_route(State(state): State<AppState>) -> AppError {
    let lang = state.lang();
    AppError::not_found(
        lang,
        lang.pick("This page does not exist.", "Diese Seite gibt es nicht."),
    )
}
