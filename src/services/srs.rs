//! Spaced-repetition scheduling for the Lab.
//!
//! One review card belongs to one base-word family (`terms.parent_id IS NULL`)
//! that currently has status `Learning`. Scheduling uses the FSRS crate with
//! default parameters and a fixed desired retention. Review logs are stored so
//! later optimization can use real history.

use anyhow::{anyhow, Context, Result};
use chrono::{DateTime, Duration, Utc};
use fsrs::{ItemState, MemoryState, FSRS};
use rusqlite::{params, OptionalExtension};

use crate::models::Status;
use crate::repo::TermRepo;

/// Target probability of recall used for every review.
pub const DESIRED_RETENTION: f32 = 0.9;

/// Which scheduled cards to offer on the review page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewQueue {
    Due,
    AllLearning,
}

impl ReviewQueue {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("all") => Self::AllLearning,
            _ => Self::Due,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Due => "due",
            Self::AllLearning => "all",
        }
    }
}

/// Presentation mode of the review card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewMode {
    Reveal,
    Choice,
}

impl ReviewMode {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("choice") => Self::Choice,
            _ => Self::Reveal,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Reveal => "reveal",
            Self::Choice => "choice",
        }
    }
}

/// Rating buttons shown after revealing a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewRating {
    Again = 1,
    Hard = 2,
    Good = 3,
    Easy = 4,
}

impl ReviewRating {
    pub fn from_i32(value: i32) -> Option<Self> {
        match value {
            1 => Some(Self::Again),
            2 => Some(Self::Hard),
            3 => Some(Self::Good),
            4 => Some(Self::Easy),
            _ => None,
        }
    }

    pub fn as_i32(self) -> i32 {
        self as i32
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Again => "again",
            Self::Hard => "hard",
            Self::Good => "good",
            Self::Easy => "easy",
        }
    }
}

/// Counts shown at the top of the review page (no goal pressure).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReviewCounts {
    pub due: i64,
    pub learning: i64,
    pub suspended: i64,
}

/// A due/learning review card with everything the template needs.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewCard {
    pub id: i64,
    pub term_id: i64,
    pub key: String,
    pub text: String,
    pub meaning: String,
    pub article_label: String,
    pub article_class: String,
    pub plural: String,
    pub pos: Option<String>,
    pub suspended: bool,
    pub due_at: String,
    pub last_review_at: Option<String>,
    pub reps: i64,
    pub lapses: i64,
    stability: Option<f64>,
    stability_fast: Option<f64>,
    pub difficulty: Option<f64>,
}

impl ReviewCard {
    /// FSRS difficulty rendered with one decimal, or empty for a new card.
    pub fn difficulty_display(&self) -> String {
        self.difficulty
            .map(|value| format!("{value:.1}"))
            .unwrap_or_default()
    }
}

fn parse_utc(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|value| value.with_timezone(&Utc))
}

fn previous_memory_state(card: &ReviewCard) -> Option<MemoryState> {
    let stability = card.stability?;
    let difficulty = card.difficulty?;
    let stability_fast = card.stability_fast.unwrap_or(stability);
    Some(MemoryState {
        stability: stability as f32,
        difficulty: difficulty as f32,
        stability_fast: stability_fast as f32,
    })
}

fn elapsed_days(card: &ReviewCard, now: DateTime<Utc>) -> f64 {
    card.last_review_at
        .as_deref()
        .and_then(parse_utc)
        .map(|last| (now - last).num_seconds().max(0) as f64 / 86_400.0)
        .unwrap_or(0.0)
}

/// Creates cards for every Learning base family that does not have one yet.
/// Existing cards (including suspended ones and their review history) are
/// left untouched.
pub fn sync_learning_cards(conn: &rusqlite::Connection, now: DateTime<Utc>) -> Result<usize> {
    let now = crate::db::format_iso(now);
    let inserted = conn.execute(
        "INSERT INTO review_cards (term_id, due_at, created_at, updated_at)
         SELECT t.id, ?1, ?1, ?1
           FROM terms t
          WHERE t.status = ?2
            AND t.parent_id IS NULL
            AND NOT EXISTS (SELECT 1 FROM review_cards c WHERE c.term_id = t.id)
            AND NOT EXISTS (SELECT 1 FROM review_exclusions e WHERE e.term_id = t.id)",
        params![now, Status::Learning.as_i32()],
    )?;
    Ok(inserted)
}

/// Counts of current Learning-family cards and due cards.
pub fn review_counts(conn: &rusqlite::Connection, now: DateTime<Utc>) -> Result<ReviewCounts> {
    let now = crate::db::format_iso(now);
    let learning: i64 = conn.query_row(
        "SELECT COUNT(*)
           FROM review_cards c
           JOIN terms t ON t.id = c.term_id
          WHERE t.status = ?1 AND t.parent_id IS NULL",
        [Status::Learning.as_i32()],
        |row| row.get(0),
    )?;
    let due: i64 = conn.query_row(
        "SELECT COUNT(*)
           FROM review_cards c
           JOIN terms t ON t.id = c.term_id
          WHERE t.status = ?1 AND t.parent_id IS NULL
            AND c.suspended = 0 AND c.due_at <= ?2",
        params![Status::Learning.as_i32(), now],
        |row| row.get(0),
    )?;
    let suspended: i64 = conn.query_row(
        "SELECT COUNT(*)
           FROM review_cards c
           JOIN terms t ON t.id = c.term_id
          WHERE t.status = ?1 AND t.parent_id IS NULL AND c.suspended = 1",
        [Status::Learning.as_i32()],
        |row| row.get(0),
    )?;
    Ok(ReviewCounts {
        due,
        learning,
        suspended,
    })
}

const CARD_SELECT: &str = "SELECT c.id, c.term_id, t.text_lc, t.text, t.meaning, NULLIF(t.pos, ''),
        COALESCE(g.value, ''), COALESCE(pl.value, ''),
        c.stability, c.stability_fast, c.difficulty, c.due_at, c.last_review_at,
        c.reps, c.lapses, c.suspended
   FROM review_cards c
   JOIN terms t ON t.id = c.term_id
   LEFT JOIN term_attributes g ON g.term_id = t.id AND g.key = 'gender'
   LEFT JOIN term_attributes pl ON pl.term_id = t.id AND pl.key = 'plural'";

fn map_card(row: &rusqlite::Row<'_>) -> rusqlite::Result<ReviewCard> {
    let pos: Option<String> = row.get(5)?;
    let gender: String = row.get(6)?;
    let show_article = pos.as_deref() == Some("noun")
        || (pos.is_none() && !gender.trim().is_empty());
    let (article_label, article_class) = if show_article {
        crate::services::panel::article_for_gender(Some(&gender))
            .map(|(label, class)| (label.to_string(), class.to_string()))
            .unwrap_or_default()
    } else {
        (String::new(), String::new())
    };
    Ok(ReviewCard {
        id: row.get(0)?,
        term_id: row.get(1)?,
        key: row.get(2)?,
        text: row.get(3)?,
        meaning: row.get::<_, String>(4)?.trim().to_string(),
        pos,
        article_label,
        article_class,
        plural: row.get::<_, String>(7)?.trim().to_string(),
        stability: row.get(8)?,
        stability_fast: row.get(9)?,
        difficulty: row.get(10)?,
        due_at: row.get(11)?,
        last_review_at: row.get(12)?,
        reps: row.get(13)?,
        lapses: row.get(14)?,
        suspended: row.get::<_, i64>(15)? != 0,
    })
}

fn load_card(conn: &rusqlite::Connection, card_id: i64) -> Result<Option<ReviewCard>> {
    let sql = format!("{CARD_SELECT} WHERE c.id = ?1");
    Ok(conn.query_row(&sql, [card_id], map_card).optional()?)
}

/// Returns the next card for the chosen queue, creating/synchronizing cards
/// first.
pub fn next_card(
    conn: &rusqlite::Connection,
    queue: ReviewQueue,
    now: DateTime<Utc>,
) -> Result<Option<ReviewCard>> {
    sync_learning_cards(conn, now)?;
    let now_text = crate::db::format_iso(now);
    let sql = match queue {
        ReviewQueue::Due => format!(
            "{CARD_SELECT}
              WHERE t.status = ?1 AND t.parent_id IS NULL
                AND c.suspended = 0 AND c.due_at <= ?2
              ORDER BY c.due_at ASC, c.id ASC
              LIMIT 1"
        ),
        ReviewQueue::AllLearning => format!(
            "{CARD_SELECT}
              WHERE t.status = ?1 AND t.parent_id IS NULL
                AND c.suspended = 0
              ORDER BY CASE WHEN c.due_at <= ?2 THEN 0 ELSE 1 END,
                       c.due_at ASC, c.id ASC
              LIMIT 1"
        ),
    };
    Ok(conn
        .query_row(&sql, params![Status::Learning.as_i32(), now_text], map_card)
        .optional()?)
}

/// Sort column of the "All Learning" management list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LearningSort {
    #[default]
    Word,
    Meaning,
    Difficulty,
}

impl LearningSort {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("meaning") => Self::Meaning,
            Some("difficulty") => Self::Difficulty,
            _ => Self::Word,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Word => "word",
            Self::Meaning => "meaning",
            Self::Difficulty => "difficulty",
        }
    }
}

/// Lists every Learning-family card for the "All Learning" management tab,
/// ordered by `sort` (new cards without a difficulty always sort last).
pub fn all_learning_cards(
    conn: &rusqlite::Connection,
    now: DateTime<Utc>,
    sort: LearningSort,
    descending: bool,
) -> Result<Vec<ReviewCard>> {
    sync_learning_cards(conn, now)?;
    let direction = if descending { "DESC" } else { "ASC" };
    let order_by = match sort {
        LearningSort::Word => format!("t.text_lc COLLATE NOCASE {direction}, c.id ASC"),
        LearningSort::Meaning => format!(
            "CASE WHEN t.meaning = '' THEN 1 ELSE 0 END ASC, \
             t.meaning COLLATE NOCASE {direction}, \
             t.text_lc COLLATE NOCASE ASC, c.id ASC"
        ),
        LearningSort::Difficulty => format!(
            "c.difficulty IS NULL ASC, c.difficulty {direction}, \
             t.text_lc COLLATE NOCASE ASC, c.id ASC"
        ),
    };
    let sql = format!(
        "{CARD_SELECT}
          WHERE t.status = ?1 AND t.parent_id IS NULL
          ORDER BY {order_by}"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([Status::Learning.as_i32()], map_card)?;
    let mut cards = Vec::new();
    for row in rows {
        cards.push(row?);
    }
    Ok(cards)
}

/// Removes a card from SRS without changing the word's vocabulary status.
/// A review exclusion prevents auto-enrollment from recreating the card until
/// the user explicitly adds the word to Review again.
pub fn delete_card(
    conn: &rusqlite::Connection,
    card_id: i64,
    now: DateTime<Utc>,
) -> Result<usize> {
    let Some(card) = load_card(conn, card_id)? else {
        return Ok(0);
    };
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO review_exclusions (term_id, excluded_at) VALUES (?1, ?2)
         ON CONFLICT(term_id) DO UPDATE SET excluded_at = ?2",
        params![card.term_id, crate::db::format_iso(now)],
    )?;
    let deleted = tx.execute("DELETE FROM review_cards WHERE id = ?1", [card_id])?;
    tx.commit()?;
    Ok(deleted)
}

/// Interval previews in whole days for Again/Hard/Good/Easy.
pub fn preview_intervals(
    conn: &rusqlite::Connection,
    card_id: i64,
    now: DateTime<Utc>,
) -> Result<[i64; 4]> {
    let Some(card) = load_card(conn, card_id)? else {
        return Ok([1, 1, 1, 1]);
    };
    let fsrs = FSRS::default();
    let elapsed = elapsed_days(&card, now) as f32;
    let next = fsrs
        .next_states_with_elapsed_days(previous_memory_state(&card), DESIRED_RETENTION, elapsed)
        .map_err(|error| anyhow!("FSRS scheduling failed: {error}"))?;
    let days = |state: ItemState| -> i64 {
        if state.interval.is_finite() {
            state.interval.round().max(1.0) as i64
        } else {
            1
        }
    };
    Ok([
        days(next.again),
        days(next.hard),
        days(next.good),
        days(next.easy),
    ])
}

/// Outcome of grading a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GradeOutcome {
    pub scheduled_days: i64,
    pub due_at: String,
}

/// Applies a review rating with FSRS, updates the card and writes a review log.
pub fn grade_card(
    conn: &rusqlite::Connection,
    card_id: i64,
    rating: ReviewRating,
    now: DateTime<Utc>,
) -> Result<GradeOutcome> {
    let Some(card) = load_card(conn, card_id)? else {
        return Err(anyhow!("review card {card_id} was not found"));
    };
    let fsrs = FSRS::default();
    let elapsed = elapsed_days(&card, now);
    let next = fsrs
        .next_states_with_elapsed_days(
            previous_memory_state(&card),
            DESIRED_RETENTION,
            elapsed as f32,
        )
        .map_err(|error| anyhow!("FSRS scheduling failed: {error}"))?;
    let state = match rating {
        ReviewRating::Again => next.again,
        ReviewRating::Hard => next.hard,
        ReviewRating::Good => next.good,
        ReviewRating::Easy => next.easy,
    };
    let scheduled_days = if state.interval.is_finite() {
        state.interval.round().max(1.0) as i64
    } else {
        1
    };
    let reviewed_at = crate::db::format_iso(now);
    let due_at = crate::db::format_iso(now + Duration::days(scheduled_days));
    let stability = state.memory.stability;
    let stability_fast = state.memory.stability_fast;
    let difficulty = state.memory.difficulty;

    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "UPDATE review_cards
            SET stability = ?2,
                stability_fast = ?3,
                difficulty = ?4,
                due_at = ?5,
                last_review_at = ?6,
                reps = reps + 1,
                lapses = lapses + ?7,
                updated_at = ?6
          WHERE id = ?1",
        params![
            card_id,
            stability as f64,
            stability_fast as f64,
            difficulty as f64,
            &due_at,
            &reviewed_at,
            if rating == ReviewRating::Again { 1 } else { 0 }
        ],
    )?;
    tx.execute(
        "INSERT INTO review_logs
            (card_id, term_id, rating, reviewed_at, elapsed_days, scheduled_days,
             stability_after, stability_fast_after, difficulty_after)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            card_id,
            card.term_id,
            rating.as_i32(),
            &reviewed_at,
            elapsed,
            scheduled_days as f64,
            stability as f64,
            stability_fast as f64,
            difficulty as f64,
        ],
    )?;
    tx.commit()?;
    Ok(GradeOutcome {
        scheduled_days,
        due_at,
    })
}

/// Suspends or resumes a card without touching its scheduling history.
pub fn set_suspended(
    conn: &rusqlite::Connection,
    card_id: i64,
    suspended: bool,
    now: DateTime<Utc>,
) -> Result<usize> {
    let changed = conn.execute(
        "UPDATE review_cards SET suspended = ?2, updated_at = ?3 WHERE id = ?1",
        params![card_id, if suspended { 1 } else { 0 }, crate::db::format_iso(now)],
    )?;
    Ok(changed)
}

/// Picks plausible wrong meanings for a multiple-choice card.
///
/// Instead of ordering the whole `terms` table randomly, this samples a
/// bounded number of rows from a random ID window (and wraps once when the
/// tail is too small). Only a sparse dataset can exhaust the windows, in
/// which case the full query is used as a correctness fallback.
pub fn distractor_meanings(
    conn: &rusqlite::Connection,
    term_id: i64,
    correct_meaning: &str,
    limit: usize,
) -> Result<Vec<String>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let max_id: Option<i64> = conn.query_row("SELECT MAX(id) FROM terms", [], |row| row.get(0))?;
    let Some(max_id) = max_id else {
        return Ok(Vec::new());
    };
    let page_size = (limit as i64).saturating_mul(24).clamp(32, 512);
    let correct = correct_meaning.trim();
    let mut distractors = Vec::with_capacity(limit);
    let mut seen = std::collections::HashSet::new();
    let push_row = |value: String,
                        distractors: &mut Vec<String>,
                        seen: &mut std::collections::HashSet<String>|
     -> bool {
        if value.eq_ignore_ascii_case(correct) || !seen.insert(value.clone()) {
            return distractors.len() >= limit;
        }
        distractors.push(value);
        distractors.len() >= limit
    };

    for _ in 0..4 {
        let start: i64 = conn.query_row(
            "SELECT (random() & 0x7fffffffffffffff) % ?1",
            [max_id.saturating_add(1)],
            |row| row.get(0),
        )?;
        {
            let mut stmt = conn.prepare_cached(
                "SELECT DISTINCT TRIM(meaning) FROM terms
                  WHERE id >= ?1
                    AND TRIM(meaning) <> ''
                    AND id <> ?2
                    AND LOWER(TRIM(meaning)) <> LOWER(TRIM(?3))
                  ORDER BY id
                  LIMIT ?4",
            )?;
            let rows = stmt.query_map(params![start, term_id, correct, page_size], |row| {
                row.get::<_, String>(0)
            })?;
            for row in rows {
                if push_row(row?, &mut distractors, &mut seen) {
                    return Ok(distractors);
                }
            }
        }
        if start > 0 {
            let mut stmt = conn.prepare_cached(
                "SELECT DISTINCT TRIM(meaning) FROM terms
                  WHERE id < ?1
                    AND TRIM(meaning) <> ''
                    AND id <> ?2
                    AND LOWER(TRIM(meaning)) <> LOWER(TRIM(?3))
                  ORDER BY id DESC
                  LIMIT ?4",
            )?;
            let rows = stmt.query_map(params![start, term_id, correct, page_size], |row| {
                row.get::<_, String>(0)
            })?;
            for row in rows {
                if push_row(row?, &mut distractors, &mut seen) {
                    return Ok(distractors);
                }
            }
        }
    }

    if distractors.len() < limit {
        let mut stmt = conn.prepare_cached(
            "SELECT DISTINCT TRIM(meaning) FROM terms
              WHERE TRIM(meaning) <> ''
                AND id <> ?1
                AND LOWER(TRIM(meaning)) <> LOWER(TRIM(?2))
              ORDER BY RANDOM()
              LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![term_id, correct, limit as i64], |row| {
            row.get::<_, String>(0)
        })?;
        for row in rows {
            if push_row(row?, &mut distractors, &mut seen) {
                break;
            }
        }
    }
    Ok(distractors)
}

/// Small deterministic helper used by tests and handlers.
pub fn now_utc() -> DateTime<Utc> {
    Utc::now()
}

/// Ensures a single term key is enrolled (status Learning + card synced).
pub fn enroll_term(
    conn: &mut rusqlite::Connection,
    key: &str,
    text: &str,
    now: DateTime<Utc>,
) -> Result<()> {
    let status = Status::Learning;
    let key_normalized = crate::text::normalize_key(key);
    let tx = conn
        .transaction()
        .with_context(|| "enroll transaction failed")?;
    let existing_ids: Vec<i64> = TermRepo::new(&tx)
        .find_by_lcs(std::slice::from_ref(&key_normalized))?
        .into_iter()
        .map(|term| term.id)
        .collect();
    let snapshot = crate::services::families::snapshot_statuses(&tx, &existing_ids)?;
    crate::repo::HistoryRepo::new(&tx).record("review_enroll", &snapshot)?;
    let repo = TermRepo::new(&tx);
    let mut term_id: Option<i64> = None;
    match repo.find_by_lc(&key_normalized)? {
        Some(term) => {
            crate::services::families::set_status(&tx, term.id, status)?;
            term_id = Some(term.id);
        }
        None => {
            let display = if text.trim().is_empty() {
                crate::text::normalize_text(&key_normalized)
            } else {
                crate::text::normalize_text(text)
            };
            repo.upsert_seed(&display, "", "", None, status, &[])?;
            if let Some(term) = repo.find_by_lc(&key_normalized)? {
                if let Err(error) = crate::services::families::auto_link(&tx, term.id) {
                    tracing::warn!("Automatische Lemma-Verknüpfung fehlgeschlagen: {error}");
                }
                crate::services::library_stats::mark_family_dirty(&tx, term.id, true, false)?;
                term_id = Some(term.id);
            }
        }
    }
    if let Some(term_id) = term_id {
        let root = repo.family_root(term_id)?.unwrap_or(term_id);
        tx.execute("DELETE FROM review_exclusions WHERE term_id = ?1", [root])?;
    }
    sync_learning_cards(&tx, now)?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::setup;


    fn seed_learning(conn: &rusqlite::Connection, text: &str, meaning: &str) -> i64 {
        let repo = TermRepo::new(conn);
        repo.upsert_seed(text, meaning, "", None, Status::Learning, &[])
            .unwrap();
        repo.find_by_lc(text).unwrap().unwrap().id
    }

    #[test]
    fn sync_creates_only_learning_base_cards_and_is_idempotent() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "house", "", None, Status::Learning, &[])
            .unwrap();
        repo.upsert_seed("Baum", "tree", "", None, Status::Known, &[])
            .unwrap();
        let now = Utc::now();
        assert_eq!(sync_learning_cards(&conn, now).unwrap(), 1);
        assert_eq!(sync_learning_cards(&conn, now).unwrap(), 0);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM review_cards", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn grading_schedules_later_and_logs_review() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        seed_learning(&conn, "Haus", "house");
        let now = Utc::now();
        let card = next_card(&conn, ReviewQueue::Due, now).unwrap().unwrap();
        let outcome = grade_card(&conn, card.id, ReviewRating::Good, now).unwrap();
        assert!(outcome.scheduled_days >= 1);
        assert_eq!(card.reps, 0);
        let logs: i64 = conn
            .query_row("SELECT COUNT(*) FROM review_logs", [], |row| row.get(0))
            .unwrap();
        assert_eq!(logs, 1);
        let after = load_card(&conn, card.id).unwrap().unwrap();
        assert_eq!(after.reps, 1);
        assert!(after.last_review_at.is_some());
        assert!(after.stability.is_some());
        assert!(next_card(&conn, ReviewQueue::Due, now).unwrap().is_none());
    }

    #[test]
    fn card_articles_use_der_die_das_and_existing_badge_colors() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        for (word, meaning, gender) in [
            ("Hund", "dog", "masculine"),
            ("Katze", "cat", "feminine"),
            ("Haus", "house", "neuter"),
        ] {
            repo.upsert_seed_pos(
                word,
                "noun",
                meaning,
                "",
                None,
                Status::Learning,
                &[("gender".to_string(), gender.to_string())],
            )
            .unwrap();
        }
        let now = Utc::now();
        for expected in ["Hund", "Katze", "Haus"] {
            let card = next_card(&conn, ReviewQueue::Due, now).unwrap().unwrap();
            let (label, class) = match expected {
                "Hund" => ("der", "article-der"),
                "Katze" => ("die", "article-die"),
                _ => ("das", "article-das"),
            };
            assert_eq!(card.article_label, label);
            assert_eq!(card.article_class, class);
            grade_card(&conn, card.id, ReviewRating::Good, now).unwrap();
        }
    }

    #[test]
    fn deleting_card_removes_it_and_excludes_from_auto_sync() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        seed_learning(&conn, "Hund", "dog");
        let now = Utc::now();
        let card = next_card(&conn, ReviewQueue::Due, now).unwrap().unwrap();
        assert_eq!(delete_card(&conn, card.id, now).unwrap(), 1);
        assert!(all_learning_cards(&conn, now, LearningSort::Word, false)
            .unwrap()
            .is_empty());
        let status: i32 = conn
            .query_row("SELECT status FROM terms WHERE text_lc = 'hund'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(status, Status::Learning.as_i32());
    }

    #[test]
    fn distractors_exclude_the_term_and_correct_meaning_and_are_distinct() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        for (word, meaning) in [
            ("Hund", "dog"),
            ("Katze", "cat"),
            ("Haus", "house"),
            ("Baum", "tree"),
            ("Doppel", "cat"),
        ] {
            repo.upsert_seed(word, meaning, "", None, Status::Unknown, &[])
                .unwrap();
        }
        let hund = repo.find_by_lc("hund").unwrap().unwrap().id;
        let distractors = distractor_meanings(&conn, hund, "dog", 10).unwrap();
        assert!(!distractors.iter().any(|value| value == "dog"));
        let mut sorted = distractors.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), distractors.len(), "meanings must be distinct");
        assert_eq!(sorted, vec!["cat", "house", "tree"]);
        assert_eq!(distractor_meanings(&conn, hund, "dog", 2).unwrap().len(), 2);
        assert!(distractor_meanings(&conn, hund, "dog", 0).unwrap().is_empty());
    }

    #[test]
    fn review_modes_only_include_reveal_and_choice() {
        assert_eq!(ReviewMode::parse(None), ReviewMode::Reveal);
        assert_eq!(ReviewMode::parse(Some("cloze")), ReviewMode::Reveal);
        assert_eq!(ReviewMode::parse(Some("typing")), ReviewMode::Reveal);
        assert_eq!(ReviewMode::parse(Some("choice")), ReviewMode::Choice);
    }
}
