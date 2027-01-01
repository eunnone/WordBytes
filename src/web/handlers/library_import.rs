//! Handlers and helpers for creating texts: paste, file upload and EPUB.

use axum::extract::{Multipart, State};
use axum::response::{Html, IntoResponse, Response};

use crate::config::{LARGE_SPACY_MODEL, MEDIUM_SPACY_MODEL};
use crate::i18n::Lang;
use crate::services::stats_charts::format_count;
use crate::services::{import_parsed, import_text};
use crate::web::error::{render_with_lang as render, with_conn_lang, AppError};
use crate::web::state::AppState;
use crate::web::views::{ImportSummaryTemplate, ImportTemplate};

use super::lemmatize::{default_model, large_model_available, scan_with_model_for};
use super::library::truncate_title;

const DEFAULT_TARGET_WORDS: usize = 150;

const MIN_TARGET_WORDS: usize = 20;

const MAX_TARGET_WORDS: usize = 2000;

/// EPUBs often carry images, so their archive limit is larger than a plain
/// text upload. Only the extracted text is stored.
const MAX_EPUB_BYTES: usize = 50 * 1024 * 1024;

/// Body limit of the import route; some headroom for multipart framing.
pub(crate) const BODY_LIMIT_BYTES: usize = MAX_EPUB_BYTES + 2 * 1024 * 1024;

/// Optional lemmatization result shown on the import summary page.
#[derive(Default)]
struct LemmatizationOutcome {
    notice: Option<String>,
    warning: Option<String>,
}

/// Interprets the lemmatize checkbox value. An absent field means unchecked,
/// matching normal browser form submission for an unchecked checkbox.
fn parse_lemmatize_flag(raw: Option<&str>) -> bool {
    match raw.map(|value| value.trim().to_ascii_lowercase()) {
        Some(value) => !matches!(
            value.as_str(),
            "" | "0" | "false" | "off" | "no" | "nein" | "aus"
        ),
        None => false,
    }
}

/// Resolves the spaCy model for an import. When the large model is installed
/// and lemmatization is requested, the user must choose a model first, matching
/// the Lemmatize page's dialog behavior.
enum ImportModelDecision {
    None,
    Use(String),
    AskDialog,
    Error(String),
}

fn decide_import_model(
    lemmatize_requested: bool,
    requested: Option<&str>,
    large_available: bool,
    fallback_model: &str,
    lang: Lang,
) -> ImportModelDecision {
    if !lemmatize_requested {
        return ImportModelDecision::None;
    }
    let requested = requested.map(str::trim).filter(|value| !value.is_empty());
    match requested {
        Some(model) if model == MEDIUM_SPACY_MODEL => {
            ImportModelDecision::Use(MEDIUM_SPACY_MODEL.to_string())
        }
        Some(model) if model == LARGE_SPACY_MODEL => {
            if large_available {
                ImportModelDecision::Use(LARGE_SPACY_MODEL.to_string())
            } else {
                ImportModelDecision::Error(
                    lang.pick(
                        "The large spaCy model (de_core_news_lg) is not installed. Install it with: python -m spacy download de_core_news_lg",
                        "Das große spaCy-Modell (de_core_news_lg) ist nicht installiert. Installiere es mit: python -m spacy download de_core_news_lg",
                    )
                    .to_string(),
                )
            }
        }
        Some(_) => ImportModelDecision::Error(
            lang.pick("Unknown spaCy model selected.", "Unbekanntes spaCy-Modell ausgewählt.")
                .to_string(),
        ),
        None if large_available => ImportModelDecision::AskDialog,
        None => ImportModelDecision::Use(fallback_model.to_string()),
    }
}

/// Runs the same incremental lemmatization as the Lemmatize page after an
/// import, using the chosen (or configured fallback) spaCy model. A scan
/// failure never discards the already imported book; it becomes a warning on
/// the summary page.
async fn lemmatize_after_import(
    state: &AppState,
    model: Option<&str>,
    text_id: i64,
    lang: Lang,
) -> LemmatizationOutcome {
    let Some(model) = model else {
        return LemmatizationOutcome::default();
    };
    let Some(_scan_guard) = state.try_begin_scan() else {
        return LemmatizationOutcome {
            notice: None,
            warning: Some(
                lang.pick(
                    "The book was imported, but another lemmatization scan is already running. You can run it later on the Lemmatize page.",
                    "Das Buch wurde importiert, aber es läuft bereits ein anderer Lemmatisierungs-Scan. Du kannst ihn später auf der Seite „Lemmatisieren“ starten.",
                )
                .to_string(),
            ),
        };
    };
    match scan_with_model_for(state, model, Some(text_id)).await {
        Ok(summary) => {
            let message = match lang {
                Lang::En => format!(
                    "Automatic lemmatization finished: {} forms added and {} vocabulary links updated.",
                    format_count(summary.forms_added),
                    format_count(summary.linked)
                ),
                Lang::De => format!(
                    "Automatische Lemmatisierung abgeschlossen: {} Formen ergänzt und {} Vokabel-Verknüpfungen aktualisiert.",
                    format_count(summary.forms_added),
                    format_count(summary.linked)
                ),
            };
            LemmatizationOutcome {
                notice: Some(message),
                warning: None,
            }
        }
        Err(error) => {
            tracing::error!("Automatische Lemmatisierung nach Import fehlgeschlagen: {error:#}");
            let message = match lang {
                Lang::En => format!(
                    "The book was imported, but automatic lemmatization failed: {error}. You can try again on the Lemmatize page."
                ),
                Lang::De => format!(
                    "Das Buch wurde importiert, aber die automatische Lemmatisierung ist fehlgeschlagen: {error}. Du kannst es auf der Seite „Lemmatisieren“ erneut versuchen."
                ),
            };
            LemmatizationOutcome {
                notice: None,
                warning: Some(message),
            }
        }
    }
}

/// Shows the empty import form.
pub async fn new_text_form(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let target_words = DEFAULT_TARGET_WORDS.to_string();
    let large_model_available = large_model_available(&state).await;
    render(
        ImportTemplate::new("", "", &target_words, true, None, lang)
            .with_model_dialog(large_model_available, false),
        lang,
    )
    .await
}

/// Imports a pasted text or a `.txt`/`.md` file and then shows a summary with
/// pages, words, and new vocabulary.
pub async fn create_text(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<Response, AppError> {
    let lang = state.lang();
    let mut submitted_title = String::new();
    let mut paste = String::new();
    let mut target_words_raw: Option<String> = None;
    let mut lemmatize_raw: Option<String> = None;
    let mut model_raw: Option<String> = None;
    let mut file: Option<(Option<String>, Vec<u8>)> = None;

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
        let filename = field.file_name().map(str::to_string);
        let data = field.bytes().await.map_err(|_| {
            AppError::bad_request(
                lang,
                lang.pick(
                    "The upload data could not be read.",
                    "Die Upload-Daten konnten nicht gelesen werden.",
                ),
            )
        })?;

        match name.as_str() {
            "title" => submitted_title = String::from_utf8_lossy(&data).into_owned(),
            "content" => paste = String::from_utf8_lossy(&data).into_owned(),
            "target_words" => {
                target_words_raw = Some(String::from_utf8_lossy(&data).into_owned());
            }
            "lemmatize" | "auto_lemmatize" | "lemmatize_after_import" => {
                lemmatize_raw = Some(String::from_utf8_lossy(&data).into_owned());
            }
            "model" => {
                let value = String::from_utf8_lossy(&data).trim().to_string();
                if !value.is_empty() {
                    model_raw = Some(value);
                }
            }
            "file" if !data.is_empty() => {
                if data.len() > MAX_EPUB_BYTES {
                    return Err(AppError::bad_request(
                        lang,
                        lang.pick(
                            "The file is too large. The maximum is 50 MB.",
                            "Die Datei ist zu groß. Maximal erlaubt sind 50 MB.",
                        ),
                    ));
                }
                file = Some((filename, data.to_vec()));
            }
            _ => {}
        }
    }

    let target_words_display = target_words_display(target_words_raw.as_deref());
    let target_words = parse_target_words(target_words_raw.as_deref());
    let lemmatize_requested = parse_lemmatize_flag(lemmatize_raw.as_deref());
    let large_available = if lemmatize_requested {
        large_model_available(&state).await
    } else {
        false
    };
    let lemmatize_model = match decide_import_model(
        lemmatize_requested,
        model_raw.as_deref(),
        large_available,
        &default_model(&state),
        lang,
    ) {
        ImportModelDecision::None => None,
        ImportModelDecision::Use(model) => Some(model),
        ImportModelDecision::AskDialog => {
            let message = if file.is_some() {
                lang.pick(
                    "Please choose a spaCy model and select the file again.",
                    "Bitte wähle ein spaCy-Modell und wähle die Datei erneut aus.",
                )
            } else {
                lang.pick(
                    "Please choose a spaCy model to continue.",
                    "Bitte wähle ein spaCy-Modell, um fortzufahren.",
                )
            };
            let view = ImportTemplate::new(
                submitted_title.trim(),
                &paste,
                &target_words_display,
                lemmatize_requested,
                Some(message),
                lang,
            )
            .with_model_dialog(large_available, true);
            return Ok(render(view, lang).await?.into_response());
        }
        ImportModelDecision::Error(message) => {
            let view = ImportTemplate::new(
                submitted_title.trim(),
                &paste,
                &target_words_display,
                lemmatize_requested,
                Some(&message),
                lang,
            )
            .with_model_dialog(large_available, false);
            return Ok(render(view, lang).await?.into_response());
        }
    };
    let (content, filename) = match file {
        Some((filename, bytes)) => {
            let filename_for_parse = filename.clone();
            let task = tokio::task::spawn_blocking(move || {
                let parser = crate::services::text_formats::parsers()
                    .into_iter()
                    .find(|parser| parser.matches(filename_for_parse.as_deref(), &bytes))
                    .expect("plain-text fallback parser is always registered");
                let source_kind = parser.source_kind();
                let parsed = parser.parse(&bytes, lang);
                let title_hint = parsed
                    .as_ref()
                    .ok()
                    .and_then(|parsed| parser.title_hint(parsed).map(str::to_string));
                (parsed, source_kind, title_hint)
            })
            .await
            .map_err(|error| {
                AppError::internal(lang, anyhow::anyhow!("text parser task failed: {error}"))
            })?;
            let (parsed_result, source_kind, title_hint) = task;
            let parsed = match parsed_result {
                Ok(parsed) => parsed,
                Err(crate::services::text_formats::TextParseError::TooLarge) => {
                    return Err(AppError::bad_request(
                        lang,
                        lang.pick(
                            "The file is too large. The maximum is 10 MB.",
                            "Die Datei ist zu groß. Maximal erlaubt sind 10 MB.",
                        ),
                    ));
                }
                Err(crate::services::text_formats::TextParseError::InvalidUtf8) => {
                    return Err(AppError::bad_request(
                        lang,
                        lang.pick(
                            "The file is not valid UTF-8 text.",
                            "Die Datei ist keine gültige UTF-8-Textdatei.",
                        ),
                    ));
                }
                Err(error) => {
                    let message = match &error {
                        crate::services::text_formats::TextParseError::Epub(epub_error) => {
                            epub_error_message(lang, epub_error)
                        }
                        other => format!("{other}"),
                    };
                    let view = ImportTemplate::new(
                        submitted_title.trim(),
                        "",
                        &target_words_display,
                        lemmatize_requested,
                        Some(&message),
                        lang,
                    )
                    .with_model_dialog(large_available, false);
                    return Ok(render(view, lang).await?.into_response());
                }
            };
            let title = match title_hint.as_deref() {
                Some(hint) => resolve_epub_title(
                    submitted_title.trim(),
                    filename.as_deref(),
                    Some(hint),
                    lang,
                ),
                None => resolve_title(
                    submitted_title.trim(),
                    filename.as_deref(),
                    parsed
                        .chapters
                        .first()
                        .map(|chapter| chapter.content.as_str())
                        .unwrap_or(""),
                    lang,
                ),
            };
            let import_title = title.clone();
            let summary = with_conn_lang(&state, lang, move |conn| {
                let summary =
                    import_parsed(conn, &import_title, &parsed, source_kind, target_words)?;
                crate::services::onboarding::sync_onboarding_guide(conn)?;
                Ok(summary)
            })
            .await?;

            let lemmatization =
                lemmatize_after_import(&state, lemmatize_model.as_deref(), summary.text_id, lang)
                    .await;
            let view = ImportSummaryTemplate::new(title, summary, lang)
                .with_lemmatization(lemmatization.notice, lemmatization.warning);
            return render(view, lang)
                .await
                .map(|html| html.into_response());
        }
        None => (paste, None::<String>),
    };

    let content = content.trim();
    if content.is_empty() {
        let view = ImportTemplate::new(
            submitted_title.trim(),
            content,
            &target_words_display,
            lemmatize_requested,
            Some(lang.pick("The text is empty.", "Der Text ist leer.")),
            lang,
        )
        .with_model_dialog(large_available, false);
        return Ok(render(view, lang).await?.into_response());
    }

    let title = resolve_title(submitted_title.trim(), filename.as_deref(), content, lang);
    let content = content.to_string();
    let import_title = title.clone();

    let summary = with_conn_lang(&state, lang, move |conn| {
        let summary = import_text(conn, &import_title, &content, target_words)?;
        crate::services::onboarding::sync_onboarding_guide(conn)?;
        Ok(summary)
    })
    .await?;

    let lemmatization =
        lemmatize_after_import(&state, lemmatize_model.as_deref(), summary.text_id, lang).await;
    let view = ImportSummaryTemplate::new(title, summary, lang)
        .with_lemmatization(lemmatization.notice, lemmatization.warning);
    render(view, lang)
        .await
        .map(|html| html.into_response())
}

/// Reads the desired page size; missing or invalid values yield 150, and the
/// range is clamped to 20 to 2000 words.
fn parse_target_words(raw: Option<&str>) -> usize {
    raw.and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(DEFAULT_TARGET_WORDS)
        .clamp(MIN_TARGET_WORDS, MAX_TARGET_WORDS)
}

/// Retains the entered or default value for error forms.
fn target_words_display(raw: Option<&str>) -> String {
    raw.map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("150")
        .to_string()
}

/// Determines the title: the entered title, otherwise the file name without
/// extension, otherwise the first non-empty line, otherwise "Untitled".
fn resolve_title(submitted: &str, filename: Option<&str>, content: &str, lang: Lang) -> String {
    let submitted = submitted.trim();
    if !submitted.is_empty() {
        return truncate_title(submitted);
    }

    if let Some(filename) = filename {
        let stem = std::path::Path::new(filename)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(str::trim)
            .unwrap_or("");
        if !stem.is_empty() {
            return truncate_title(stem);
        }
    }

    match content.lines().map(str::trim).find(|line| !line.is_empty()) {
        Some(line) => truncate_title(line),
        None => lang.pick("Untitled", "Ohne Titel").to_string(),
    }
}

/// Determines the title of an EPUB: the entered title, otherwise the package
/// Localized message for an EPUB parse failure (parser messages are
/// stored in German; the UI language decides what the user sees).
fn epub_error_message(lang: Lang, error: &crate::services::epub::EpubError) -> String {
    use crate::services::epub::EpubError::*;
    match error {
        InvalidArchive(source) => match lang {
            Lang::En => format!("The EPUB file could not be opened: {source}"),
            Lang::De => format!("Die EPUB-Datei konnte nicht geöffnet werden: {source}"),
        },
        TooManyEntries => match lang {
            Lang::En => "The EPUB file contains too many entries.".to_string(),
            Lang::De => "Die EPUB-Datei enthält zu viele Einträge.".to_string(),
        },
        MissingContainer => match lang {
            Lang::En => "The EPUB file has no container.xml.".to_string(),
            Lang::De => "Die EPUB-Datei enthält keine container.xml.".to_string(),
        },
        InvalidContainerXml(source) => match lang {
            Lang::En => format!("The EPUB container file is not valid XML: {source}"),
            Lang::De => format!("Die EPUB-Containerdatei ist kein gültiges XML: {source}"),
        },
        MissingPackagePath => match lang {
            Lang::En => "The EPUB file does not reference a package document.".to_string(),
            Lang::De => "Die EPUB-Datei verweist auf kein Paketdokument.".to_string(),
        },
        MissingPackage => match lang {
            Lang::En => "The EPUB package document is missing.".to_string(),
            Lang::De => "Das EPUB-Paketdokument fehlt.".to_string(),
        },
        InvalidPackageXml(source) => match lang {
            Lang::En => format!("The EPUB package document is not valid XML: {source}"),
            Lang::De => format!("Das EPUB-Paketdokument ist kein gültiges XML: {source}"),
        },
        InvalidNcxXml(source) => match lang {
            Lang::En => format!("The NCX is not valid XML: {source}"),
            Lang::De => format!("NCX ist kein gültiges XML: {source}"),
        },
        Encrypted => match lang {
            Lang::En => "The EPUB file is encrypted (DRM) and cannot be imported.".to_string(),
            Lang::De => "Die EPUB-Datei ist verschlüsselt (DRM) und kann nicht importiert werden."
                .to_string(),
        },
        EntryTooLarge { path } => match lang {
            Lang::En => format!("The EPUB entry {path} is too large."),
            Lang::De => format!("Der EPUB-Eintrag {path} ist zu groß."),
        },
        TextTooLarge => match lang {
            Lang::En => "The EPUB text is too large.".to_string(),
            Lang::De => "Der Text der EPUB-Datei ist zu groß.".to_string(),
        },
        NoReadableText => match lang {
            Lang::En => "The EPUB file contains no readable text.".to_string(),
            Lang::De => "Die EPUB-Datei enthält keinen lesbaren Text.".to_string(),
        },
        Io(source) => match lang {
            Lang::En => format!("I/O error: {source}"),
            Lang::De => format!("I/O-Fehler: {source}"),
        },
        Other(source) => format!("{source:#}"),
    }
}

/// title, otherwise the file name, otherwise "Untitled".
fn resolve_epub_title(
    submitted: &str,
    filename: Option<&str>,
    metadata_title: Option<&str>,
    lang: Lang,
) -> String {
    let submitted = submitted.trim();
    if !submitted.is_empty() {
        return truncate_title(submitted);
    }
    if let Some(title) = metadata_title
        .map(str::trim)
        .filter(|title| !title.is_empty())
    {
        return truncate_title(title);
    }
    if let Some(filename) = filename {
        let stem = std::path::Path::new(filename)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(str::trim)
            .unwrap_or("");
        if !stem.is_empty() {
            return truncate_title(stem);
        }
    }
    lang.pick("Untitled", "Ohne Titel").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_words_defaults_and_clamps() {
        assert_eq!(parse_target_words(None), 150);
        assert_eq!(parse_target_words(Some("")), 150);
        assert_eq!(parse_target_words(Some("   ")), 150);
        assert_eq!(parse_target_words(Some("keine Zahl")), 150);
        assert_eq!(parse_target_words(Some("19")), 20);
        assert_eq!(parse_target_words(Some("2001")), 2000);
        assert_eq!(parse_target_words(Some("300")), 300);
    }

    #[test]
    fn title_prefers_submitted_then_filename_then_first_line() {
        assert_eq!(
            resolve_title("  ", None, "\n\n  Kapitel eins\nZweite Zeile", Lang::De),
            "Kapitel eins"
        );
        assert_eq!(
            resolve_title("Eigener Titel", None, "Inhalt", Lang::De),
            "Eigener Titel"
        );
        assert_eq!(resolve_title("", None, "", Lang::De), "Ohne Titel");
        assert_eq!(
            resolve_title("", Some("Mein Text.md"), "Inhalt", Lang::De),
            "Mein Text"
        );
        assert_eq!(
            resolve_title("", Some("kapitel.eins.txt"), "Inhalt", Lang::De),
            "kapitel.eins"
        );
        assert_eq!(resolve_title("", None, "", Lang::En), "Untitled");
    }
}
