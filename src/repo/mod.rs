//! Database access layer.

pub mod difficulty;
pub mod history;
pub mod lemmas;
pub mod settings;
pub mod stats;
pub mod terms;
pub mod texts;

pub use difficulty::{DifficultyRepo, TextDifficulty};
pub use history::{HistoryEntry, HistoryRepo};
pub use lemmas::{LemmaIndexEntry, LemmaRepo, TextEntityEntry};
pub use settings::SettingsRepo;
pub use stats::{
    CoverageBand, DailyActivity, GrowthChart, HeatmapDay, HeatmapWeek, Stats, StatsRepo,
    StatusCounts,
};
pub use terms::{TermRepo, UpsertOutcome};
pub use texts::{Page, TextRecord, TextRepo, TextSummary, TextWordStats, TokenCountRow};

/// Escapes LIKE wildcard characters so search text is matched literally.
pub(crate) fn escape_like(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        if matches!(character, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}
