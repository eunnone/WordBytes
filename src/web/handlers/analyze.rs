//! Legacy per-book Analyze URL. The analysis itself now lives in the Study
//! List hub (`/study-list?book={id}`); this handler only redirects there,
//! preserving any filter parameters the old URL carried.

use axum::extract::{Path, Query};
use axum::response::Redirect;
use serde::Deserialize;

/// Query parameters of the old Analyze page; forwarded to the Study List.
#[derive(Debug, Deserialize)]
pub struct AnalyzeParams {
    pub status: Option<String>,
    pub min: Option<String>,
    pub names: Option<String>,
    pub limit: Option<String>,
    pub sort: Option<String>,
    pub dir: Option<String>,
}

/// Redirects `/texts/{id}/analyze?...` to `/study-list?book={id}&...`.
pub async fn analyze_redirect(
    Path(id): Path<i64>,
    Query(params): Query<AnalyzeParams>,
) -> Redirect {
    let mut url = format!("/study-list?book={id}");
    let mut add = |key: &str, value: &Option<String>| {
        if let Some(value) = value {
            url.push('&');
            url.push_str(key);
            url.push('=');
            url.push_str(value);
        }
    };
    add("status", &params.status);
    add("min", &params.min);
    add("names", &params.names);
    add("limit", &params.limit);
    add("sort", &params.sort);
    add("dir", &params.dir);
    Redirect::to(&url)
}
