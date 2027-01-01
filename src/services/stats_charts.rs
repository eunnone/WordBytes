//! Pure chart and calendar builders for the statistics page: activity
//! windows, the reading heatmap, growth-chart ticks, and streaks.
//!
//! Everything here is deterministic date/number math over already-loaded
//! aggregates — no database access (that stays in `repo::stats`).

use std::collections::{BTreeMap, HashSet};

use chrono::{Datelike, Duration, NaiveDate};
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

pub(crate) const HEATMAP_DAYS: i64 = 365;
pub(crate) const ACTIVITY_DAYS: i64 = 30;

pub(crate) const ACTIVITY_MIN_DAYS: i64 = 7;

pub(crate) const HEATMAP_COMPACT_DAYS: i64 = 90;

pub(crate) const CHART_WIDTH: f64 = 600.0;

pub(crate) const CHART_TOP: f64 = 8.0;

pub(crate) const CHART_BOTTOM: f64 = 148.0;

/// Words, pages, and reading time for one day.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct DayTotals {
    pub(crate) words: i64,
    pub(crate) pages: i64,
    pub(crate) seconds: i64,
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

/// Builds the daily words-read window, oldest first. For new users the
/// window starts near the first active day (with a 7-day minimum) so the
/// left half of the chart is not a row of empty days.
pub(crate) fn activity_window(days: &BTreeMap<NaiveDate, DayTotals>, today: NaiveDate) -> Vec<DailyActivity> {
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

pub(crate) fn sum_window(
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
pub(crate) fn heatmap_window_days(earliest_activity: Option<NaiveDate>, today: NaiveDate) -> i64 {
    let cutoff = today - Duration::days(HEATMAP_COMPACT_DAYS - 1);
    match earliest_activity {
        Some(first) if first < cutoff => HEATMAP_DAYS,
        _ => HEATMAP_COMPACT_DAYS,
    }
}

/// Builds a Monday-first GitHub-style heatmap for the chosen window.
pub(crate) fn heatmap(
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
pub(crate) fn nice_max(value: i64) -> i64 {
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
pub(crate) fn x_ticks(dates: &[NaiveDate]) -> Vec<ChartTick> {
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

/// Returns the current and longest reading streak in days.
pub(crate) fn streaks(days: &[NaiveDate], today: NaiveDate) -> (i64, i64) {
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

pub(crate) fn percent_of(value: i64, max: i64) -> u8 {
    if max <= 0 || value <= 0 {
        0
    } else {
        ((value as f64 / max as f64) * 100.0).round() as u8
    }
}

pub(crate) fn rounded_minutes(seconds: i64) -> i64 {
    if seconds <= 0 {
        0
    } else {
        (seconds + 30) / 60
    }
}

pub(crate) fn short_date(day: &str) -> String {
    day.get(5..).unwrap_or(day).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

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
}
