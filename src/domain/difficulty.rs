//! Pure lexical-difficulty math: CEFR half-levels derived from frequency
//! ranks, weighted percentiles over rank hits, and base-word rank
//! resolution. No database, IO, or presentation concerns live here;
//! labels and CSS classes for levels are rendered by the web layer.

use std::collections::{BTreeMap, HashMap};

/// Twelve half CEFR levels for the lexical difficulty of a text.
///
/// The levels are a guideline, not an official CEFR classification. They are
/// derived from the 90th percentile of frequency ranks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DifficultyLevel {
    A1Low,
    A1High,
    A2Low,
    A2High,
    B1Low,
    B1High,
    B2Low,
    B2High,
    C1Low,
    C1High,
    C2Low,
    C2High,
}

impl DifficultyLevel {
    /// Maps a p90 rank to a half CEFR level.
    pub fn from_rank(rank: i64) -> Self {
        if rank <= 250 {
            DifficultyLevel::A1Low
        } else if rank <= 500 {
            DifficultyLevel::A1High
        } else if rank <= 750 {
            DifficultyLevel::A2Low
        } else if rank <= 1_000 {
            DifficultyLevel::A2High
        } else if rank <= 1_500 {
            DifficultyLevel::B1Low
        } else if rank <= 2_000 {
            DifficultyLevel::B1High
        } else if rank <= 3_000 {
            DifficultyLevel::B2Low
        } else if rank <= 4_000 {
            DifficultyLevel::B2High
        } else if rank <= 6_000 {
            DifficultyLevel::C1Low
        } else if rank <= 8_000 {
            DifficultyLevel::C1High
        } else if rank <= 12_000 {
            DifficultyLevel::C2Low
        } else {
            DifficultyLevel::C2High
        }
    }
}

/// Maps a frequency rank to a color band: common words are green, rare words
/// move through blue/amber/orange and end in violet.
pub fn frequency_rank_class(rank: i64) -> &'static str {
    if rank <= 500 {
        "rank-500"
    } else if rank <= 2_000 {
        "rank-2000"
    } else if rank <= 5_000 {
        "rank-5000"
    } else if rank <= 10_000 {
        "rank-10000"
    } else if rank <= 20_000 {
        "rank-20000"
    } else {
        "rank-rare"
    }
}

/// One vocabulary key's rank data for base-word resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankEntry {
    pub rank: Option<i64>,
    pub parent_key: Option<String>,
}

/// Builds the rank map from (key, rank, parent key) rows. Non-positive
/// ranks count as unlisted.
pub fn rank_map_from_entries(
    entries: impl IntoIterator<Item = (String, Option<i64>, Option<String>)>,
) -> HashMap<String, RankEntry> {
    let mut ranks = HashMap::new();
    for (key, rank, parent_key) in entries {
        ranks.insert(
            key,
            RankEntry {
                rank: rank.filter(|rank| *rank > 0),
                parent_key,
            },
        );
    }
    ranks
}

/// Resolves a key's rank via its base words. At most three steps prevent
/// infinite loops on faulty links.
pub fn resolve_rank(ranks: &HashMap<String, RankEntry>, key: &str) -> Option<i64> {
    let mut current = key;
    for _ in 0..3 {
        let entry = ranks.get(current)?;
        if let Some(rank) = entry.rank {
            return Some(rank);
        }
        current = entry.parent_key.as_deref()?;
    }
    None
}

/// Weighted percentile: the smallest rank at which the accumulated hits
/// reach at least `percent` percent of all listed words.
pub fn weighted_percentile(weights: &BTreeMap<i64, i64>, percent: i64) -> Option<i64> {
    let total: i64 = weights.values().sum();
    if total == 0 {
        return None;
    }
    let target = (total * percent + 99) / 100;
    let mut accumulated = 0;
    for (&rank, &hits) in weights {
        accumulated += hits;
        if accumulated >= target {
            return Some(rank);
        }
    }
    weights.keys().next_back().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cefr_levels_follow_the_p90_thresholds() {
        assert_eq!(DifficultyLevel::from_rank(250), DifficultyLevel::A1Low);
        assert_eq!(DifficultyLevel::from_rank(251), DifficultyLevel::A1High);
        assert_eq!(DifficultyLevel::from_rank(500), DifficultyLevel::A1High);
        assert_eq!(DifficultyLevel::from_rank(501), DifficultyLevel::A2Low);
        assert_eq!(DifficultyLevel::from_rank(1_500), DifficultyLevel::B1Low);
        assert_eq!(DifficultyLevel::from_rank(1_501), DifficultyLevel::B1High);
        assert_eq!(DifficultyLevel::from_rank(3_000), DifficultyLevel::B2Low);
        assert_eq!(DifficultyLevel::from_rank(3_001), DifficultyLevel::B2High);
        assert_eq!(DifficultyLevel::from_rank(12_001), DifficultyLevel::C2High);
    }

    #[test]
    fn weighted_percentile_handles_weights_and_small_samples() {
        let mut weights = BTreeMap::new();
        weights.insert(10, 9);
        weights.insert(500, 1);
        assert_eq!(weighted_percentile(&weights, 90), Some(10));
        assert_eq!(weighted_percentile(&weights, 95), Some(500));
        assert_eq!(weighted_percentile(&BTreeMap::new(), 90), None);
    }

    #[test]
    fn resolve_rank_walks_to_the_base_word() {
        let ranks = rank_map_from_entries([
            ("haus".to_string(), Some(10), None),
            ("häuser".to_string(), None, Some("haus".to_string())),
            ("häusern".to_string(), None, Some("häuser".to_string())),
            ("kaputt".to_string(), Some(0), Some("kaputt".to_string())),
        ]);
        assert_eq!(resolve_rank(&ranks, "haus"), Some(10));
        assert_eq!(resolve_rank(&ranks, "häuser"), Some(10));
        assert_eq!(resolve_rank(&ranks, "häusern"), Some(10));
        assert_eq!(resolve_rank(&ranks, "unbekannt"), None);
        assert_eq!(resolve_rank(&ranks, "kaputt"), None);
    }
}
