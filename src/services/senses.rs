//! Chooses one vocabulary sense for a surface form.
//!
//! A normalized key can have several rows with different parts of speech
//! (Essen/NOUN, essen/VERB). Rendering a text needs one deterministic row
//! per token. In German orthography the capitalization of a token is the
//! strongest local signal for noun vs. non-noun:
//!
//! - lowercase (even at a sentence start) -> prefer a non-noun sense,
//! - capitalized mid-sentence -> prefer a noun sense,
//! - capitalized at a sentence start -> case says nothing, fall back to
//!   the book's lemma-index POS evidence.
//!
//! If case does not distinguish the available senses (e.g. two non-noun
//! senses), the book's POS evidence decides. The caller marks keys with
//! more than one row as ambiguous.

use std::collections::HashMap;

use crate::models::Term;

/// Local orthographic signal for a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseSignal {
    /// Token starts with a lowercase letter. In normal German text this
    /// rules out a noun, regardless of sentence position.
    Lowercase,
    /// Token starts with an uppercase letter and is not the first word of
    /// its sentence.
    Capitalized,
    /// Capitalized first word of a sentence: could be a noun or just the
    /// sentence-initial capitalization of a verb/adjective.
    SentenceStart,
}

/// Returns true if the sense is a noun (common or proper).
fn is_noun(term: &Term) -> bool {
    matches!(term.pos.as_deref(), Some("noun") | Some("proper_noun"))
}

/// Returns true if the sense has a known non-noun POS.
fn is_non_noun(term: &Term) -> bool {
    term.pos
        .as_deref()
        .is_some_and(|pos| !pos.is_empty() && !matches!(pos, "noun" | "proper_noun"))
}

fn has_known_pos(term: &Term) -> bool {
    term.pos.as_deref().is_some_and(|pos| !pos.is_empty())
}

/// Picks the best sense from a non-empty group.
///
/// - `hint`: dominant POS key for this surface in the current book.
/// - `case`: the token's capitalization signal. `None` skips case
///   reasoning entirely (e.g. when bulk-marking keys without token text).
pub fn choose<'a>(
    senses: &'a [Term],
    hint: Option<&str>,
    case: Option<CaseSignal>,
) -> &'a Term {
    debug_assert!(!senses.is_empty());
    // Almost every word has a single sense; skip all filtering for those.
    if senses.len() == 1 {
        return &senses[0];
    }

    let with_hint = |tier: &[&'a Term]| -> Option<&'a Term> {
        let hint = hint.filter(|value| !value.is_empty())?;
        tier.iter()
            .copied()
            .find(|term| term.pos.as_deref() == Some(hint))
    };

    match case {
        Some(CaseSignal::Lowercase) => {
            // Prefer verbs/adjectives; an unknown-POS row is still more
            // likely a non-noun than a noun homograph.
            let non_nouns: Vec<&Term> = senses.iter().filter(|t| is_non_noun(t)).collect();
            let unknown: Vec<&Term> = senses.iter().filter(|t| !has_known_pos(t)).collect();
            for tier in [&non_nouns, &unknown] {
                if !tier.is_empty() {
                    return with_hint(tier).unwrap_or(tier[0]);
                }
            }
        }
        Some(CaseSignal::Capitalized) => {
            let nouns: Vec<&Term> = senses.iter().filter(|t| is_noun(t)).collect();
            if !nouns.is_empty() {
                return with_hint(&nouns).unwrap_or(nouns[0]);
            }
        }
        Some(CaseSignal::SentenceStart) | None => {}
    }

    if let Some(term) = with_hint(senses.iter().collect::<Vec<_>>().as_slice()) {
        return term;
    }
    senses
        .iter()
        .find(|term| has_known_pos(term))
        .unwrap_or(&senses[0])
}

/// Groups terms by normalized key.
pub fn group_by_key(terms: Vec<Term>) -> HashMap<String, Vec<Term>> {
    let mut grouped: HashMap<String, Vec<Term>> = HashMap::new();
    for term in terms {
        grouped.entry(term.text_lc.clone()).or_default().push(term);
    }
    grouped
}

/// Resolves every key in the group map to one sense without token-level
/// case information. Returns the chosen sense per key.
pub fn resolve_all(
    grouped: &HashMap<String, Vec<Term>>,
    hints: &HashMap<String, String>,
) -> HashMap<String, Term> {
    grouped
        .iter()
        .map(|(key, senses)| {
            let chosen = choose(senses, hints.get(key).map(String::as_str), None).clone();
            (key.clone(), chosen)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Status;

    fn term(id: i64, pos: Option<&str>) -> Term {
        Term {
            id,
            text: "Essen".into(),
            text_lc: "essen".into(),
            meaning: String::new(),
            example_sentence: String::new(),
            frequency_rank: None,
            status: Status::Unknown,
            parent_id: None,
            pos: pos.map(ToString::to_string),
        }
    }

    fn senses() -> Vec<Term> {
        vec![term(1, Some("noun")), term(2, Some("verb"))]
    }

    #[test]
    fn lowercase_picks_the_verb_even_at_sentence_start() {
        let group = senses();
        // A lowercase token is never a noun, whether it opens a sentence or not.
        let picked = choose(&group, None, Some(CaseSignal::Lowercase));
        assert_eq!(picked.id, 2);
    }

    #[test]
    fn capitalized_mid_sentence_picks_the_noun() {
        let group = senses();
        let picked = choose(&group, None, Some(CaseSignal::Capitalized));
        assert_eq!(picked.id, 1);
    }

    #[test]
    fn sentence_start_uppercase_uses_book_pos_evidence() {
        let group = senses();
        let picked = choose(&group, Some("verb"), Some(CaseSignal::SentenceStart));
        assert_eq!(picked.id, 2);
        let picked = choose(&group, Some("noun"), Some(CaseSignal::SentenceStart));
        assert_eq!(picked.id, 1);
    }

    #[test]
    fn unknown_pos_sense_is_preferred_over_a_noun_for_lowercase() {
        let group = vec![term(1, Some("noun")), term(2, None)];
        let picked = choose(&group, None, Some(CaseSignal::Lowercase));
        assert_eq!(picked.id, 2);
    }

    #[test]
    fn case_wins_over_conflicting_book_hint() {
        let group = senses();
        let picked = choose(&group, Some("noun"), Some(CaseSignal::Lowercase));
        assert_eq!(picked.id, 2);
        let picked = choose(&group, Some("verb"), Some(CaseSignal::Capitalized));
        assert_eq!(picked.id, 1);
    }
}
