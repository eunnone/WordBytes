//! Pure domain logic: lexical difficulty math shared by services.
//! Depends on nothing outside `std` (and sibling pure modules).

pub mod difficulty;

pub use difficulty::{
    frequency_rank_class, rank_map_from_entries, resolve_rank, weighted_percentile,
    DifficultyLevel, RankEntry,
};
