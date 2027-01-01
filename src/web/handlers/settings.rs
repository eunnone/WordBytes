//! Handler for the settings page and language selection.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use askama::Template;
use axum::extract::{RawForm, State};
use axum::http::{header, HeaderValue};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use serde::Deserialize;

use crate::i18n::Lang;
use crate::services::stats_charts::format_count;
use crate::repo::settings::{
    format_stretch_multiplier, parse_stretch_multiplier, MAX_STRETCH_MULTIPLIER_TENTHS,
};
use crate::repo::TermRepo;
use crate::services::backup;
use crate::services::dictionary::{self, TemplateError};
use crate::services::lemmas::{self, ScanSummary};
use crate::shortcuts::{ShortcutError, Shortcuts};
use crate::web::error::{render_with_lang as render, with_conn_lang, AppError};
use crate::web::handlers::lemmatize::large_model_available;
use crate::web::handlers::library::format_relative_timestamp;
use crate::web::state::AppState;

/// Incrementing counter so that parallel backups never use the same path.
static BACKUP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Template)]
#[template(path = "settings.html")]
struct SettingsTemplate {
    lang: Lang,
    current_lang: Lang,
    hover_meaning: bool,
    stretch_multiplier_input: String,
    stretch_preview: String,
    dictionary_templates: Vec<String>,
    dictionary_active: usize,
    dictionary_max_templates: usize,
    shortcuts: Shortcuts,
    lemmatize_index_count_label: String,
    lemmatize_last_built_label: Option<String>,
    lemmatize_last_built_exact: Option<String>,
    lemmatize_large_model_available: bool,
    lemmatize_model_dialog_open: bool,
    lemmatize_scan_error: Option<String>,
    lemmatize_summary: Option<ScanSummaryView>,
    has_error: bool,
    error: String,
    app_version: String,
    db_path: String,
    db_file_name: String,
    db_size_label: String,
    python: String,
    spacy_model: String,
    lemmatizer_script: String,
}

/// Optional feedback after a manual word-form scan started from Settings.
#[derive(Debug, Clone, Default)]
pub(crate) struct ScanFeedback {
    pub(crate) summary: Option<ScanSummaryView>,
    pub(crate) error: Option<String>,
    pub(crate) model_dialog_open: bool,
}

/// Compact scan result shown in the Settings "Word forms" section.
#[derive(Debug, Clone)]
pub(crate) struct ScanSummaryView {
    pub(crate) texts_scanned_label: String,
    pub(crate) forms_added_label: String,
    pub(crate) linked_label: String,
    pub(crate) stats_refreshed: bool,
}

impl ScanSummaryView {
    pub(crate) fn from_summary(summary: &ScanSummary) -> Self {
        Self {
            texts_scanned_label: format_count(summary.texts_scanned),
            forms_added_label: format_count(summary.forms_added),
            linked_label: format_count(summary.linked),
            stats_refreshed: summary.stats_refreshed,
        }
    }
}

/// Builds the settings view, gathering the about/diagnostics values.
async fn settings_view(
    state: &AppState,
    has_error: bool,
    error: String,
) -> Result<SettingsTemplate, AppError> {
    settings_view_with_scan(state, has_error, error, ScanFeedback::default()).await
}

async fn settings_view_with_scan(
    state: &AppState,
    has_error: bool,
    error: String,
    scan: ScanFeedback,
) -> Result<SettingsTemplate, AppError> {
    let lang = state.lang();
    let stretch_multiplier_tenths = state.stretch_multiplier_tenths();
    let (known_base_words, index_status) = with_conn_lang(state, lang, |conn| {
        let known_base_words = TermRepo::new(conn).count_known_base_words()?;
        let index_status = lemmas::index_status(conn)?;
        Ok((known_base_words, index_status))
    })
    .await?;
    let (index_count, last_built) = index_status;
    let large_model_available = large_model_available(state).await;
    let stretch_limit = known_base_words.saturating_mul(i64::from(stretch_multiplier_tenths)) / 10;
    let stretch_preview = if stretch_multiplier_tenths == 0 {
        lang.pick(
            "Currently off: no violet underline.",
            "Aktuell aus: keine violette Unterstreichung.",
        )
        .to_string()
    } else {
        match lang {
            Lang::De => format!(
                "{known_base_words} bekannte Grundwörter → Wörter bis Rang {stretch_limit} werden violett unterstrichen."
            ),
            Lang::En => format!(
                "{known_base_words} known base words → words up to rank {stretch_limit} are underlined in violet."
            ),
        }
    };
    let dictionary_settings = state.dictionary_settings();
    Ok(SettingsTemplate {
        lang,
        current_lang: lang,
        hover_meaning: state.hover_meaning(),
        stretch_multiplier_input: format_stretch_multiplier(stretch_multiplier_tenths),
        stretch_preview,
        dictionary_templates: dictionary_settings.templates().to_vec(),
        dictionary_active: dictionary_settings.active(),
        dictionary_max_templates: dictionary::MAX_TEMPLATES,
        shortcuts: state.shortcuts(),
        lemmatize_index_count_label: format_count(index_count),
        lemmatize_last_built_label: last_built
            .as_deref()
            .map(|built| format_relative_timestamp(built, lang)),
        lemmatize_last_built_exact: last_built,
        lemmatize_large_model_available: large_model_available,
        lemmatize_model_dialog_open: large_model_available && scan.model_dialog_open,
        lemmatize_scan_error: scan.error,
        lemmatize_summary: scan.summary,
        has_error,
        error,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        db_path: state.config.db_path.display().to_string(),
        db_file_name: state
            .config
            .db_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| state.config.db_path.display().to_string()),
        db_size_label: database_size_label(&state.config.db_path),
        python: state.config.python.clone(),
        spacy_model: state.lemmatizer.model_name().to_string(),
        lemmatizer_script: match &state.config.lemmatizer_script {
            Some(path) => path.display().to_string(),
            None => lang
                .pick("Embedded script", "Eingebettetes Skript")
                .to_string(),
        },
    })
}

/// Renders Settings after a manual word-form scan (summary, error, or model chooser).
pub(crate) async fn render_settings_with_scan(
    state: &AppState,
    lang: Lang,
    scan: ScanFeedback,
) -> Result<Html<String>, AppError> {
    let view = settings_view_with_scan(state, false, String::new(), scan).await?;
    render(view, lang).await
}

/// Total size of the database file plus its WAL sidecars, if present.
fn database_size_label(db_path: &std::path::Path) -> String {
    let mut total = 0u64;
    let mut candidates = vec![db_path.to_path_buf()];
    for suffix in ["-wal", "-shm"] {
        let mut sidecar = db_path.as_os_str().to_os_string();
        sidecar.push(suffix);
        candidates.push(PathBuf::from(sidecar));
    }
    for candidate in candidates {
        if let Ok(metadata) = std::fs::metadata(&candidate) {
            total += metadata.len();
        }
    }
    format_bytes(total)
}

/// Formats a byte count with the largest binary unit that keeps it readable.
fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// Language selection form.
#[derive(Debug, Deserialize)]
pub struct LanguageForm {
    pub lang: String,
}

/// Status keyboard shortcut form.
#[derive(Debug, Deserialize)]
pub struct ShortcutForm {
    pub unknown: String,
    pub learning: String,
    pub known: String,
    pub ignored: String,
    #[serde(default = "default_translate_shortcut")]
    pub translate: String,
    #[serde(default)]
    pub lookup: String,
}

fn default_translate_shortcut() -> String {
    "t".to_string()
}

/// Plain-hover meaning toggle: an unchecked box sends no field at all.
#[derive(Debug, Deserialize)]
pub struct HoverMeaningForm {
    #[serde(default)]
    pub hover_meaning: Option<String>,
}

/// Multiplier for the violet next-words underline in the reader.
#[derive(Debug, Deserialize)]
pub struct StretchMultiplierForm {
    #[serde(default)]
    pub multiplier: String,
}

fn dictionary_error_message(lang: Lang, error: TemplateError) -> &'static str {
    match error {
        TemplateError::MissingPlaceholder => lang.pick(
            "The dictionary link must contain the placeholder {WORD}.",
            "Der Wörterbuch-Link muss den Platzhalter {WORD} enthalten.",
        ),
        TemplateError::UnsupportedScheme => lang.pick(
            "The dictionary link must start with http:// or https://.",
            "Der Wörterbuch-Link muss mit http:// oder https:// beginnen.",
        ),
        TemplateError::InvalidUrl => lang.pick(
            "Enter a valid http(s) dictionary link without spaces.",
            "Gib einen gültigen http(s)-Wörterbuch-Link ohne Leerzeichen ein.",
        ),
        TemplateError::TooLong => lang.pick(
            "The dictionary link is too long (maximum 500 characters).",
            "Der Wörterbuch-Link ist zu lang (maximal 500 Zeichen).",
        ),
        TemplateError::TooMany => lang.pick(
            "You can configure up to 5 dictionary templates.",
            "Du kannst bis zu 5 Wörterbuch-Vorlagen konfigurieren.",
        ),
    }
}

/// Shows the settings in the current language.
pub async fn settings(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    render(settings_view(&state, false, String::new()).await?, lang).await
}

/// Saves the selected language and reloads the page.
pub async fn set_language(
    State(state): State<AppState>,
    Form(form): Form<LanguageForm>,
) -> Result<Redirect, AppError> {
    let current = state.lang();
    let Some(lang) = Lang::from_code(&form.lang) else {
        return Err(AppError::bad_request(
            current,
            current.pick("Unknown language.", "Unbekannte Sprache."),
        ));
    };

    with_conn_lang(&state, current, move |conn| {
        Ok(crate::repo::SettingsRepo::new(conn).set_language(lang)?)
    })
    .await?;
    state.set_lang(lang);
    Ok(Redirect::to("/settings"))
}

/// Saves whether reader words show their meaning on plain hover. Only the
/// passive tooltip is affected; the quick-lookup key and clicking a word
/// for the panel keep working either way.
pub async fn set_hover_meaning(
    State(state): State<AppState>,
    Form(form): Form<HoverMeaningForm>,
) -> Result<Redirect, AppError> {
    let lang = state.lang();
    let enabled = form
        .hover_meaning
        .as_deref()
        .is_some_and(crate::web::forms::checkbox_checked);
    with_conn_lang(&state, lang, move |conn| {
        Ok(crate::repo::SettingsRepo::new(conn).set_reader_hover_meaning(enabled)?)
    })
    .await?;
    state.set_hover_meaning(enabled);
    Ok(Redirect::to("/settings"))
}

/// Saves the violet next-words multiplier (one decimal digit allowed; 0
/// turns the underline off; values above the maximum are rejected).
pub async fn set_stretch_multiplier(
    State(state): State<AppState>,
    Form(form): Form<StretchMultiplierForm>,
) -> Result<Response, AppError> {
    let lang = state.lang();
    let submitted = form.multiplier.trim();
    let max = MAX_STRETCH_MULTIPLIER_TENTHS / 10;
    let Some(tenths) = parse_stretch_multiplier(submitted) else {
        let message = match lang {
            Lang::De => {
                format!("Gib eine Zahl von 0 bis {max} mit höchstens einer Nachkommastelle ein.")
            }
            Lang::En => format!("Enter a number from 0 to {max} with at most one decimal place."),
        };
        let mut view = settings_view(&state, true, message).await?;
        view.stretch_multiplier_input = submitted.to_string();
        return Ok(render(view, lang).await?.into_response());
    };
    with_conn_lang(&state, lang, move |conn| {
        Ok(crate::repo::SettingsRepo::new(conn).set_reader_stretch_multiplier_tenths(tenths)?)
    })
    .await?;
    state.set_stretch_multiplier_tenths(tenths);
    Ok(Redirect::to("/settings").into_response())
}

/// Saves the external dictionary templates and active lookup link, or
/// redisplays the settings page with a validation error and the submitted
/// template rows.
pub async fn set_dictionary_template(
    State(state): State<AppState>,
    RawForm(body): RawForm,
) -> Result<Response, AppError> {
    let lang = state.lang();
    let form = crate::web::forms::parse_dictionary_form(&body);
    let settings = match dictionary::normalize_rows(&form.templates, form.active) {
        Ok(settings) => settings,
        Err(error) => {
            let message = dictionary_error_message(lang, error);
            let (draft_templates, draft_active) =
                dictionary::draft_rows(&form.templates, form.active);
            let mut view = settings_view(&state, true, message.to_string()).await?;
            view.dictionary_templates = draft_templates;
            view.dictionary_active = draft_active;
            return Ok(render(view, lang).await?.into_response());
        }
    };
    let stored_settings = settings.clone();
    with_conn_lang(&state, lang, move |conn| {
        Ok(crate::repo::SettingsRepo::new(conn).set_dictionary_settings(&stored_settings)?)
    })
    .await?;
    state.set_dictionary_settings(settings);
    Ok(Redirect::to("/settings").into_response())
}

/// Saves the status keyboard shortcuts or shows an error in the form.
pub async fn set_shortcuts(
    State(state): State<AppState>,
    Form(form): Form<ShortcutForm>,
) -> Result<Response, AppError> {
    let lang = state.lang();
    let shortcuts = match Shortcuts::from_form_with_translate_and_lookup(
        &form.unknown,
        &form.learning,
        &form.known,
        &form.ignored,
        &form.translate,
        &form.lookup,
    ) {
        Ok(shortcuts) => shortcuts,
        Err(error) => {
            let message = match error {
                ShortcutError::Invalid => lang.pick(
                    "Each shortcut must be one letter or digit.",
                    "Jedes Kürzel muss ein Buchstabe oder eine Ziffer sein.",
                ),
                ShortcutError::Reserved => lang.pick(
                    "The keys n and p are reserved for page navigation.",
                    "Die Tasten n und p sind für die Seitennavigation reserviert.",
                ),
                ShortcutError::Duplicate => lang.pick(
                    "Each status needs a different key.",
                    "Jeder Status braucht eine andere Taste.",
                ),
            };
            let view = settings_view(&state, true, message.to_string()).await?;
            return Ok(render(view, lang).await?.into_response());
        }
    };

    with_conn_lang(&state, lang, move |conn| {
        Ok(crate::repo::SettingsRepo::new(conn).set_shortcuts(shortcuts)?)
    })
    .await?;
    state.set_shortcuts(shortcuts);
    Ok(Redirect::to("/settings").into_response())
}

/// Serves a consistent SQLite copy of the current database as a download.
///
/// `VACUUM INTO` writes a clean snapshot even with active WAL connections.
/// The temporary file is located in the system temp directory and removed
/// again after it is read.
pub async fn download_backup(State(state): State<AppState>) -> Result<Response, AppError> {
    let lang = state.lang();
    let path = backup_temp_path();
    let snapshot_path = path.clone();
    if let Err(error) = with_conn_lang(&state, lang, move |conn| {
        backup::create_snapshot(conn, &snapshot_path)
    })
    .await
    {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(error);
    }

    let bytes = match tokio::fs::read(&path).await {
        Ok(bytes) => bytes,
        Err(error) => {
            let _ = tokio::fs::remove_file(&path).await;
            return Err(AppError::Internal(
                lang,
                anyhow::anyhow!("Backup could not be read: {error}"),
            ));
        }
    };
    let _ = tokio::fs::remove_file(&path).await;

    let filename = format!(
        "wordbytes-backup-{}.db",
        chrono::Utc::now().format("%Y%m%d-%H%M%S")
    );
    let mut response = bytes.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/vnd.sqlite3"),
    );
    let disposition = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
        .map_err(|error| {
            AppError::Internal(lang, anyhow::anyhow!("Backup filename is invalid: {error}"))
        })?;
    response
        .headers_mut()
        .insert(header::CONTENT_DISPOSITION, disposition);
    Ok(response)
}

fn backup_temp_path() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let counter = BACKUP_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("wordbytes-backup-{nanos}-{counter}.db"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_sizes_use_readable_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024), "1.0 KiB");
        assert_eq!(format_bytes(1536), "1.5 KiB");
        assert_eq!(format_bytes(1024 * 1024), "1.0 MiB");
    }

    #[test]
    fn missing_database_reports_zero_bytes() {
        assert_eq!(
            database_size_label(std::path::Path::new("gibt-es-nicht-xyz.db")),
            "0 B"
        );
    }
}
