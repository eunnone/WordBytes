//! Handler for the library and text import.

use axum::extract::{Path, Query, State};
use axum::response::{Html, Redirect};
use axum::Form;
use serde::Deserialize;

use crate::i18n::Lang;
use crate::services::stats_charts::format_count;
use crate::repo::{DifficultyRepo, TextDifficulty, TextRepo, TextSummary, TextWordStats};
use crate::web::error::{render_with_lang as render, with_conn_lang, AppError};
use crate::web::state::AppState;
use crate::web::views::{
    sort_entries, sort_headers, LibraryEntry, LibrarySort, LibraryTemplate, SortDir,
};

const MAX_TITLE_CHARS: usize = 200;


/// Query parameters of the library.
#[derive(Debug, Deserialize)]
pub struct LibraryParams {
    pub sort: Option<String>,
    pub dir: Option<String>,
    pub q: Option<String>,
}

/// Form for renaming a text.
#[derive(Debug, Deserialize)]
pub struct RenameTextForm {
    pub title: String,
}

#[derive(Clone)]
pub(crate) struct LibraryRow {
    pub(crate) id: i64,
    pub(crate) title: String,
    pub(crate) current_page: i64,
    pub(crate) page_count: i64,
    pub(crate) progress_percent: i64,
    pub(crate) words_remaining_label: String,
    pub(crate) chapter_title: String,
    pub(crate) last_read: String,
    pub(crate) total_words_label: String,
    pub(crate) has_stats: bool,
    pub(crate) segments: Vec<StatusSegment>,
    pub(crate) bar_label: String,
    pub(crate) difficulty: Option<DifficultyView>,
}

#[derive(Clone)]
pub(crate) struct DifficultyView {
    pub(crate) label: &'static str,
    pub(crate) class: &'static str,
    pub(crate) tooltip: String,
}

#[derive(Clone)]
pub(crate) struct StatusSegment {
    pub(crate) class: &'static str,
    pub(crate) label: &'static str,
    pub(crate) count: i64,
    pub(crate) percent_label: String,
}

impl LibraryRow {
    fn from_summary(
        summary: TextSummary,
        stats: Option<TextWordStats>,
        difficulty: Option<&TextDifficulty>,
        lang: Lang,
    ) -> Self {
        let difficulty = difficulty_view(difficulty, lang);
        let progress_percent = if summary.page_count > 0 {
            ((summary.pages_read * 100 + summary.page_count / 2) / summary.page_count).clamp(0, 100)
        } else {
            0
        };
        let words_remaining = if summary.page_count > 0 {
            summary.total_words * (summary.page_count - summary.pages_read.min(summary.page_count))
                / summary.page_count
        } else {
            0
        };
        let (has_stats, segments, bar_label) = match stats {
            Some(stats) => {
                let counted_words = stats.counted_words();
                let percent = |count: i64| percent_label(count, counted_words);
                let segments = vec![
                    StatusSegment {
                        class: "bar-unknown",
                        label: lang.pick("Unknown", "Unbekannt"),
                        count: stats.unknown,
                        percent_label: percent(stats.unknown),
                    },
                    StatusSegment {
                        class: "bar-learning",
                        label: lang.pick("Learning", "Lernend"),
                        count: stats.learning,
                        percent_label: percent(stats.learning),
                    },
                    StatusSegment {
                        class: "bar-known",
                        label: lang.pick("Known", "Bekannt"),
                        count: stats.known,
                        percent_label: percent(stats.known),
                    },
                    StatusSegment {
                        class: "bar-ignored",
                        label: lang.pick("Ignored", "Ignoriert"),
                        count: stats.ignored,
                        percent_label: percent(stats.ignored),
                    },
                ];
                let counts = segments
                    .iter()
                    .map(|segment| {
                        format!(
                            "{}: {} ({})",
                            segment.label, segment.count, segment.percent_label
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" · ");
                let calculated_at = format_timestamp(&stats.calculated_at);
                let names_note = likely_names_note(stats.likely_names, lang);
                let bar_label = match lang {
                    Lang::En => format!(
                        "{counts} · {counted_words} counted of {} distinct words{names_note} (calculated {calculated_at})",
                        stats.unique_words
                    ),
                    Lang::De => format!(
                        "{counts} · {counted_words} gezählt von {} verschiedenen Wörtern{names_note} (berechnet {calculated_at})",
                        stats.unique_words
                    ),
                };
                (true, segments, bar_label)
            }
            None => (false, Vec::new(), String::new()),
        };

        Self {
            id: summary.id,
            title: summary.title,
            current_page: summary.current_page,
            page_count: summary.page_count,
            progress_percent,
            words_remaining_label: format_count(words_remaining),
            chapter_title: String::new(),
            last_read: format_last_read(summary.last_read_at, lang),
            total_words_label: format_count(summary.total_words),
            has_stats,
            segments,
            bar_label,
            difficulty,
        }
    }
}

/// Formats a share of the distinct words for the bar tooltips.
fn percent_label(count: i64, total: i64) -> String {
    if count <= 0 || total <= 0 {
        return "0%".to_string();
    }
    let percent = count as f64 / total as f64 * 100.0;
    if percent < 0.1 {
        "<0.1%".to_string()
    } else if percent < 10.0 {
        format!("{percent:.1}%")
    } else {
        format!("{percent:.0}%")
    }
}

/// Explains the likely-name exclusion in the status bar tooltip.
fn likely_names_note(count: i64, lang: Lang) -> String {
    if count <= 0 {
        return String::new();
    }
    match lang {
        Lang::En if count == 1 => " · 1 likely name not counted as Unknown".to_string(),
        Lang::En => format!(" · {count} likely names not counted as Unknown"),
        Lang::De if count == 1 => {
            " · 1 wahrscheinlicher Name nicht als unbekannt gezählt".to_string()
        }
        Lang::De => format!(" · {count} wahrscheinliche Namen nicht als unbekannt gezählt"),
    }
}

fn difficulty_view(difficulty: Option<&TextDifficulty>, lang: Lang) -> Option<DifficultyView> {
    let difficulty = difficulty?;
    let level = difficulty.level()?;
    let p90 = difficulty.p90_rank?;
    let rare = difficulty.rare_share() * 100.0;
    let unlisted = difficulty.unlisted_share() * 100.0;
    let tooltip = match lang {
        Lang::En => format!(
            "Estimated vocabulary level. 90% of listed words are within the top {p90} lemmas; {rare:.1}% of all words are outside the top 5,000 ({unlisted:.1}% unlisted)."
        ),
        Lang::De => format!(
            "Geschätztes Vokabelniveau. 90 % der gelisteten Wörter liegen in den häufigsten {p90} Lemmata; {rare:.1} % aller Wörter liegen außerhalb der häufigsten 5.000 ({unlisted:.1} % nicht gelistet)."
        ),
    };
    Some(DifficultyView {
        label: crate::web::views::difficulty_label(level),
        class: crate::web::views::difficulty_css_class(level),
        tooltip,
    })
}

/// Landing-page extras computed beside the summaries: the continue-hero
/// candidate (most recently read, unfinished text) and its chapter.
struct LibraryExtras {
    hero_id: Option<i64>,
    hero_chapter: String,
}

fn library_extras(repo: &TextRepo<'_>, summaries: &[TextSummary]) -> anyhow::Result<LibraryExtras> {
    let is_finished = |s: &TextSummary| s.page_count > 0 && s.pages_read >= s.page_count;
    let is_in_progress = |s: &TextSummary| {
        !is_finished(s) && (s.pages_read > 0 || s.current_page > 1) && s.last_read_at.is_some()
    };
    let hero = summaries
        .iter()
        .filter(|s| is_in_progress(s))
        .max_by(|a, b| a.last_read_at.cmp(&b.last_read_at));
    let (hero_id, hero_chapter) = match hero {
        Some(hero) => {
            let chapter = repo
                .chapter_for_page(hero.id, hero.current_page)?
                .map(|chapter| chapter.title)
                .unwrap_or_default();
            (Some(hero.id), chapter)
        }
        None => (None, String::new()),
    };
    Ok(LibraryExtras {
        hero_id,
        hero_chapter,
    })
}

/// Shows all texts with reading progress.
pub async fn library(
    State(state): State<AppState>,
    Query(params): Query<LibraryParams>,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let search_query = params.q.as_deref().map(str::trim).unwrap_or("").to_string();
    let search_needle = if search_query.is_empty() {
        None
    } else {
        Some(search_query.to_lowercase())
    };
    let params_sort = params.sort.clone();
    let params_dir = params.dir.clone();
    let persist_sort = params.sort.is_some() || params.dir.is_some();

    let (sort, dir, summaries, stats, difficulties, extras, spawn_background) =
        with_conn_lang(&state, lang, move |conn| {
        let settings = crate::repo::SettingsRepo::new(conn);
        let stored_sort = LibrarySort::parse(
            settings.get_library_sort()?.as_deref(),
            LibrarySort::LastRead,
        );
        let sort = LibrarySort::parse(params_sort.as_deref(), stored_sort);
        let dir = if let Some(dir) = SortDir::parse(params_dir.as_deref()) {
            dir
        } else if params_sort.is_some() {
            sort.default_dir()
        } else {
            SortDir::parse(settings.get_library_dir()?.as_deref())
                .unwrap_or_else(|| sort.default_dir())
        };
        if persist_sort {
            settings.set_library_sort(sort.key(), dir.key())?;
        }
        crate::services::onboarding::sync_onboarding_guide(conn)?;
        let dirty = crate::services::dirty_rows(conn)?;
        let spawn_background = if dirty.len() == 1 {
            if let Err(error) = crate::services::process_dirty_row(conn, dirty[0]) {
                tracing::warn!(
                    "Library snapshot refresh failed for text {}: {error:#}",
                    dirty[0].text_id
                );
            }
            false
        } else {
            dirty.len() > 1
        };
        let repo = TextRepo::new(conn);
        let mut summaries = repo.list()?;
        if let Some(needle) = &search_needle {
            summaries.retain(|summary| summary.title.to_lowercase().contains(needle));
        }
        let stats = repo.all_word_stats()?;
        let difficulties = DifficultyRepo::new(conn).all()?;
        let extras = library_extras(&repo, &summaries)?;
        Ok((
            sort,
            dir,
            summaries,
            stats,
            difficulties,
            extras,
            spawn_background,
        ))
    })
    .await?;

    if spawn_background {
        spawn_library_refresh(&state);
    }

    let mut entries: Vec<LibraryEntry> = summaries
        .into_iter()
        .map(|summary| LibraryEntry {
            stats: stats.get(&summary.id).cloned(),
            difficulty: difficulties.get(&summary.id).cloned(),
            summary,
        })
        .collect();
    sort_entries(&mut entries, sort, dir);

    let texts: Vec<LibraryRow> = entries
        .into_iter()
        .map(|entry| {
            LibraryRow::from_summary(entry.summary, entry.stats, entry.difficulty.as_ref(), lang)
        })
        .collect();
    let hero = extras.hero_id.and_then(|id| {
        texts
            .iter()
            .find(|row| row.id == id)
            .cloned()
            .map(|mut row| {
                row.chapter_title = extras.hero_chapter.clone();
                row
            })
    });
    let headers = sort_headers(lang, sort, dir, &search_query);
    render(
        LibraryTemplate {
            texts,
            headers,
            hero,
            search_query,
            lang,
        },
        lang,
    )
    .await
}

/// Renames a text and returns to the library.
pub async fn rename_text(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Form(form): Form<RenameTextForm>,
) -> Result<Redirect, AppError> {
    let lang = state.lang();
    let title = truncate_title(form.title.trim());
    if !title.is_empty() {
        let title = title.to_string();
        with_conn_lang(&state, lang, move |conn| {
            Ok(TextRepo::new(conn).rename(id, &title)?)
        })
        .await?;
    }
    Ok(Redirect::to("/"))
}

/// Deletes a text including its pages and returns to the library.
pub async fn delete_text(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Redirect, AppError> {
    let lang = state.lang();
    with_conn_lang(&state, lang, move |conn| Ok(TextRepo::new(conn).delete(id)?)).await?;
    Ok(Redirect::to("/"))
}

/// Starts one guarded background worker that recomputes all currently dirty
/// library snapshots. Returns immediately; a second call while a worker is
/// active is ignored.
fn spawn_library_refresh(state: &AppState) {
    let Some(guard) = state.try_begin_library_refresh() else {
        return;
    };
    let pool = state.pool.clone();
    tokio::task::spawn_blocking(move || {
        let _guard = guard;
        let Ok(mut conn) = pool.get() else {
            tracing::warn!("Library background refresh: no database connection available");
            return;
        };
        let processed = crate::services::process_dirty_rows(&mut conn);
        if processed > 0 {
            tracing::info!("Refreshed {processed} library snapshots in the background");
        }
    });
}

/// Truncates a title Unicode-safely to at most 200 characters.
pub(super) fn truncate_title(title: &str) -> String {
    if title.chars().count() <= MAX_TITLE_CHARS {
        return title.to_string();
    }
    let mut shortened: String = title.chars().take(MAX_TITLE_CHARS - 1).collect();
    shortened.push('…');
    shortened
}

fn format_last_read(last_read_at: Option<String>, lang: Lang) -> String {
    match last_read_at {
        Some(timestamp) => format_relative_timestamp(&timestamp, lang),
        None => lang.pick("not yet read", "noch nicht gelesen").to_string(),
    }
}

/// Formats an RFC 3339 timestamp relatively for display.
pub(crate) fn format_relative_timestamp(timestamp: &str, lang: Lang) -> String {
    let seconds_ago = chrono::DateTime::parse_from_rfc3339(timestamp)
        .map(|parsed| (chrono::Utc::now() - parsed.with_timezone(&chrono::Utc)).num_seconds())
        .unwrap_or(i64::MAX);
    format_relative_time(seconds_ago, timestamp, lang)
}

/// Formats a reading timestamp relatively. After 30 days the ISO date is
/// shown so that the display does not become unwieldy.
pub(crate) fn format_relative_time(seconds_ago: i64, exact_date: &str, lang: Lang) -> String {
    let seconds_ago = seconds_ago.max(0);
    match seconds_ago {
        seconds if seconds < 60 => lang.pick("just now", "gerade eben").to_string(),
        seconds if seconds < 3_600 => {
            let minutes = seconds / 60;
            match lang {
                Lang::En if minutes == 1 => "1 min ago".to_string(),
                Lang::En => format!("{minutes} min ago"),
                Lang::De if minutes == 1 => "vor 1 Min.".to_string(),
                Lang::De => format!("vor {minutes} Min."),
            }
        }
        seconds if seconds < 86_400 => {
            let hours = seconds / 3_600;
            match lang {
                Lang::En if hours == 1 => "1 hr ago".to_string(),
                Lang::En => format!("{hours} hr ago"),
                Lang::De if hours == 1 => "vor 1 Std.".to_string(),
                Lang::De => format!("vor {hours} Std."),
            }
        }
        seconds if seconds < 172_800 => lang.pick("yesterday", "gestern").to_string(),
        seconds if seconds < 2_592_000 => {
            let days = seconds / 86_400;
            match lang {
                Lang::En if days == 1 => "1 day ago".to_string(),
                Lang::En => format!("{days} days ago"),
                Lang::De if days == 1 => "vor 1 Tag".to_string(),
                Lang::De => format!("vor {days} Tagen"),
            }
        }
        _ => exact_date.get(..10).unwrap_or(exact_date).to_string(),
    }
}

/// Formats an ISO timestamp for display.
fn format_timestamp(timestamp: &str) -> String {
    timestamp
        .replace('T', " ")
        .trim_end_matches('Z')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_labels_use_the_distinct_word_total() {
        assert_eq!(percent_label(1_390, 6_950), "20%");
        assert_eq!(percent_label(5, 10), "50%");
        assert_eq!(percent_label(2, 3), "67%");
        assert_eq!(percent_label(1, 2_000), "<0.1%");
        assert_eq!(percent_label(0, 10), "0%");
        assert_eq!(percent_label(4, 0), "0%");
    }

    #[test]
    fn title_is_capped_at_200_characters_unicode_safe() {
        let long = "ä".repeat(250);
        let title = truncate_title(&long);
        assert!(title.chars().count() <= 200);
        assert!(title.ends_with('…'));
        assert_eq!(truncate_title("kurz"), "kurz");
    }

    #[test]
    fn relative_time_uses_minutes_hours_and_days() {
        assert_eq!(
            format_relative_time(0, "2026-01-02T03:04:05Z", Lang::En),
            "just now"
        );
        assert_eq!(
            format_relative_time(59, "2026-01-02T03:04:05Z", Lang::En),
            "just now"
        );
        assert_eq!(
            format_relative_time(60, "2026-01-02T03:04:05Z", Lang::En),
            "1 min ago"
        );
        assert_eq!(
            format_relative_time(3_599, "2026-01-02T03:04:05Z", Lang::En),
            "59 min ago"
        );
        assert_eq!(
            format_relative_time(3_600, "2026-01-02T03:04:05Z", Lang::En),
            "1 hr ago"
        );
        assert_eq!(
            format_relative_time(86_399, "2026-01-02T03:04:05Z", Lang::En),
            "23 hr ago"
        );
        assert_eq!(
            format_relative_time(86_400, "2026-01-02T03:04:05Z", Lang::En),
            "yesterday"
        );
        assert_eq!(
            format_relative_time(172_799, "2026-01-02T03:04:05Z", Lang::En),
            "yesterday"
        );
        assert_eq!(
            format_relative_time(172_800, "2026-01-02T03:04:05Z", Lang::En),
            "2 days ago"
        );
        assert_eq!(
            format_relative_time(2_591_999, "2026-01-02T03:04:05Z", Lang::En),
            "29 days ago"
        );
        assert_eq!(
            format_relative_time(2_592_000, "2026-01-02T03:04:05Z", Lang::En),
            "2026-01-02"
        );
    }

    #[test]
    fn relative_time_is_localized_and_handles_future_timestamps() {
        assert_eq!(
            format_relative_time(0, "2026-01-02T03:04:05Z", Lang::De),
            "gerade eben"
        );
        assert_eq!(
            format_relative_time(60, "2026-01-02T03:04:05Z", Lang::De),
            "vor 1 Min."
        );
        assert_eq!(
            format_relative_time(3_600, "2026-01-02T03:04:05Z", Lang::De),
            "vor 1 Std."
        );
        assert_eq!(
            format_relative_time(86_400, "2026-01-02T03:04:05Z", Lang::De),
            "gestern"
        );
        assert_eq!(
            format_relative_time(172_800, "2026-01-02T03:04:05Z", Lang::De),
            "vor 2 Tagen"
        );
        assert_eq!(
            format_relative_time(-5, "2026-01-02T03:04:05Z", Lang::De),
            "gerade eben"
        );
        assert_eq!(format_last_read(None, Lang::De), "noch nicht gelesen");
    }
}
