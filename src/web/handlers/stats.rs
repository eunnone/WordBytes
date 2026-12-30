//! Handler for the statistics page and reading-time tracking.

use askama::Template;
use axum::extract::{Form, Query, State};
use axum::http::StatusCode;
use axum::response::Html;
use chrono::{SecondsFormat, Utc};
use serde::Deserialize;

use crate::db::with_conn;
use crate::i18n::Lang;
use crate::models::Status;
use crate::repo::stats::{format_count, GrowthRange, GrowthSeries, Stats, StatsOptions};
use crate::repo::StatsRepo;
use crate::web::error::{render_with_lang as render, with_conn_lang, AppError};
use crate::web::forms::is_truthy;
use crate::web::state::AppState;

/// Upper bound for one heartbeat. This protects the totals from a tab that was
/// suspended for a long time and then reports a huge chunk at once.
const MAX_READING_CHUNK_SECONDS: i64 = 300;

#[derive(Template)]
#[template(path = "stats.html")]
struct StatsTemplate {
    stats: Stats,
    reading_time: String,
    words_read_label: String,
    pages_progress_label: String,
    daily_words_note: String,
    reading_speed_note: String,
    active_days_note: String,
    growth_velocity_label: String,
    growth_ranges: Vec<ToggleLink>,
    growth_series_options: Vec<ToggleLink>,
    words_last_7_label: String,
    words_last_30_label: String,
    minutes_last_7_label: String,
    minutes_last_30_label: String,
    vocabulary_rows: Vec<VocabularyStatusRow>,
    vocabulary_status_bar: Vec<StatusBarSegment>,
    vocabulary_bar_label: String,
    lang: Lang,
}

struct VocabularyStatusRow {
    label: &'static str,
    class: &'static str,
    base: String,
    forms: String,
    total: String,
    share: String,
}

struct StatusBarSegment {
    class: &'static str,
    label: &'static str,
    count: i64,
    count_label: String,
    percent_label: String,
}

struct ToggleLink {
    label: String,
    href: String,
    active: bool,
    dot_class: &'static str,
}

/// Query flags for the growth chart toggles.
#[derive(Debug, Default, Deserialize)]
pub struct StatsParams {
    #[serde(default)]
    pub growth: Option<String>,
    #[serde(default)]
    pub series: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ReadingTimeForm {
    pub seconds: i64,
    /// Reader context of the heartbeat: the page being viewed. Absent on
    /// non-reader pages, where only the daily total is accumulated.
    #[serde(default)]
    pub text_id: Option<i64>,
    #[serde(default)]
    pub page: Option<i64>,
    #[serde(default)]
    pub bottom: Option<String>,
}

/// Shows the reading statistics with time windows relative to now.
pub async fn stats(
    State(state): State<AppState>,
    Query(params): Query<StatsParams>,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let range = GrowthRange::parse(params.growth.as_deref());
    let series = GrowthSeries::parse(params.series.as_deref());
    let mut stats = with_conn_lang(&state, lang, move |conn| {
        Ok(StatsRepo::new(conn).compute_with_options(
            chrono::Utc::now(),
            StatsOptions {
                growth_range: range,
                growth_series: series,
            },
        )?)
    })
    .await?;
    for month in &mut stats.heatmap.months {
        month.label = heatmap_month_label(month.month, month.year, lang);
    }

    let reading_time = format_reading_time(stats.reading_seconds, lang);
    let words_read_label = format_count(stats.words_read);
    let pages_progress_label = format!(
        "{} / {}",
        format_count(stats.pages_read),
        format_count(stats.pages_total)
    );
    let daily_words_note = stats
        .words_per_active_day
        .map(|average| match lang {
            Lang::En => format!("≈ {} words per active day", format_count(average)),
            Lang::De => format!("≈ {} Wörter pro aktivem Tag", format_count(average)),
        })
        .unwrap_or_default();
    let reading_speed_note = {
        let mut parts = Vec::new();
        if let Some(wpm) = stats.words_per_minute {
            parts.push(match lang {
                Lang::En => format!("≈ {wpm} wpm"),
                Lang::De => format!("≈ {wpm} Wörter/Min."),
            });
        }
        if let Some(seconds) = stats.seconds_per_active_day {
            let average = format_reading_time(seconds, lang);
            parts.push(match lang {
                Lang::En => format!("≈ {average} per active day"),
                Lang::De => format!("≈ {average} pro aktivem Tag"),
            });
        }
        parts.join(" · ")
    };
    let active_days_note = if stats.active_day_count > 0 {
        match lang {
            Lang::En if stats.active_day_count == 1 => "1 active day total".to_string(),
            Lang::En => format!("{} active days total", format_count(stats.active_day_count)),
            Lang::De if stats.active_day_count == 1 => "1 aktiver Tag insgesamt".to_string(),
            Lang::De => format!(
                "{} aktive Tage insgesamt",
                format_count(stats.active_day_count)
            ),
        }
    } else {
        String::new()
    };
    let growth_velocity_label = if stats.growth.has_data {
        let per_day = if stats.growth.window_days > 0 {
            ((stats.growth.known_delta as f64) / stats.growth.window_days as f64).round() as i64
        } else {
            0
        };
        match lang {
            Lang::En => format!("≈ +{} known / day", format_count(per_day)),
            Lang::De => format!("≈ +{} bekannt / Tag", format_count(per_day)),
        }
    } else {
        String::new()
    };
    let growth_ranges = growth_range_options(range, series, lang);
    let growth_series_options = growth_series_options(range, series, lang);

    let vocabulary_rows = vocabulary_rows(&stats, lang);
    let (vocabulary_status_bar, vocabulary_bar_label) = vocabulary_status_bar(&stats, lang);
    let words_last_7_label = format_count(stats.words_last_7_days);
    let words_last_30_label = format_count(stats.words_last_30_days);
    let minutes_last_7_label =
        format_reading_time(stats.minutes_last_7_days.saturating_mul(60), lang);
    let minutes_last_30_label =
        format_reading_time(stats.minutes_last_30_days.saturating_mul(60), lang);
    render(
        StatsTemplate {
            stats,
            reading_time,
            words_read_label,
            pages_progress_label,
            daily_words_note,
            reading_speed_note,
            active_days_note,
            growth_velocity_label,
            growth_ranges,
            growth_series_options,
            words_last_7_label,
            words_last_30_label,
            minutes_last_7_label,
            minutes_last_30_label,
            vocabulary_rows,
            vocabulary_status_bar,
            vocabulary_bar_label,
            lang,
        },
        lang,
    )
    .await
}

fn growth_range_options(active: GrowthRange, series: GrowthSeries, lang: Lang) -> Vec<ToggleLink> {
    [
        GrowthRange::Days7,
        GrowthRange::Days30,
        GrowthRange::Days90,
        GrowthRange::All,
    ]
    .into_iter()
    .map(|option| {
        let label = match option {
            GrowthRange::Days7 => match lang {
                Lang::En => "7d".to_string(),
                Lang::De => "7 T".to_string(),
            },
            GrowthRange::Days30 => match lang {
                Lang::En => "30d".to_string(),
                Lang::De => "30 T".to_string(),
            },
            GrowthRange::Days90 => match lang {
                Lang::En => "90d".to_string(),
                Lang::De => "90 T".to_string(),
            },
            GrowthRange::All => lang.pick("All", "Alle").to_string(),
        };
        ToggleLink {
            label,
            href: format!("/stats?growth={}&series={}", option.param(), series.param()),
            active: option == active,
            dot_class: "",
        }
    })
    .collect()
}

fn growth_series_options(range: GrowthRange, active: GrowthSeries, lang: Lang) -> Vec<ToggleLink> {
    [
        GrowthSeries::Both,
        GrowthSeries::Known,
        GrowthSeries::Learning,
    ]
    .into_iter()
    .map(|option| ToggleLink {
        label: match option {
            GrowthSeries::Both => lang.pick("Both", "Beide").to_string(),
            GrowthSeries::Known => lang.pick("Known", "Bekannt").to_string(),
            GrowthSeries::Learning => lang.pick("Learning", "Lernend").to_string(),
        },
        href: format!("/stats?growth={}&series={}", range.param(), option.param()),
        active: option == active,
        dot_class: match option {
            GrowthSeries::Both => "",
            GrowthSeries::Known => "known",
            GrowthSeries::Learning => "learning",
        },
    })
    .collect()
}

fn vocabulary_status_bar(stats: &Stats, lang: Lang) -> (Vec<StatusBarSegment>, String) {
    const STATUSES: [Status; 4] = [
        Status::Known,
        Status::Learning,
        Status::Unknown,
        Status::Ignored,
    ];
    // The figure represents vocabulary families, so it counts base words only
    // and ignores linked inflected forms.
    let base_total: i64 = STATUSES
        .into_iter()
        .map(|status| stats.vocabulary.split(status).base)
        .sum();
    let segments: Vec<StatusBarSegment> = STATUSES
        .into_iter()
        .map(|status| {
            let count = stats.vocabulary.split(status).base;
            StatusBarSegment {
                class: match status {
                    Status::Known => "bar-known",
                    Status::Learning => "bar-learning",
                    Status::Unknown => "bar-unknown",
                    Status::Ignored => "bar-ignored",
                },
                label: status.label(lang),
                count,
                count_label: format_count(count),
                percent_label: format_share(count, base_total),
            }
        })
        .collect();
    let label = segments
        .iter()
        .filter(|segment| segment.count > 0)
        .map(|segment| {
            format!(
                "{}: {} ({})",
                segment.label, segment.count_label, segment.percent_label
            )
        })
        .collect::<Vec<_>>()
        .join(" · ");
    (segments, label)
}

fn heatmap_month_label(month: u32, year: i32, lang: Lang) -> String {
    const EN: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const DE: [&str; 12] = [
        "Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez",
    ];
    let names = match lang {
        Lang::En => EN,
        Lang::De => DE,
    };
    let name = names[month.saturating_sub(1).min(11) as usize];
    if month == 1 {
        format!("{name} '{}", year.rem_euclid(100))
    } else {
        name.to_string()
    }
}

fn vocabulary_rows(stats: &Stats, lang: Lang) -> Vec<VocabularyStatusRow> {
    let grand_total = stats.vocabulary.total();
    [
        Status::Known,
        Status::Learning,
        Status::Unknown,
        Status::Ignored,
    ]
    .into_iter()
    .map(|status| {
        let split = stats.vocabulary.split(status);
        VocabularyStatusRow {
            label: status.label(lang),
            class: status.css_class(),
            base: format_count(split.base),
            forms: format_count(split.forms),
            total: format_count(split.total()),
            share: format_share(split.total(), grand_total),
        }
    })
    .collect()
}

fn format_share(part: i64, total: i64) -> String {
    if part <= 0 || total <= 0 {
        return "0.0%".to_string();
    }
    let percent = part as f64 / total as f64 * 100.0;
    if percent < 0.05 {
        "0.0%".to_string()
    } else {
        format!("{percent:.1}%")
    }
}

/// Accumulates active reader time for the current UTC day.
pub async fn record_reading_time(
    State(state): State<AppState>,
    Form(form): Form<ReadingTimeForm>,
) -> StatusCode {
    let seconds = form.seconds.clamp(0, MAX_READING_CHUNK_SECONDS);
    let bottom_reached = form.bottom.as_deref().is_some_and(is_truthy);
    let page_context = match (form.text_id, form.page) {
        (Some(text_id), Some(page)) if text_id > 0 && page > 0 => Some((text_id, page)),
        _ => None,
    };
    if seconds == 0 && page_context.is_none() {
        return StatusCode::NO_CONTENT;
    }

    let now = Utc::now();
    let day = now.format("%Y-%m-%d").to_string();
    let updated_at = now.to_rfc3339_opts(SecondsFormat::Secs, true);
    match with_conn(&state.pool, move |conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if seconds > 0 {
            StatsRepo::new(&tx).add_reading_seconds(&day, seconds, &updated_at)?;
        }
        if let Some((text_id, page)) = page_context {
            crate::services::record_page_view(
                &tx,
                text_id,
                page,
                seconds,
                bottom_reached,
                &updated_at,
            )?;
        }
        tx.commit()?;
        Ok(())
    })
    .await
    {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(error) => {
            tracing::warn!("Reading time could not be stored: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

fn format_reading_time(seconds: i64, lang: Lang) -> String {
    if seconds <= 0 {
        return lang.pick("0 min", "0 Min.").to_string();
    }
    if seconds < 60 {
        return lang.pick("< 1 min", "< 1 Min.").to_string();
    }

    let minutes = (seconds + 30) / 60;
    let hours = minutes / 60;
    let rest = minutes % 60;
    match lang {
        Lang::En if hours == 0 => format!("{minutes} min"),
        Lang::En if rest == 0 => format!("{hours} h"),
        Lang::En => format!("{hours} h {rest} min"),
        Lang::De if hours == 0 => format!("{minutes} Min."),
        Lang::De if rest == 0 => format!("{hours} Std."),
        Lang::De => format!("{hours} Std. {rest} Min."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_reading_time_for_both_languages() {
        assert_eq!(format_reading_time(0, Lang::En), "0 min");
        assert_eq!(format_reading_time(30, Lang::En), "< 1 min");
        assert_eq!(format_reading_time(60, Lang::En), "1 min");
        assert_eq!(format_reading_time(3_600, Lang::En), "1 h");
        assert_eq!(format_reading_time(3_900, Lang::En), "1 h 5 min");
        assert_eq!(format_reading_time(90, Lang::De), "2 Min.");
        assert_eq!(format_reading_time(3_600, Lang::De), "1 Std.");
    }

    #[test]
    fn formats_vocabulary_shares() {
        assert_eq!(format_share(0, 0), "0.0%");
        assert_eq!(format_share(26, 60_836), "0.0%");
        assert_eq!(format_share(44, 60_836), "0.1%");
        assert_eq!(format_share(6_670, 60_836), "11.0%");
        assert_eq!(format_share(54_096, 60_836), "88.9%");
    }

    #[test]
    fn formats_heatmap_month_labels_in_both_languages() {
        assert_eq!(heatmap_month_label(1, 2026, Lang::En), "Jan '26");
        assert_eq!(heatmap_month_label(12, 2026, Lang::En), "Dec");
        assert_eq!(heatmap_month_label(3, 2026, Lang::De), "Mär");
        assert_eq!(heatmap_month_label(10, 2026, Lang::De), "Okt");
    }
}
