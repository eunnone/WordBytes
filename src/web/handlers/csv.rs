//! Handler for CSV import (preview and commit) and CSV export.
//!
//! The preview temporarily stores the uploaded body under `data/tmp/`,
//! validates it via the service, and renders the summary along with the
//! `import_id`. Only the commit reads this file back in, imports it, and
//! removes it. The `import_id` is strictly limited to digits so that it can
//! never reach a path outside `data/tmp`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use askama::Template;
use axum::extract::{Multipart, Query, State};
use axum::http::{header, HeaderValue};
use axum::response::{Html, IntoResponse, Response};
use axum::Form;
use serde::Deserialize;

use crate::i18n::Lang;
use crate::models::{TermKind, TermQuery};
use crate::services::{
    export_csv, import_csv_with_lang, preview_csv_with_lang, CsvPreview, SampleRow,
};
use crate::web::error::{render_with_lang as render, with_conn_lang, AppError};
use crate::web::handlers::vocabulary::{
    parse_descending, parse_pos_filter, parse_sort, parse_status_filter, VocabularyParams,
};
use crate::web::state::AppState;

/// Fixed temporary directory for uploaded CSV files.
/// Largest accepted upload (20 MB).
const MAX_UPLOAD_BYTES: usize = 20 * 1024 * 1024;
/// Body limit of the route; some headroom for multipart framing.
pub(crate) const BODY_LIMIT_BYTES: usize = MAX_UPLOAD_BYTES + 1024 * 1024;
/// Maximum number of warnings shown in the preview.
const WARNING_LIMIT: usize = 50;
/// Longest allowed `import_id`.
const MAX_IMPORT_ID_LEN: usize = 40;
/// Incrementing counter so that two uploads in the same nanosecond tick
/// receive different IDs.
static IMPORT_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Template)]
#[template(path = "csv_import.html")]
struct CsvImportTemplate {
    has_preview: bool,
    committed: bool,
    import_id: String,
    has_import_id: bool,
    total_rows: usize,
    inserted: usize,
    updated: usize,
    skipped: usize,
    non_single_token: usize,
    warnings: Vec<String>,
    warning_overflow: usize,
    has_warning_overflow: bool,
    sample: Vec<SampleRow>,
    lang: Lang,
}

impl CsvImportTemplate {
    fn upload(lang: Lang) -> Self {
        Self {
            has_preview: false,
            committed: false,
            import_id: String::new(),
            has_import_id: false,
            total_rows: 0,
            inserted: 0,
            updated: 0,
            skipped: 0,
            non_single_token: 0,
            warnings: Vec::new(),
            warning_overflow: 0,
            has_warning_overflow: false,
            sample: Vec::new(),
            lang,
        }
    }

    fn preview(import_id: String, preview: CsvPreview, lang: Lang) -> Self {
        Self::from_preview(preview, false, Some(import_id), lang)
    }

    fn result(preview: CsvPreview, lang: Lang) -> Self {
        Self::from_preview(preview, true, None, lang)
    }

    fn from_preview(
        preview: CsvPreview,
        committed: bool,
        import_id: Option<String>,
        lang: Lang,
    ) -> Self {
        let has_import_id = import_id.is_some();
        let warning_overflow = preview.warnings.len().saturating_sub(WARNING_LIMIT);
        Self {
            has_preview: true,
            committed,
            import_id: import_id.unwrap_or_default(),
            has_import_id,
            total_rows: preview.total_rows,
            inserted: preview.inserted,
            updated: preview.updated,
            skipped: preview.skipped,
            non_single_token: preview.non_single_token,
            warnings: preview.warnings.into_iter().take(WARNING_LIMIT).collect(),
            warning_overflow,
            has_warning_overflow: warning_overflow > 0,
            sample: preview.sample,
            lang,
        }
    }
}

/// Form for completing a prepared import.
#[derive(Debug, Deserialize)]
pub struct CommitForm {
    pub import_id: String,
}

/// Shows the form for file upload or pasted CSV text.
pub async fn import_page(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    render(CsvImportTemplate::upload(lang), lang).await
}

/// Accepts an upload, stores it temporarily, and shows the preview.
///
/// The database is not modified; [`preview_csv`] rolls back its
/// transaction.
pub async fn preview(
    State(state): State<AppState>,
    multipart: Multipart,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let bytes = read_upload(multipart, lang).await?;
    let import_id = new_import_id();
    let path = import_path(&import_id, &state.config.tmp_dir);

    tokio::fs::create_dir_all(&state.config.tmp_dir)
        .await
        .map_err(|error| {
            AppError::internal(
                lang,
                anyhow::anyhow!(
                    "Temporäres Import-Verzeichnis konnte nicht angelegt werden: {error}"
                ),
            )
        })?;
    tokio::fs::write(&path, &bytes).await.map_err(|error| {
        AppError::internal(
            lang,
            anyhow::anyhow!(
                "Upload konnte nicht gespeichert werden: {}: {error}",
                path.display()
            ),
        )
    })?;

    let preview = match with_conn_lang(&state, lang, move |conn| {
        preview_csv_with_lang(conn, &bytes, lang)
    })
    .await
    {
        Ok(preview) => preview,
        Err(error) => {
            let _ = tokio::fs::remove_file(&path).await;
            return Err(error);
        }
    };

    render(CsvImportTemplate::preview(import_id, preview, lang), lang).await
}

/// Imports the previously stored file and then removes it.
pub async fn commit(
    State(state): State<AppState>,
    Form(form): Form<CommitForm>,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let import_id = form.import_id.trim();
    if !is_valid_import_id(import_id) {
        return Err(AppError::bad_request(
            lang,
            lang.pick("Invalid import ID.", "Ungültige Import-ID."),
        ));
    }
    let import_id = import_id.to_string();
    let path = import_path(&import_id, &state.config.tmp_dir);

    let bytes = tokio::fs::read(&path).await.map_err(|_| {
        AppError::bad_request(
            lang,
            lang.pick(
                "The import has expired. Please create a new preview.",
                "Der Import ist abgelaufen. Bitte erneut eine Vorschau erstellen.",
            ),
        )
    })?;

    let result = with_conn_lang(&state, lang, move |conn| {
        import_csv_with_lang(conn, &bytes, lang)
    })
    .await;
    // The temporary file is removed even on error; a retry would fail on the
    // same faulty data anyway.
    let _ = tokio::fs::remove_file(&path).await;

    render(CsvImportTemplate::result(result?, lang), lang).await
}

/// Exports the filtered vocabulary list as a CSV attachment.
pub async fn export(
    State(state): State<AppState>,
    Query(params): Query<VocabularyParams>,
) -> Result<Response, AppError> {
    let lang = state.lang();
    let search = params.q.unwrap_or_default().trim().to_string();
    let sort = parse_sort(params.sort.as_deref());
    let query = TermQuery {
        search: (!search.is_empty()).then_some(search),
        status: parse_status_filter(params.status.as_deref()),
        pos: parse_pos_filter(params.pos.as_deref()),
        sort,
        descending: parse_descending(sort, params.dir.as_deref()),
        kind: TermKind::parse(params.kind.as_deref(), TermKind::All),
        base: params
            .base
            .map(|base| base.trim().to_string())
            .filter(|base| !base.is_empty()),
        page: 1,
        per_page: 100,
    };

    let bytes = with_conn_lang(&state, lang, move |conn| export_csv(conn, &query)).await?;

    let mut response = bytes.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"wordbytes-vocabulary.csv\""),
    );
    Ok(response)
}

/// Reads the CSV data from the multipart body.
///
/// Prefers the `file` field; if it is missing or empty, `paste` is used.
/// More than 20 MB is rejected with a message in the current language.
async fn read_upload(mut multipart: Multipart, lang: Lang) -> Result<Vec<u8>, AppError> {
    let mut file: Option<Vec<u8>> = None;
    let mut paste: Option<Vec<u8>> = None;

    while let Some(field) = multipart.next_field().await.map_err(|_| {
        AppError::bad_request(
            lang,
            lang.pick(
                "The upload data could not be read.",
                "Die Upload-Daten konnten nicht gelesen werden.",
            ),
        )
    })? {
        let name = field.name().unwrap_or_default().to_string();
        let data = field.bytes().await.map_err(|_| {
            AppError::bad_request(
                lang,
                lang.pick(
                    "The upload data could not be read.",
                    "Die Upload-Daten konnten nicht gelesen werden.",
                ),
            )
        })?;

        if data.len() > MAX_UPLOAD_BYTES {
            return Err(upload_too_large(lang));
        }

        match name.as_str() {
            "file" if !data.is_empty() => file = Some(data.to_vec()),
            "paste" if !data.is_empty() => paste = Some(data.to_vec()),
            _ => {}
        }
    }

    file.or(paste).ok_or_else(|| {
        AppError::bad_request(
            lang,
            lang.pick(
                "Please choose a CSV file or paste CSV text.",
                "Bitte eine CSV-Datei auswählen oder CSV-Text einfügen.",
            ),
        )
    })
}

fn upload_too_large(lang: Lang) -> AppError {
    AppError::bad_request(
        lang,
        lang.pick(
            "The file is too large. The maximum is 20 MB.",
            "Die Datei ist zu groß. Maximal erlaubt sind 20 MB.",
        ),
    )
}

/// Builds a new, purely numeric import ID.
fn new_import_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let counter = IMPORT_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{nanos}{counter:04}")
}

/// Only short digit sequences are allowed. This excludes path separators,
/// dots, and anything else that could escape `data/tmp`.
fn is_valid_import_id(import_id: &str) -> bool {
    !import_id.is_empty()
        && import_id.len() <= MAX_IMPORT_ID_LEN
        && import_id.bytes().all(|byte| byte.is_ascii_digit())
}

/// Resolves a validated import ID below the fixed temporary directory.
fn import_path(import_id: &str, tmp_dir: &Path) -> PathBuf {
    tmp_dir.join(format!("{import_id}.csv"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_ids_must_be_bounded_digits() {
        assert!(is_valid_import_id("1234567890"));
        assert!(!is_valid_import_id(""));
        assert!(!is_valid_import_id("../evil"));
        assert!(!is_valid_import_id("abc123"));
        assert!(!is_valid_import_id("123 456"));
        assert!(!is_valid_import_id(&"1".repeat(MAX_IMPORT_ID_LEN + 1)));
        assert!(is_valid_import_id(&"1".repeat(MAX_IMPORT_ID_LEN)));
    }

    #[test]
    fn generated_import_ids_are_valid_and_unique() {
        let first = new_import_id();
        let second = new_import_id();
        assert!(is_valid_import_id(&first));
        assert!(is_valid_import_id(&second));
        assert_ne!(first, second);
    }

    #[test]
    fn import_paths_stay_inside_the_temp_directory() {
        let path = import_path("170000000000000000000001", Path::new("data/tmp"));
        assert_eq!(
            path,
            Path::new("data/tmp").join("170000000000000000000001.csv")
        );
    }
}
