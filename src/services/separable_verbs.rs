//! Verified separable-verb hints for the term panel.

use std::collections::HashMap;

use anyhow::Result;
use rusqlite::Connection;

use crate::models::{MatchedTerm, Pos};
use crate::repo::TermRepo;
use crate::text::separable_verbs::{find_candidates, Candidate};

/// A verified separable verb found in the clicked sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeparableHint {
    pub prefix: String,
    pub verb: String,
    pub combined: String,
    pub meaning: String,
    pub term_id: i64,
}

/// Looks for a prefix/verb pair that exists in Vocabulary.
///
/// `clicked_index` is the token index inside the sentence; if absent, the first
/// occurrence of `clicked_key` is used. Unverified combinations are rejected.
pub fn separable_verb_hint(
    conn: &Connection,
    sentence: &str,
    clicked_index: Option<usize>,
    clicked_key: &str,
) -> Result<Option<SeparableHint>> {
    if sentence.trim().is_empty() || clicked_key.is_empty() {
        return Ok(None);
    }
    let candidates = find_candidates(sentence, clicked_index, clicked_key);
    if candidates.is_empty() {
        return Ok(None);
    }

    let verb_keys: Vec<String> = candidates
        .iter()
        .map(|candidate| candidate.verb_key.clone())
        .collect();
    let lemmas = crate::repo::LemmaRepo::new(conn).verb_lemmas_for(&verb_keys)?;

    // (combined key, candidate index, derived from a verb lemma)
    let mut combinations: Vec<(String, usize, bool)> = Vec::new();
    for (candidate_index, candidate) in candidates.iter().enumerate() {
        if let Some(lemma) = lemmas.get(&candidate.verb_key) {
            // A verb lemma is authoritative: do not pair the prefix with a
            // raw surface form that may be a noun homograph (stand -> Aufstand).
            combinations.push((
                format!("{}{}", candidate.prefix_key, lemma),
                candidate_index,
                true,
            ));
        } else {
            for verb in &candidate.verb_keys {
                combinations.push((
                    format!("{}{}", candidate.prefix_key, verb),
                    candidate_index,
                    false,
                ));
            }
        }
    }
    if combinations.is_empty() {
        return Ok(None);
    }

    let keys: Vec<String> = combinations.iter().map(|(key, _, _)| key.clone()).collect();
    let matches = TermRepo::new(conn).find_matches(&keys)?;
    let by_key: HashMap<&str, &MatchedTerm> = matches
        .iter()
        .map(|matched| (matched.key.as_str(), matched))
        .collect();

    let mut best: Option<(MatchedTerm, &Candidate)> = None;
    let mut best_score: Option<(u8, u8, bool, usize, usize)> = None;
    for (combined, candidate_index, from_lemma) in &combinations {
        let Some(matched) = by_key.get(combined.as_str()).copied() else {
            continue;
        };
        // A known non-verb entry (e.g. the noun Aufstand) is never a valid
        // separable-verb target.
        if matched.pos.is_some_and(|pos| !matches!(pos, Pos::Verb)) {
            continue;
        }
        let candidate = &candidates[*candidate_index];
        let pos_rank = if matched.pos == Some(Pos::Verb) { 0 } else { 1 };
        let score = (
            pos_rank,
            if *from_lemma { 0 } else { 1 },
            matched.meaning.trim().is_empty(),
            candidate.verb_token_index.abs_diff(candidate.v2_index),
            candidate.verb_token_index,
        );
        if best_score.is_none_or(|current| score < current) {
            best_score = Some(score);
            best = Some((matched.clone(), candidate));
        }
    }

    let Some((matched, candidate)) = best else {
        return Ok(None);
    };
    Ok(Some(SeparableHint {
        prefix: candidate.prefix_display.clone(),
        verb: candidate.verb_display.clone(),
        combined: matched.text,
        meaning: matched.meaning,
        term_id: matched.id,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Status;

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    #[test]
    fn verifies_regular_and_irregular_forms() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("aufstehen", "to stand up", "", None, Status::Unknown, &[])
            .unwrap();
        conn.execute(
            "INSERT INTO lemma_index
                 (surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES ('stand', 'stehen', 'stehen', 'VERB', 1, '2026-12-08T00:00:00Z')",
            [],
        )
        .unwrap();

        let hint = separable_verb_hint(&conn, "Er stand um 7 Uhr auf.", None, "stand")
            .unwrap()
            .unwrap();
        assert_eq!(hint.prefix, "auf");
        assert_eq!(hint.verb, "stand");
        assert_eq!(hint.combined, "aufstehen");
        assert_eq!(hint.meaning, "to stand up");
    }

    #[test]
    fn prefers_the_verb_over_a_noun_homograph() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("aufstehen", "to stand up", "", None, Status::Unknown, &[])
            .unwrap();
        repo.upsert_seed("Aufstand", "uprising", "", None, Status::Unknown, &[])
            .unwrap();
        conn.execute(
            "INSERT INTO lemma_index
                 (surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES ('stand', 'stehen', 'stehen', 'VERB', 1, '2026-12-08T00:00:00Z')",
            [],
        )
        .unwrap();

        let hint = separable_verb_hint(&conn, "Er stand um 7 Uhr auf.", None, "stand")
            .unwrap()
            .unwrap();
        assert_eq!(hint.combined, "aufstehen");
        assert_eq!(hint.meaning, "to stand up");
    }

    #[test]
    fn rejects_known_non_verb_combined_entry() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Aufstand", "uprising", "", None, Status::Unknown, &[])
            .unwrap();
        conn.execute(
            "UPDATE terms SET pos = 'noun' WHERE text_lc = 'aufstand'",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO lemma_index
                 (surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES ('stand', 'stehen', 'stehen', 'VERB', 1, '2026-12-08T00:00:00Z')",
            [],
        )
        .unwrap();
        assert!(
            separable_verb_hint(&conn, "Er stand um 7 Uhr auf.", None, "stand")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn verifies_regular_epenthetic_forms() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("aufarbeiten", "to work up", "", None, Status::Unknown, &[])
            .unwrap();
        let hint = separable_verb_hint(&conn, "Er arbeitet den Stoff auf.", None, "arbeitet")
            .unwrap()
            .expect("aufarbeiten hint");
        assert_eq!(hint.combined, "aufarbeiten");
    }

    #[test]
    fn rejects_unverified_combinations() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let hint = separable_verb_hint(&conn, "Ich bin heute weg.", None, "weg").unwrap();
        assert!(hint.is_none());
    }
}
