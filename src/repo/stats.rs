//! Repository for reading statistics.
//!
//! The page is assembled from aggregate queries only; no query walks the
//! vocabulary or page tables row by row. Activity is grouped by UTC day, which
//! keeps timestamps consistent with the rest of the application.

use std::collections::{BTreeMap, HashSet};

use crate::db::Result;
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use rusqlite::params;

use crate::models::Status;

/// Number of vocabulary items per learning status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatusCounts {
    pub unknown: i64,
    pub learning: i64,
    pub known: i64,
    pub ignored: i64,
}

/// Base words and forms for one status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatusSplit {
    pub base: i64,
    pub forms: i64,
}

impl StatusSplit {
    pub fn total(self) -> i64 {
        self.base + self.forms
    }
}

/// Full vocabulary breakdown by status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VocabularyBreakdown {
    pub unknown: StatusSplit,
    pub learning: StatusSplit,
    pub known: StatusSplit,
    pub ignored: StatusSplit,
}

impl VocabularyBreakdown {
    pub fn split(self, status: Status) -> StatusSplit {
        match status {
            Status::Unknown => self.unknown,
            Status::Learning => self.learning,
            Status::Known => self.known,
            Status::Ignored => self.ignored,
        }
    }

    pub fn total(self) -> i64 {
        self.unknown.total() + self.learning.total() + self.known.total() + self.ignored.total()
    }
}

/// Formats an integer with thousands separators.
pub fn format_count(value: i64) -> String {
    let digits = value.abs().to_string();
    let mut formatted = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            formatted.push(',');
        }
        formatted.push(character);
    }
    if value < 0 {
        formatted.insert(0, '-');
    }
    formatted
}

/// Words, pages, and reading time for one day.
#[derive(Debug, Clone, Copy, Default)]
struct DayTotals {
    words: i64,
    pages: i64,
    seconds: i64,
}

/// One day in the daily words-read chart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyActivity {
    pub day: String,
    pub words: i64,
    pub pages: i64,
    pub seconds: i64,
    pub minutes: i64,
    /// Bar height relative to the chart's clean y-axis ceiling, in percent.
    pub words_percent: u8,
}

/// One cell of the GitHub-style activity heatmap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeatmapDay {
    pub day: String,
    pub words: i64,
    pub minutes: i64,
    pub level: u8,
    pub in_range: bool,
}

/// One Monday-to-Sunday column of the heatmap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeatmapWeek {
    pub days: Vec<HeatmapDay>,
}

/// Positioned label along a chart's x axis.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChartTick {
    pub label: String,
    /// Position from the left edge, in percent (formatted for CSS).
    pub percent: String,
}

/// Month label across the heatmap grid; the handler fills the localized
/// `label` because the repository stays language-neutral.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HeatmapMonth {
    pub month: u32,
    pub year: i32,
    pub label: String,
    /// 1-based CSS grid column where the month starts.
    pub column_start: usize,
    /// Number of week columns the month spans.
    pub column_span: usize,
}

/// Heatmap grid plus labels and its adaptive window.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HeatmapChart {
    pub weeks: Vec<HeatmapWeek>,
    pub months: Vec<HeatmapMonth>,
    pub week_count: usize,
    /// 90 for compact/new-user view, 365 for the full year.
    pub window_days: i64,
    pub start_label: String,
    pub end_label: String,
}

/// Which timeframe the vocabulary-growth chart should display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GrowthRange {
    Days7,
    Days30,
    #[default]
    Days90,
    All,
}

impl GrowthRange {
    /// Parses the `?growth=` query value; unknown or missing means 90 days.
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("7") => Self::Days7,
            Some("30") => Self::Days30,
            Some("all") => Self::All,
            _ => Self::Days90,
        }
    }

    pub fn param(self) -> &'static str {
        match self {
            Self::Days7 => "7",
            Self::Days30 => "30",
            Self::Days90 => "90",
            Self::All => "all",
        }
    }

    fn window_days(self) -> Option<i64> {
        match self {
            Self::Days7 => Some(7),
            Self::Days30 => Some(30),
            Self::Days90 => Some(90),
            Self::All => None,
        }
    }
}

/// Which series the vocabulary-growth chart shows. Isolating one series
/// rescales the y axis so small series such as learning stay readable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GrowthSeries {
    #[default]
    Both,
    Known,
    Learning,
}

impl GrowthSeries {
    /// Parses the `?series=` query value; unknown or missing means both.
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("known") => Self::Known,
            Some("learning") => Self::Learning,
            _ => Self::Both,
        }
    }

    pub fn param(self) -> &'static str {
        match self {
            Self::Both => "both",
            Self::Known => "known",
            Self::Learning => "learning",
        }
    }
}

/// Options selected through the stats page query string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatsOptions {
    pub growth_range: GrowthRange,
    pub growth_series: GrowthSeries,
}

/// One hoverable day in the vocabulary-growth chart.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GrowthPoint {
    pub day: String,
    pub known_label: String,
    pub learning_label: String,
    pub known_delta_label: String,
    pub learning_delta_label: String,
    pub left_percent: String,
    pub width_percent: String,
}

/// Precomputed geometry for the stacked vocabulary-growth area chart.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GrowthChart {
    pub has_data: bool,
    pub window_days: i64,
    pub known_total: i64,
    pub learning_total: i64,
    pub known_total_label: String,
    pub learning_total_label: String,
    /// Known words added inside the visible window (used for velocity).
    pub known_delta: i64,
    pub max: i64,
    pub max_label: String,
    pub mid_label: String,
    pub show_known: bool,
    pub show_learning: bool,
    pub learning_area: String,
    pub known_area: String,
    pub learning_line: String,
    pub known_line: String,
    pub points: Vec<GrowthPoint>,
    pub x_ticks: Vec<ChartTick>,
    pub start_label: String,
    pub end_label: String,
}

/// Coverage of one frequently-used frequency band.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverageBand {
    pub threshold: i64,
    pub label: String,
    pub known: i64,
    pub total: i64,
    pub known_label: String,
    pub total_label: String,
    pub percent_label: String,
    pub bar_percent: u8,
}

/// Metrics for the statistics page.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stats {
    pub words_read: i64,
    pub pages_read: i64,
    pub pages_total: i64,
    pub reading_seconds: i64,
    pub term_counts: StatusCounts,
    pub vocabulary: VocabularyBreakdown,
    pub known_base_words: i64,
    pub current_streak: i64,
    pub longest_streak: i64,
    pub active_day_count: i64,
    pub words_per_active_day: Option<i64>,
    pub seconds_per_active_day: Option<i64>,
    pub words_per_minute: Option<i64>,
    pub words_last_7_days: i64,
    pub words_last_30_days: i64,
    pub seconds_last_7_days: i64,
    pub seconds_last_30_days: i64,
    pub minutes_last_7_days: i64,
    pub minutes_last_30_days: i64,
    pub activity_chart_has_data: bool,
    pub activity_max_label: String,
    pub activity_mid_label: String,
    pub activity_x_ticks: Vec<ChartTick>,
    pub daily: Vec<DailyActivity>,
    pub activity_start_label: String,
    pub activity_end_label: String,
    pub heatmap: HeatmapChart,
    pub growth: GrowthChart,
    pub coverage: Vec<CoverageBand>,
}

const ACTIVITY_DAYS: i64 = 30;
const ACTIVITY_MIN_DAYS: i64 = 7;
const HEATMAP_DAYS: i64 = 365;
const HEATMAP_COMPACT_DAYS: i64 = 90;

const CHART_WIDTH: f64 = 600.0;
const CHART_TOP: f64 = 8.0;
const CHART_BOTTOM: f64 = 148.0;

/// Computes the reading statistics. Time windows are relative to `now`.
/// Repository for reading statistics. The free functions below hold the
/// queries; this struct is the uniform entry point used by handlers.
pub struct StatsRepo<'a> {
    conn: &'a rusqlite::Connection,
}

impl<'a> StatsRepo<'a> {
    /// Binds the repository to a borrowed connection (or a transaction).
    pub fn new(conn: &'a rusqlite::Connection) -> Self {
        Self { conn }
    }

    pub fn compute(&self, now: DateTime<Utc>) -> Result<Stats> {
        compute(self.conn, now)
    }

    pub fn compute_with_options(&self, now: DateTime<Utc>, options: StatsOptions) -> Result<Stats> {
        compute_with_options(self.conn, now, options)
    }

    pub fn add_reading_seconds(&self, day: &str, seconds: i64, updated_at: &str) -> Result<()> {
        add_reading_seconds(self.conn, day, seconds, updated_at)
    }
}

pub fn compute(conn: &rusqlite::Connection, now: DateTime<Utc>) -> Result<Stats> {
    compute_with_options(conn, now, StatsOptions::default())
}

pub fn compute_with_options(
    conn: &rusqlite::Connection,
    now: DateTime<Utc>,
    options: StatsOptions,
) -> Result<Stats> {
    let today = now.date_naive();

    let (words_read, pages_read, pages_total) = conn.query_row(
        "SELECT
             COALESCE(SUM(CASE WHEN read_at IS NOT NULL THEN word_count ELSE 0 END), 0),
             COALESCE(SUM(CASE WHEN read_at IS NOT NULL THEN 1 ELSE 0 END), 0),
             COUNT(*)
         FROM pages",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;

    let reading_seconds = scalar_i64(
        conn,
        "SELECT COALESCE(SUM(seconds), 0) FROM reading_time_daily",
    )?;
    let (term_counts, vocabulary) = vocabulary_counts(conn)?;
    let known_base_words = vocabulary.known.base;

    let days = daily_totals(conn, today - Duration::days(HEATMAP_DAYS - 1))?;
    let daily = activity_window(&days, today);
    let words_last_7_days = sum_window(&days, today, 7, |day| day.words);
    let words_last_30_days = sum_window(&days, today, 30, |day| day.words);
    let seconds_last_7_days = sum_window(&days, today, 7, |day| day.seconds);
    let seconds_last_30_days = sum_window(&days, today, 30, |day| day.seconds);

    let active_day_list = active_days(conn)?;
    let active_day_count = active_day_list.len() as i64;
    let (current_streak, longest_streak) = streaks(&active_day_list, today);
    let words_per_active_day = (active_day_count > 0 && words_read > 0)
        .then(|| (words_read + active_day_count / 2) / active_day_count);
    let seconds_per_active_day = (active_day_count > 0 && reading_seconds > 0)
        .then(|| (reading_seconds / active_day_count).max(1));
    let words_per_minute = (reading_seconds > 0 && words_read > 0)
        .then(|| ((words_read as f64) / (reading_seconds as f64 / 60.0)).round() as i64);

    let heatmap_window = heatmap_window_days(active_day_list.first().copied(), today);
    let heatmap = heatmap(&days, today, heatmap_window);
    let growth = growth_chart_for(conn, today, options.growth_range, options.growth_series)?;
    let activity_chart_has_data = daily.iter().any(|day| day.words > 0);
    let activity_max = nice_max(daily.iter().map(|day| day.words).max().unwrap_or(0));
    let activity_dates: Vec<NaiveDate> = daily
        .iter()
        .filter_map(|day| NaiveDate::parse_from_str(&day.day, "%Y-%m-%d").ok())
        .collect();

    Ok(Stats {
        words_read,
        pages_read,
        pages_total,
        reading_seconds,
        term_counts,
        vocabulary,
        known_base_words,
        current_streak,
        longest_streak,
        active_day_count,
        words_per_active_day,
        seconds_per_active_day,
        words_per_minute,
        words_last_7_days,
        words_last_30_days,
        seconds_last_7_days,
        seconds_last_30_days,
        minutes_last_7_days: rounded_minutes(seconds_last_7_days),
        minutes_last_30_days: rounded_minutes(seconds_last_30_days),
        activity_chart_has_data,
        activity_max_label: if activity_chart_has_data {
            format_count(activity_max)
        } else {
            "0".to_string()
        },
        activity_mid_label: if activity_chart_has_data {
            format_count(activity_max / 2)
        } else {
            "0".to_string()
        },
        activity_x_ticks: x_ticks(&activity_dates),
        activity_start_label: daily
            .first()
            .map(|day| short_date(&day.day))
            .unwrap_or_default(),
        activity_end_label: daily
            .last()
            .map(|day| short_date(&day.day))
            .unwrap_or_default(),
        heatmap,
        growth,
        coverage: coverage(conn)?,
        daily,
    })
}

/// Adds active reading seconds to the given UTC day.
pub fn add_reading_seconds(
    conn: &rusqlite::Connection,
    day: &str,
    seconds: i64,
    updated_at: &str,
) -> Result<()> {
    conn.execute(
        "INSERT INTO reading_time_daily (day, seconds, updated_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(day) DO UPDATE SET
             seconds = seconds + excluded.seconds,
             updated_at = excluded.updated_at",
        params![day, seconds, updated_at],
    )?;
    Ok(())
}

fn scalar_i64(conn: &rusqlite::Connection, sql: &str) -> Result<i64> {
    Ok(conn.query_row(sql, [], |row| row.get(0))?)
}

/// Counts vocabulary grouped by status and by base word/form.
fn vocabulary_counts(conn: &rusqlite::Connection) -> Result<(StatusCounts, VocabularyBreakdown)> {
    let mut counts = StatusCounts::default();
    let mut vocabulary = VocabularyBreakdown::default();
    let mut stmt = conn.prepare(
        "SELECT status, parent_id IS NULL AS is_base, COUNT(*)
           FROM terms
          GROUP BY status, is_base",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i32>(0)?,
            row.get::<_, i64>(1)? != 0,
            row.get::<_, i64>(2)?,
        ))
    })?;
    for row in rows {
        let (status, is_base, count) = row?;
        let Some(status) = Status::from_i32(status) else {
            continue;
        };
        let split = match status {
            Status::Unknown => &mut vocabulary.unknown,
            Status::Learning => &mut vocabulary.learning,
            Status::Known => &mut vocabulary.known,
            Status::Ignored => &mut vocabulary.ignored,
        };
        if is_base {
            split.base += count;
        } else {
            split.forms += count;
        }
        match status {
            Status::Unknown => counts.unknown += count,
            Status::Learning => counts.learning += count,
            Status::Known => counts.known += count,
            Status::Ignored => counts.ignored += count,
        }
    }
    Ok((counts, vocabulary))
}

/// Loads daily words/pages and reading time for the heatmap window.
fn daily_totals(
    conn: &rusqlite::Connection,
    start: NaiveDate,
) -> Result<BTreeMap<NaiveDate, DayTotals>> {
    let mut days = BTreeMap::new();
    let start_iso = format!("{start}T00:00:00Z");

    let mut pages = conn.prepare(
        "SELECT substr(read_at, 1, 10), SUM(word_count), COUNT(*)
         FROM pages
         WHERE read_at IS NOT NULL AND read_at >= ?1
         GROUP BY 1",
    )?;
    let rows = pages.query_map([start_iso], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
        ))
    })?;
    for row in rows {
        let (day, words, pages) = row?;
        if let Ok(date) = NaiveDate::parse_from_str(&day, "%Y-%m-%d") {
            let entry: &mut DayTotals = days.entry(date).or_default();
            entry.words = words;
            entry.pages = pages;
        }
    }

    let mut time = conn.prepare(
        "SELECT day, seconds FROM reading_time_daily
         WHERE day >= ?1 AND seconds > 0",
    )?;
    let rows = time.query_map([start.to_string()], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    for row in rows {
        let (day, seconds) = row?;
        if let Ok(date) = NaiveDate::parse_from_str(&day, "%Y-%m-%d") {
            days.entry(date).or_default().seconds = seconds;
        }
    }

    Ok(days)
}

/// Builds the daily words-read window, oldest first. For new users the
/// window starts near the first active day (with a 7-day minimum) so the
/// left half of the chart is not a row of empty days.
fn activity_window(days: &BTreeMap<NaiveDate, DayTotals>, today: NaiveDate) -> Vec<DailyActivity> {
    let full_start = today - Duration::days(ACTIVITY_DAYS - 1);
    let first_active = (0..ACTIVITY_DAYS)
        .map(|offset| full_start + Duration::days(offset))
        .find(|date| {
            days.get(date)
                .is_some_and(|totals| totals.words > 0 || totals.seconds > 0)
        });
    let start = match first_active {
        Some(first) => first.min(today - Duration::days(ACTIVITY_MIN_DAYS - 1)),
        None => full_start,
    };
    let day_count = (today - start).num_days() + 1;
    let mut rows = Vec::with_capacity(day_count as usize);
    for offset in 0..day_count {
        let date = start + Duration::days(offset);
        let totals = days.get(&date).copied().unwrap_or_default();
        rows.push(DailyActivity {
            day: date.to_string(),
            words: totals.words,
            pages: totals.pages,
            seconds: totals.seconds,
            minutes: rounded_minutes(totals.seconds),
            words_percent: 0,
        });
    }

    let ceiling = nice_max(rows.iter().map(|day| day.words).max().unwrap_or(0));
    for day in &mut rows {
        day.words_percent = percent_of(day.words, ceiling);
    }
    rows
}

fn sum_window(
    days: &BTreeMap<NaiveDate, DayTotals>,
    today: NaiveDate,
    days_in_window: i64,
    value: impl Fn(&DayTotals) -> i64,
) -> i64 {
    let start = today - Duration::days(days_in_window - 1);
    days.range(start..=today)
        .map(|(_, totals)| value(totals))
        .sum()
}

/// Uses the compact 90-day heatmap until the user has activity older than
/// that window; established users get the full year.
fn heatmap_window_days(earliest_activity: Option<NaiveDate>, today: NaiveDate) -> i64 {
    let cutoff = today - Duration::days(HEATMAP_COMPACT_DAYS - 1);
    match earliest_activity {
        Some(first) if first < cutoff => HEATMAP_DAYS,
        _ => HEATMAP_COMPACT_DAYS,
    }
}

/// Builds a Monday-first GitHub-style heatmap for the chosen window.
fn heatmap(
    days: &BTreeMap<NaiveDate, DayTotals>,
    today: NaiveDate,
    window_days: i64,
) -> HeatmapChart {
    let first = today - Duration::days(window_days - 1);
    let start = first - Duration::days(i64::from(first.weekday().num_days_from_monday()));
    let max_score = days
        .range(first..=today)
        .map(|(_, day)| activity_score(day))
        .max()
        .unwrap_or(0);

    let mut weeks = Vec::new();
    let mut week_start = start;
    while week_start <= today {
        let mut week = HeatmapWeek {
            days: Vec::with_capacity(7),
        };
        for offset in 0..7 {
            let date = week_start + Duration::days(offset);
            if date < first || date > today {
                week.days.push(HeatmapDay {
                    day: date.to_string(),
                    words: 0,
                    minutes: 0,
                    level: 0,
                    in_range: false,
                });
                continue;
            }
            let totals = days.get(&date).copied().unwrap_or_default();
            let score = activity_score(&totals);
            let level = if score == 0 || max_score == 0 {
                0
            } else {
                ((score as f64 / max_score as f64) * 4.0).ceil() as u8
            };
            week.days.push(HeatmapDay {
                day: date.to_string(),
                words: totals.words,
                minutes: rounded_minutes(totals.seconds),
                level: level.clamp(0, 4),
                in_range: true,
            });
        }
        weeks.push(week);
        week_start += Duration::days(7);
    }

    let week_count = weeks.len();
    let mut months: Vec<HeatmapMonth> = Vec::new();
    let mut current: Option<(u32, i32, usize)> = None;
    for (column, week) in weeks.iter().enumerate() {
        let Some(day) = week.days.iter().find(|day| day.in_range) else {
            continue;
        };
        let Ok(date) = NaiveDate::parse_from_str(&day.day, "%Y-%m-%d") else {
            continue;
        };
        let (month, year) = (date.month(), date.year());
        match current {
            Some((cur_month, cur_year, _)) if cur_month == month && cur_year == year => {}
            Some((cur_month, cur_year, start_column)) => {
                months.push(HeatmapMonth {
                    month: cur_month,
                    year: cur_year,
                    label: String::new(),
                    column_start: start_column + 1,
                    column_span: column - start_column,
                });
                current = Some((month, year, column));
            }
            None => current = Some((month, year, column)),
        }
    }
    if let Some((month, year, start_column)) = current {
        months.push(HeatmapMonth {
            month,
            year,
            label: String::new(),
            column_start: start_column + 1,
            column_span: week_count - start_column,
        });
    }

    HeatmapChart {
        weeks,
        months,
        week_count,
        window_days,
        start_label: first.to_string(),
        end_label: today.to_string(),
    }
}

/// One reading minute roughly equals 150 read words for heatmap intensity.
fn activity_score(day: &DayTotals) -> i64 {
    day.words + rounded_minutes(day.seconds) * 150
}

/// Picks a clean top value for a 0 / half / max axis. For example 2,713
/// becomes 3,000 with a midpoint of 1,500.
fn nice_max(value: i64) -> i64 {
    let target_half = value.max(1) as f64 / 2.0;
    let exponent = target_half.log10().floor();
    let magnitude = 10_f64.powf(exponent);
    let normalized = target_half / magnitude;
    let factor = if normalized <= 1.0 {
        1.0
    } else if normalized <= 1.5 {
        1.5
    } else if normalized <= 2.0 {
        2.0
    } else if normalized <= 2.5 {
        2.5
    } else if normalized <= 3.0 {
        3.0
    } else if normalized <= 4.0 {
        4.0
    } else if normalized <= 5.0 {
        5.0
    } else if normalized <= 7.5 {
        7.5
    } else {
        10.0
    };
    let half = ((factor * magnitude).ceil() as i64).max(1);
    let ceiling = half * 2;
    if ceiling < value {
        ceiling + 2
    } else {
        ceiling
    }
}

/// Generates evenly spaced date labels (at most five, at least two for
/// multi-day ranges) with their percent position from the left edge.
fn x_ticks(dates: &[NaiveDate]) -> Vec<ChartTick> {
    let count = dates.len();
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        return vec![ChartTick {
            label: dates[0].format("%m-%d").to_string(),
            percent: "0.0".to_string(),
        }];
    }
    let tick_count = if count <= 4 {
        count
    } else if count <= 8 {
        4
    } else {
        5
    };
    let mut ticks = Vec::with_capacity(tick_count);
    let mut last_index = usize::MAX;
    for step in 0..tick_count {
        let index = ((count - 1) as f64 * step as f64 / (tick_count - 1) as f64).round() as usize;
        if index == last_index {
            continue;
        }
        last_index = index;
        let percent = index as f64 / (count - 1) as f64 * 100.0;
        ticks.push(ChartTick {
            label: dates[index].format("%m-%d").to_string(),
            percent: format!("{percent:.1}"),
        });
    }
    ticks
}

/// Builds the default 90-day cumulative known/learning chart from `updated_at`.
#[cfg(test)]
fn growth_chart(conn: &rusqlite::Connection, today: NaiveDate) -> Result<GrowthChart> {
    growth_chart_for(conn, today, GrowthRange::Days90, GrowthSeries::Both)
}

/// Builds the cumulative known/learning chart for the selected range/series.
fn growth_chart_for(
    conn: &rusqlite::Connection,
    today: NaiveDate,
    range: GrowthRange,
    series: GrowthSeries,
) -> Result<GrowthChart> {
    let mut events: BTreeMap<NaiveDate, (i64, i64)> = BTreeMap::new();
    let mut stmt = conn.prepare(
        "SELECT substr(updated_at, 1, 10), status, COUNT(*)
         FROM terms
         WHERE status IN (1, 2) AND parent_id IS NULL
         GROUP BY 1, 2",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i32>(1)?,
            row.get::<_, i64>(2)?,
        ))
    })?;
    for row in rows {
        let (day, status, count) = row?;
        let Ok(date) = NaiveDate::parse_from_str(&day, "%Y-%m-%d") else {
            continue;
        };
        let entry = events.entry(date).or_default();
        if status == Status::Known.as_i32() {
            entry.1 += count;
        } else {
            entry.0 += count;
        }
    }

    // Start at the first day with a known/learning change instead of padding
    // the left side with empty days. Fixed ranges never go older than their
    // window; at least two points keep the area chart drawable.
    let start = match range.window_days() {
        Some(window_days) => {
            let fallback = today - Duration::days(window_days - 1);
            match events.keys().next().copied() {
                Some(first) if first <= today => first.max(fallback),
                _ => fallback,
            }
        }
        None => match events.keys().next().copied() {
            Some(first) => first.min(today),
            None => today,
        },
    };
    let start = if start >= today {
        today - Duration::days(1)
    } else {
        start
    };
    let days = (today - start).num_days() + 1;

    let mut learning = events
        .range(..start)
        .map(|(_, (learning, _))| *learning)
        .sum::<i64>();
    let mut known = events
        .range(..start)
        .map(|(_, (_, known))| *known)
        .sum::<i64>();
    let known_delta = events
        .range(start..=today)
        .map(|(_, (_, known))| *known)
        .sum::<i64>();

    let mut points = Vec::with_capacity(days as usize);
    let mut growth_points = Vec::with_capacity(days as usize);
    let mut dates = Vec::with_capacity(days as usize);
    let width_percent = 100.0 / days as f64;
    for offset in 0..days {
        let date = start + Duration::days(offset);
        let (day_learning, day_known) = events.get(&date).copied().unwrap_or_default();
        learning += day_learning;
        known += day_known;
        let x = CHART_WIDTH * offset as f64 / (days - 1) as f64;
        points.push((x, learning, known));
        dates.push(date);
        growth_points.push(GrowthPoint {
            day: date.to_string(),
            known_label: format_count(known),
            learning_label: format_count(learning),
            known_delta_label: format_count(day_known),
            learning_delta_label: format_count(day_learning),
            left_percent: format!("{:.3}", offset as f64 * width_percent),
            width_percent: format!("{:.3}", width_percent),
        });
    }

    let (known_total, learning_total) = points
        .last()
        .map(|(_, learning, known)| (*known, *learning))
        .unwrap_or((0, 0));
    let show_known = matches!(series, GrowthSeries::Both | GrowthSeries::Known);
    let show_learning = matches!(series, GrowthSeries::Both | GrowthSeries::Learning);
    let visible_max = match series {
        GrowthSeries::Both => known_total + learning_total,
        GrowthSeries::Known => known_total,
        GrowthSeries::Learning => learning_total,
    };
    let max = nice_max(visible_max);
    let scale = max.max(1) as f64;
    let y = |value: i64| CHART_BOTTOM - (value as f64 / scale) * (CHART_BOTTOM - CHART_TOP);

    let mut learning_area = vec![format!("0.0,{CHART_BOTTOM}")];
    let mut known_area = Vec::with_capacity(points.len() * 2);
    let mut learning_line = String::new();
    let mut known_line = String::new();
    for (x, learning, known) in &points {
        if show_learning {
            let learning_y = y(*learning);
            learning_area.push(format!("{x:.1},{learning_y:.1}"));
            if learning_line.is_empty() {
                learning_line.push_str(&format!("M {x:.1},{learning_y:.1}"));
            } else {
                learning_line.push_str(&format!(" L {x:.1},{learning_y:.1}"));
            }
        }
        if show_known {
            let top_value = if show_learning {
                *learning + *known
            } else {
                *known
            };
            let top_y = y(top_value);
            known_area.push(format!("{x:.1},{top_y:.1}"));
            if known_line.is_empty() {
                known_line.push_str(&format!("M {x:.1},{top_y:.1}"));
            } else {
                known_line.push_str(&format!(" L {x:.1},{top_y:.1}"));
            }
        }
    }
    if show_learning {
        learning_area.push(format!("{CHART_WIDTH},{CHART_BOTTOM}"));
    }
    if show_known {
        for (x, learning, _) in points.iter().rev() {
            let bottom_value = if show_learning { *learning } else { 0 };
            known_area.push(format!("{x:.1},{:.1}", y(bottom_value)));
        }
    }

    Ok(GrowthChart {
        has_data: known_total + learning_total > 0,
        window_days: days,
        known_total,
        learning_total,
        known_total_label: format_count(known_total),
        learning_total_label: format_count(learning_total),
        known_delta,
        max,
        max_label: format_count(max),
        mid_label: format_count(max / 2),
        show_known,
        show_learning,
        learning_area: learning_area.join(" "),
        known_area: known_area.join(" "),
        learning_line,
        known_line,
        points: growth_points,
        x_ticks: x_ticks(&dates),
        start_label: start.to_string(),
        end_label: today.to_string(),
    })
}

/// Counts known base words in the standard frequency bands.
fn coverage(conn: &rusqlite::Connection) -> Result<Vec<CoverageBand>> {
    let thresholds = [
        (1_000, "1k"),
        (2_000, "2k"),
        (5_000, "5k"),
        (10_000, "10k"),
        (20_000, "20k"),
    ];
    let counts: [i64; 5] = conn.query_row(
        "SELECT COUNT(CASE WHEN frequency_rank <= ?1 THEN 1 END),
                COUNT(CASE WHEN frequency_rank <= ?2 THEN 1 END),
                COUNT(CASE WHEN frequency_rank <= ?3 THEN 1 END),
                COUNT(CASE WHEN frequency_rank <= ?4 THEN 1 END),
                COUNT(CASE WHEN frequency_rank <= ?5 THEN 1 END)
         FROM terms
         WHERE status = 2 AND parent_id IS NULL AND frequency_rank IS NOT NULL",
        params![1_000, 2_000, 5_000, 10_000, 20_000],
        |row| Ok([row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?]),
    )?;

    Ok(thresholds
        .into_iter()
        .zip(counts)
        .map(|((threshold, label), known)| {
            let percent = known as f64 / threshold as f64 * 100.0;
            CoverageBand {
                threshold,
                label: label.to_string(),
                known,
                total: threshold,
                known_label: format_count(known),
                total_label: format_count(threshold),
                percent_label: format!("{percent:.1}%"),
                bar_percent: percent.round().clamp(0.0, 100.0) as u8,
            }
        })
        .collect())
}

/// Returns all days with a read page or recorded reading time.
fn active_days(conn: &rusqlite::Connection) -> Result<Vec<NaiveDate>> {
    let mut stmt = conn.prepare(
        "SELECT day FROM (
             SELECT DISTINCT substr(read_at, 1, 10) AS day
             FROM pages WHERE read_at IS NOT NULL
             UNION
             SELECT day FROM reading_time_daily WHERE seconds > 0
         )
         ORDER BY day",
    )?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    Ok(rows
        .filter_map(|row| row.ok())
        .filter_map(|day| NaiveDate::parse_from_str(&day, "%Y-%m-%d").ok())
        .collect())
}

/// Returns the current and longest reading streak in days.
fn streaks(days: &[NaiveDate], today: NaiveDate) -> (i64, i64) {
    let active: HashSet<NaiveDate> = days.iter().copied().collect();

    let mut current = 0;
    let mut cursor = if active.contains(&today) {
        today
    } else if active.contains(&(today - Duration::days(1))) {
        today - Duration::days(1)
    } else {
        today
    };
    while active.contains(&cursor) {
        current += 1;
        cursor -= Duration::days(1);
    }

    let mut longest = 0;
    let mut run = 0;
    let mut previous: Option<NaiveDate> = None;
    for day in days {
        run = match previous {
            Some(previous) if *day == previous + Duration::days(1) => run + 1,
            _ => 1,
        };
        longest = longest.max(run);
        previous = Some(*day);
    }

    (current, longest)
}

fn percent_of(value: i64, max: i64) -> u8 {
    if max <= 0 || value <= 0 {
        0
    } else {
        ((value as f64 / max as f64) * 100.0).round() as u8
    }
}

fn rounded_minutes(seconds: i64) -> i64 {
    if seconds <= 0 {
        0
    } else {
        (seconds + 30) / 60
    }
}

fn short_date(day: &str) -> String {
    day.get(5..).unwrap_or(day).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    #[test]
    fn computes_counts_and_time_windows() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        {
            use crate::repo::TermRepo;
            let repo = TermRepo::new(&conn);
            for word in ["Haus", "Baum", "Katze", "Hund"] {
                repo.upsert_seed(word, "", "", None, Status::Unknown, &[])
                    .unwrap();
            }
        }
        crate::services::import_text(&mut conn, "T", "Haus Baum. Katze Hund.", 2).unwrap();
        let now = chrono::Utc::now();
        let recent =
            (now - chrono::Duration::days(2)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let old =
            (now - chrono::Duration::days(40)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        conn.execute("UPDATE pages SET read_at=?1 WHERE page_number=1", [&recent])
            .unwrap();
        conn.execute("UPDATE pages SET read_at=?1 WHERE page_number=2", [&old])
            .unwrap();
        let s = compute(&conn, now).unwrap();
        assert_eq!(s.pages_read, 2);
        assert_eq!(s.pages_total, 2);
        assert_eq!(s.words_read, 4);
        assert_eq!(s.words_last_7_days, 2);
        assert_eq!(s.words_last_30_days, 2);
        assert_eq!(s.term_counts.unknown, 4);
    }

    #[test]
    fn counts_terms_by_status() {
        use crate::repo::TermRepo;

        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        for (text, status) in [
            ("eins", Status::Unknown),
            ("zwei", Status::Learning),
            ("drei", Status::Known),
            ("vier", Status::Ignored),
            ("fünf", Status::Known),
        ] {
            repo.upsert_seed(text, "", "", None, status, &[]).unwrap();
        }

        let s = compute(&conn, chrono::Utc::now()).unwrap();
        assert_eq!(
            s.term_counts,
            StatusCounts {
                unknown: 1,
                learning: 1,
                known: 2,
                ignored: 1,
            }
        );
        assert_eq!(s.known_base_words, 2);
        assert_eq!(s.vocabulary.known.base, 2);
        assert_eq!(s.vocabulary.known.forms, 0);
        assert_eq!(s.vocabulary.total(), 5);
    }

    #[test]
    fn vocabulary_counts_split_base_words_and_forms() {
        use crate::models::ParentSource;
        use crate::repo::TermRepo;

        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "", "", None, Status::Known, &[])
            .unwrap();
        repo.upsert_seed("Häuser", "", "", None, Status::Known, &[])
            .unwrap();
        let haus = repo.find_by_lc("haus").unwrap().unwrap().id;
        let haeuser = repo.find_by_lc("häuser").unwrap().unwrap().id;
        repo.set_parent(haeuser, haus, ParentSource::Manual)
            .unwrap();
        repo.upsert_seed("Baum", "", "", None, Status::Unknown, &[])
            .unwrap();

        let s = compute(&conn, chrono::Utc::now()).unwrap();
        assert_eq!(s.vocabulary.known.base, 1);
        assert_eq!(s.vocabulary.known.forms, 1);
        assert_eq!(s.vocabulary.known.total(), 2);
        assert_eq!(s.vocabulary.unknown.base, 1);
        assert_eq!(s.vocabulary.total(), 3);
        assert_eq!(s.term_counts.known, 2);
    }

    #[test]
    fn formats_counts_with_thousands_separators() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(408), "408");
        assert_eq!(format_count(2_265), "2,265");
        assert_eq!(format_count(54_096), "54,096");
        assert_eq!(format_count(-12_345), "-12,345");
    }

    #[test]
    fn empty_database_yields_zeroes() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let s = compute(&conn, chrono::Utc::now()).unwrap();
        assert_eq!(s.words_read, 0);
        assert_eq!(s.reading_seconds, 0);
        assert_eq!(s.current_streak, 0);
        assert_eq!(s.term_counts, StatusCounts::default());
        assert_eq!(s.coverage.len(), 5);
        assert!(s.coverage.iter().all(|band| band.known == 0));
        assert!(!s.growth.has_data);
    }

    #[test]
    fn reading_time_accumulates_per_day() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        add_reading_seconds(&conn, "2026-12-07", 90, "2026-12-07T10:00:00Z").unwrap();
        add_reading_seconds(&conn, "2026-12-07", 30, "2026-12-07T10:01:00Z").unwrap();
        let s = compute(
            &conn,
            DateTime::parse_from_rfc3339("2026-12-07T12:00:00Z")
                .unwrap()
                .with_timezone(&Utc),
        )
        .unwrap();
        assert_eq!(s.reading_seconds, 120);
        assert_eq!(s.seconds_last_7_days, 120);
        assert_eq!(s.current_streak, 1);
        assert_eq!(s.daily.last().unwrap().seconds, 120);
    }

    #[test]
    fn streaks_include_yesterday_and_count_consecutive_days() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        let days = vec![today - Duration::days(2), today - Duration::days(1), today];
        assert_eq!(streaks(&days, today), (3, 3));

        let yesterday = vec![today - Duration::days(2), today - Duration::days(1)];
        assert_eq!(streaks(&yesterday, today), (2, 2));

        let older = vec![today - Duration::days(10), today - Duration::days(9)];
        assert_eq!(streaks(&older, today), (0, 2));
    }

    #[test]
    fn coverage_counts_known_base_words_by_rank() {
        use crate::repo::TermRepo;

        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        for (word, rank, status) in [
            ("eins", 10, Status::Known),
            ("zwei", 500, Status::Known),
            ("drei", 1_500, Status::Known),
            ("vier", 2_500, Status::Unknown),
        ] {
            repo.upsert_seed(word, "", "", Some(rank), status, &[])
                .unwrap();
        }
        let coverage = coverage(&conn).unwrap();
        assert_eq!(coverage.len(), 5);
        assert_eq!(coverage[0].known, 2);
        assert_eq!(coverage[1].known, 3);
        assert_eq!(coverage[2].known, 3);
        assert_eq!(coverage[0].percent_label, "0.2%");
        assert_eq!(coverage[0].threshold, 1_000);
        assert_eq!(
            coverage.iter().map(|band| band.label.as_str()).collect::<Vec<_>>(),
            ["1k", "2k", "5k", "10k", "20k"]
        );
    }

    #[test]
    fn growth_chart_uses_current_status_dates() {
        use crate::repo::TermRepo;

        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "", "", None, Status::Known, &[])
            .unwrap();
        repo.upsert_seed("Baum", "", "", None, Status::Learning, &[])
            .unwrap();
        conn.execute("UPDATE terms SET updated_at = '2026-12-01T12:00:00Z'", [])
            .unwrap();

        let chart = growth_chart(&conn, NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()).unwrap();
        assert!(chart.has_data);
        assert_eq!(chart.window_days, 7);
        assert_eq!(chart.start_label, "2026-12-01");
        assert_eq!(chart.known_total, 1);
        assert_eq!(chart.learning_total, 1);
        assert_eq!(chart.known_total_label, "1");
        assert_eq!(chart.max_label, "2");
        assert_eq!(chart.mid_label, "1");
        assert!(chart.known_area.contains(','), "{}", chart.known_area);
    }

    #[test]
    fn nice_max_rounds_to_clean_ticks() {
        assert_eq!(nice_max(0), 2);
        assert_eq!(nice_max(1), 2);
        assert_eq!(nice_max(2), 2);
        assert_eq!(nice_max(89), 100);
        assert_eq!(nice_max(1_000), 1_000);
        assert_eq!(nice_max(2_713), 3_000);
        assert_eq!(nice_max(2_624), 3_000);
    }

    #[test]
    fn x_ticks_span_start_to_end_with_percent_positions() {
        let start = NaiveDate::from_ymd_opt(2026, 11, 19).unwrap();
        let dates: Vec<NaiveDate> = (0..30)
            .map(|offset| start + Duration::days(offset))
            .collect();
        let ticks = x_ticks(&dates);
        assert_eq!(ticks.len(), 5);
        assert_eq!(ticks.first().unwrap().label, "11-19");
        assert_eq!(ticks.first().unwrap().percent, "0.0");
        assert_eq!(ticks.last().unwrap().label, "12-18");
        assert_eq!(ticks.last().unwrap().percent, "100.0");
        for pair in ticks.windows(2) {
            let left: f64 = pair[0].percent.parse().unwrap();
            let right: f64 = pair[1].percent.parse().unwrap();
            assert!(right > left, "ticks must advance left to right");
        }
    }

    #[test]
    fn heatmap_window_is_compact_for_new_users_and_has_month_labels() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        assert_eq!(heatmap_window_days(None, today), 90);
        assert_eq!(
            heatmap_window_days(Some(today - Duration::days(89)), today),
            90
        );
        assert_eq!(
            heatmap_window_days(Some(today - Duration::days(90)), today),
            365
        );

        let days = BTreeMap::new();
        let chart = heatmap(&days, today, 90);
        assert_eq!(chart.window_days, 90);
        assert_eq!(chart.start_label, (today - Duration::days(89)).to_string());
        assert_eq!(chart.end_label, today.to_string());
        let month_span: usize = chart.months.iter().map(|month| month.column_span).sum();
        assert_eq!(month_span, chart.week_count);
        assert_eq!(chart.months.first().unwrap().column_start, 1);
        // The first cell before the actual range start is blank, not in-range.
        let first_in_range = chart
            .weeks
            .iter()
            .flat_map(|week| week.days.iter())
            .find(|day| day.in_range)
            .unwrap();
        assert_eq!(first_in_range.day, chart.start_label);
    }

    #[test]
    fn activity_window_starts_near_the_first_active_day() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        let mut days = BTreeMap::new();
        days.insert(
            today - Duration::days(2),
            DayTotals {
                words: 120,
                pages: 1,
                seconds: 60,
            },
        );
        let rows = activity_window(&days, today);
        assert_eq!(rows.len(), 7);
        assert_eq!(
            rows.first().unwrap().day,
            (today - Duration::days(6)).to_string()
        );
        assert_eq!(rows.last().unwrap().day, today.to_string());

        let older = today - Duration::days(20);
        let mut days = BTreeMap::new();
        days.insert(
            older,
            DayTotals {
                words: 50,
                ..Default::default()
            },
        );
        let rows = activity_window(&days, today);
        assert_eq!(rows.len(), 21);
        assert_eq!(rows.first().unwrap().day, older.to_string());

        let empty = activity_window(&BTreeMap::new(), today);
        assert_eq!(empty.len(), 30);
    }

    #[test]
    fn growth_chart_supports_timeframes_and_series_isolation() {
        use crate::repo::TermRepo;

        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        for index in 0..80 {
            repo.upsert_seed(&format!("known{index}"), "", "", None, Status::Known, &[])
                .unwrap();
        }
        for index in 0..2 {
            repo.upsert_seed(
                &format!("learning{index}"),
                "",
                "",
                None,
                Status::Learning,
                &[],
            )
            .unwrap();
        }
        conn.execute(
            "UPDATE terms SET updated_at = '2026-10-01T12:00:00Z' WHERE status = 2",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE terms SET updated_at = '2026-12-18T12:00:00Z' WHERE status = 1",
            [],
        )
        .unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();

        let both = growth_chart_for(&conn, today, GrowthRange::Days90, GrowthSeries::Both).unwrap();
        assert!(both.show_known && both.show_learning);
        assert_eq!(both.max_label, "100");
        assert_eq!(both.max, nice_max(82));

        let learning =
            growth_chart_for(&conn, today, GrowthRange::Days90, GrowthSeries::Learning).unwrap();
        assert!(!learning.show_known && learning.show_learning);
        assert_eq!(learning.learning_total, 2);
        assert_eq!(learning.max_label, "2");
        assert!(learning.known_area.is_empty());
        assert!(!learning.learning_area.is_empty());
        assert_eq!(learning.known_total, 80);

        // A 7-day window only counts the learning rows added today, while the
        // cumulative known total before the window is still carried forward.
        let week = growth_chart_for(&conn, today, GrowthRange::Days7, GrowthSeries::Both).unwrap();
        assert_eq!(week.window_days, 7);
        assert_eq!(week.known_total, 80);
        assert_eq!(week.known_delta, 0);
        assert_eq!(week.start_label, (today - Duration::days(6)).to_string());

        let all = growth_chart_for(&conn, today, GrowthRange::All, GrowthSeries::Both).unwrap();
        assert_eq!(all.start_label, "2026-10-01");
    }

    #[test]
    fn derived_metrics_use_active_days_and_reading_time() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        crate::services::import_text(&mut conn, "T", "Haus Baum. Katze Hund.", 2).unwrap();
        let now = DateTime::parse_from_rfc3339("2026-12-07T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let stamp = "2026-12-07T10:00:00Z";
        conn.execute("UPDATE pages SET read_at = ?1", [stamp])
            .unwrap();
        add_reading_seconds(&conn, "2026-12-07", 120, stamp).unwrap();
        let s = compute(&conn, now).unwrap();
        assert_eq!(s.pages_read, 2);
        assert_eq!(s.words_read, 4);
        assert_eq!(s.active_day_count, 1);
        assert_eq!(s.words_per_active_day, Some(4));
        assert_eq!(s.seconds_per_active_day, Some(120));
        assert_eq!(s.words_per_minute, Some(2));
        assert!(s.activity_chart_has_data);
        assert!(s.daily.len() <= 30);
        assert!(s.daily.iter().any(|day| day.words == 4));
        assert!(s.daily.last().unwrap().words_percent > 0);
    }
}
