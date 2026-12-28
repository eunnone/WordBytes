//! Checks whether a vocabulary part of speech matches the index lemma, and
//! makes the single automatic link decision shared by every linker.
//!
//! The CSV parts of speech are simple English names (`noun`, `verb`, ...); the
//! index stores spaCy tags (`NOUN`, `VERB`, ...). Automatic linking is
//! deliberately strict: an unknown or incompatible part of speech never
//! authorises a base-word link.

/// One lemma-index candidate for a surface form, as plain data. Callers
/// convert their storage rows into this type so candidate selection stays
/// independent of the database layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LemmaCandidate {
    pub surface_key: String,
    pub lemma_key: String,
    pub lemma_display: String,
    pub pos: Option<String>,
    pub hits: i64,
}

/// Why an automatic link decision succeeded or was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkReason {
    Linked,
    AlreadyBase,
    MissingBase,
    Ambiguous,
    PosMismatch,
    PosUnknown,
    AlreadyLinked,
}

impl LinkReason {
    pub fn key(self) -> &'static str {
        match self {
            LinkReason::Linked => "linked",
            LinkReason::AlreadyBase => "already_base",
            LinkReason::MissingBase => "missing_base",
            LinkReason::Ambiguous => "ambiguous",
            LinkReason::PosMismatch => "pos_mismatch",
            LinkReason::PosUnknown => "pos_unknown",
            LinkReason::AlreadyLinked => "already_linked",
        }
    }
}

/// Result of choosing a lemma candidate for one surface/POS group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkDecision<'a> {
    pub candidate: Option<&'a LemmaCandidate>,
    pub reason: LinkReason,
    pub chosen_hits: i64,
    pub competitor_hits: i64,
}

impl<'a> LinkDecision<'a> {
    fn rejected(reason: LinkReason) -> Self {
        Self {
            candidate: None,
            reason,
            chosen_hits: 0,
            competitor_hits: 0,
        }
    }
}

/// `true` if the part of speech allows the link. If one side is missing, the
/// link is not blocked (legacy display/helper data without `pos`). Automatic
/// linkers use [`pos_matches_strict`] instead.
pub fn pos_matches(term_pos: Option<&str>, lemma_pos: Option<&str>) -> bool {
    let Some(term_pos) = non_empty(term_pos) else {
        return true;
    };
    let Some(lemma_pos) = non_empty(lemma_pos) else {
        return true;
    };
    let categories = categories(term_pos);
    if categories.is_empty() {
        return true;
    }
    categories
        .iter()
        .any(|category| category.eq_ignore_ascii_case(lemma_pos))
}

/// Strict compatibility for automatic links: both sides must have a known
/// part of speech, and their categories must overlap.
pub fn pos_matches_strict(term_pos: Option<&str>, lemma_pos: Option<&str>) -> bool {
    let (Some(term_pos), Some(lemma_pos)) = (non_empty(term_pos), non_empty(lemma_pos)) else {
        return false;
    };
    let categories = categories(term_pos);
    !categories.is_empty()
        && categories
            .iter()
            .any(|category| category.eq_ignore_ascii_case(lemma_pos))
}

/// Canonical display form for a lemma key and POS tag. Deriving it from the
/// normalized key makes scan output independent of token order: nouns and
/// proper nouns capitalize the first character, everything else is lowercase.
pub fn canonical_lemma_display(lemma_key: &str, pos: Option<&str>) -> String {
    let key = lemma_key.trim();
    let is_noun = pos.is_some_and(|value| {
        let value = value.trim();
        value.eq_ignore_ascii_case("NOUN")
            || value.eq_ignore_ascii_case("PROPN")
            || value.eq_ignore_ascii_case("noun")
            || value.eq_ignore_ascii_case("proper_noun")
    });
    if is_noun {
        let mut chars = key.chars();
        match chars.next() {
            Some(first) => {
                let mut display = first.to_uppercase().collect::<String>();
                display.push_str(chars.as_str());
                display
            }
            None => String::new(),
        }
    } else {
        key.to_lowercase()
    }
}

/// Chooses the matching lemma candidate for an automatic link.
///
/// Rules shared by every automatic linker:
/// - A known term POS only accepts candidates of a strictly compatible POS.
/// - A term with unknown POS may provisionally adopt the POS of an
///   unambiguous candidate; callers must persist that POS before linking.
///   An index candidate without a POS tag never authorises a link.
/// - A term POS that is present but not recognisable is `PosUnknown`; it
///   is never treated as a wildcard.
/// - The chosen candidate must have at least twice as many hits as the
///   strongest competing lemma (including an identity-lemma candidate).
/// - If the surface itself is the winning candidate, the word already is a
///   base form (`AlreadyBase`).
/// - Ties are broken deterministically by lemma key and POS.
pub fn decide_candidate<'a>(
    term_pos: Option<&str>,
    surface: &str,
    entries: &'a [LemmaCandidate],
) -> LinkDecision<'a> {
    // A term without any stored POS may use the dominant, unambiguous index
    // candidate as its provisional POS. Callers constrain the row with that
    // POS when linking. A *known* term POS is always strict.
    decide(term_pos, surface, entries, true)
}

/// Lenient selector for hints/previews: when the caller has no POS yet, all
/// known candidates may compete so an unambiguous dominant lemma can still be
/// suggested. Automatic linkers must use [`decide_candidate`].
pub fn select_candidate<'a>(
    term_pos: Option<&str>,
    surface: &str,
    entries: &'a [LemmaCandidate],
) -> Option<&'a LemmaCandidate> {
    let decision = decide(term_pos, surface, entries, true);
    (decision.reason == LinkReason::Linked)
        .then_some(decision.candidate)
        .flatten()
}

fn decide<'a>(
    term_pos: Option<&str>,
    surface: &str,
    entries: &'a [LemmaCandidate],
    allow_provisional_pos: bool,
) -> LinkDecision<'a> {
    let term_pos = non_empty(term_pos);
    if term_pos.is_none() && !allow_provisional_pos {
        return LinkDecision::rejected(LinkReason::PosUnknown);
    }
    if let Some(pos) = term_pos {
        if categories(pos).is_empty() {
            return LinkDecision::rejected(LinkReason::PosUnknown);
        }
    }

    let mut eligible: Vec<&LemmaCandidate> = entries
        .iter()
        .filter(|entry| !entry.lemma_key.trim().is_empty())
        .filter(|entry| match term_pos {
            Some(pos) => pos_matches_strict(Some(pos), entry.pos.as_deref()),
            None => {
                allow_provisional_pos
                    && non_empty(entry.pos.as_deref())
                        .is_some_and(|tag| !categories(tag).is_empty())
            }
        })
        .collect();

    if eligible.is_empty() {
        if !entries.iter().any(|entry| !entry.lemma_key.trim().is_empty()) {
            return LinkDecision::rejected(LinkReason::MissingBase);
        }
        let has_unknown_pos = entries
            .iter()
            .filter(|entry| !entry.lemma_key.trim().is_empty())
            .any(|entry| {
                non_empty(entry.pos.as_deref())
                    .is_none_or(|tag| categories(tag).is_empty())
            });
        return LinkDecision::rejected(if has_unknown_pos || term_pos.is_none() {
            LinkReason::PosUnknown
        } else {
            LinkReason::PosMismatch
        });
    }

    // Sort descending by hits, then deterministic ascending by lemma/POS.
    eligible.sort_by(|left, right| {
        right
            .hits
            .cmp(&left.hits)
            .then_with(|| left.lemma_key.cmp(&right.lemma_key))
            .then_with(|| left.pos.cmp(&right.pos))
    });
    let chosen = eligible[0];
    let strongest_other = eligible
        .iter()
        .filter(|entry| entry.lemma_key != chosen.lemma_key)
        .map(|entry| entry.hits)
        .max()
        .unwrap_or(0);
    if chosen.lemma_key == surface {
        return LinkDecision {
            candidate: Some(chosen),
            reason: LinkReason::AlreadyBase,
            chosen_hits: chosen.hits,
            competitor_hits: strongest_other,
        };
    }
    if chosen.hits < strongest_other.saturating_mul(2) {
        return LinkDecision {
            candidate: Some(chosen),
            reason: LinkReason::Ambiguous,
            chosen_hits: chosen.hits,
            competitor_hits: strongest_other,
        };
    }
    LinkDecision {
        candidate: Some(chosen),
        reason: LinkReason::Linked,
        chosen_hits: chosen.hits,
        competitor_hits: strongest_other,
    }
}

/// True when `chosen` is at least twice as frequent as every candidate with
/// a different lemma.
pub fn is_confident_choice(entries: &[LemmaCandidate], chosen: &LemmaCandidate) -> bool {
    let strongest_other = entries
        .iter()
        .filter(|entry| entry.lemma_key != chosen.lemma_key)
        .map(|entry| entry.hits)
        .max()
        .unwrap_or(0);
    chosen.hits >= strongest_other.saturating_mul(2)
}

/// Maps a stored POS key (`noun`, `proper_noun`, ...) to a representative
/// spaCy universal tag so key-based family rows and tag-based index rows can
/// be compared through the same compatibility table.
pub fn pos_key_to_tag(key: &str) -> Option<&'static str> {
    match key.trim().to_ascii_lowercase().as_str() {
        "noun" => Some("NOUN"),
        "proper_noun" => Some("PROPN"),
        "verb" => Some("VERB"),
        "adjective" => Some("ADJ"),
        "adverb" => Some("ADV"),
        "article" => Some("DET"),
        "pronoun" => Some("PRON"),
        "preposition" => Some("ADP"),
        "conjunction" => Some("CCONJ"),
        "numeral" => Some("NUM"),
        "particle" => Some("PART"),
        "interjection" => Some("INTJ"),
        "other" => Some("X"),
        _ => None,
    }
}

/// Compares a stored POS key with a spaCy POS tag (either direction), e.g.
/// an ADJ participle may belong to a verb base, and a PROPN form may belong
/// to a common-noun base.
pub fn pos_matches_key_tag(key: &str, tag: &str) -> bool {
    let Some(key_tag) = pos_key_to_tag(key) else {
        return false;
    };
    pos_matches_strict(Some(key_tag), Some(tag)) || pos_matches_strict(Some(tag), Some(key_tag))
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

fn categories(term_pos: &str) -> &'static [&'static str] {
    match term_pos.to_ascii_lowercase().as_str() {
        "noun" | "nomen" | "substantiv" => &["NOUN", "PROPN"],
        "proper_noun" | "propn" | "propernoun" | "proper noun" | "eigenname" => &["PROPN"],
        "verb" | "aux" => &["VERB", "AUX"],
        // Participles are often maintained as adjectives in the CSV, but their
        // lemma is a verb (abgebrochen -> abbrechen).
        "adjective" | "adj" | "adjektiv" => &["ADJ", "VERB"],
        "adverb" | "adv" => &["ADV"],
        "pronoun" | "pron" | "pronomen" => &["PRON", "DET"],
        "article" | "artikel" | "det" | "bestimmter artikel" => &["DET"],
        "preposition" | "prep" | "präposition" | "praeposition" | "adp" => &["ADP"],
        "conjunction" | "conj" | "konjunktion" | "cconj" | "sconj" => &["CCONJ", "SCONJ"],
        "numeral" | "num" | "zahlwort" => &["NUM"],
        "particle" | "part" | "partikel" => &["PART"],
        "interjection" | "interj" | "interjektion" | "intj" => &["INTJ"],
        "other" | "x" => &["X"],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(surface: &str, lemma: &str, pos: &str, hits: i64) -> LemmaCandidate {
        LemmaCandidate {
            surface_key: surface.into(),
            lemma_key: lemma.into(),
            lemma_display: canonical_lemma_display(lemma, Some(pos)),
            pos: Some(pos.into()),
            hits,
        }
    }

    #[test]
    fn maps_csv_word_classes_to_spacy_tags() {
        assert!(pos_matches(Some("noun"), Some("NOUN")));
        assert!(pos_matches(Some("verb"), Some("VERB")));
        assert!(pos_matches(Some("verb"), Some("AUX")));
        assert!(pos_matches(Some("adjective"), Some("ADJ")));
        assert!(pos_matches(Some("adjective"), Some("VERB")));
        assert!(pos_matches(Some("pronoun"), Some("DET")));
        assert!(pos_matches(Some("conjunction"), Some("SCONJ")));
    }

    #[test]
    fn rejects_pos_mismatches_and_allows_missing_pos_only_leniently() {
        assert!(!pos_matches(Some("verb"), Some("NOUN")));
        assert!(!pos_matches(Some("noun"), Some("VERB")));
        assert!(!pos_matches(Some("noun"), Some("ADJ")));
        assert!(pos_matches(None, Some("NOUN")));
        assert!(pos_matches(Some("verb"), None));
        assert!(pos_matches(Some("unbekannt"), Some("NOUN")));

        // Strict matching never treats missing or unknown POS as a wildcard.
        assert!(!pos_matches_strict(None, Some("NOUN")));
        assert!(!pos_matches_strict(Some("noun"), None));
        assert!(!pos_matches_strict(Some("unbekannt"), Some("NOUN")));
        assert!(pos_matches_strict(Some("noun"), Some("NOUN")));
        assert!(!pos_matches_strict(Some("noun"), Some("VERB")));
    }

    #[test]
    fn proper_nouns_only_match_proper_noun_tags() {
        assert!(pos_matches(Some("proper_noun"), Some("PROPN")));
        assert!(pos_matches(Some("propn"), Some("PROPN")));
        assert!(!pos_matches(Some("proper_noun"), Some("VERB")));
        assert!(!pos_matches(Some("proper_noun"), Some("NOUN")));
    }

    #[test]
    fn canonical_display_does_not_depend_on_processing_order() {
        assert_eq!(canonical_lemma_display("haus", Some("NOUN")), "Haus");
        assert_eq!(canonical_lemma_display("schloss", Some("VERB")), "schloss");
        assert_eq!(canonical_lemma_display("das", Some("DET")), "das");
        assert_eq!(canonical_lemma_display("viola", Some("PROPN")), "Viola");
        assert_eq!(canonical_lemma_display("hast", Some("AUX")), "hast");
    }

    #[test]
    fn confidence_requires_twice_the_strongest_competitor() {
        let entries = vec![
            candidate("ging", "gehen", "VERB", 10),
            candidate("ging", "ging", "VERB", 6),
        ];
        assert!(!is_confident_choice(&entries, &entries[0]));
        assert!(is_confident_choice(&entries[0..1], &entries[0]));
        let borderline = vec![entries[0].clone(), candidate("ging", "ging", "VERB", 5)];
        assert!(is_confident_choice(&borderline, &borderline[0]));
    }

    #[test]
    fn self_candidate_blocks_a_false_lemma() {
        let entries = vec![
            candidate("folge", "folgen", "NOUN", 1),
            candidate("folge", "folge", "NOUN", 10),
        ];
        assert!(select_candidate(Some("noun"), "folge", &entries).is_none());
        assert!(select_candidate(None, "folge", &entries).is_none());
        assert_eq!(
            decide_candidate(Some("noun"), "folge", &entries).reason,
            LinkReason::AlreadyBase
        );
    }

    #[test]
    fn ambiguous_forms_are_not_linked() {
        let gefallen = vec![
            candidate("gefallen", "fallen", "VERB", 41),
            candidate("gefallen", "gefallen", "NOUN", 26),
        ];
        // Unknown POS: noun and verb compete, so the link stays undecided.
        assert!(select_candidate(None, "gefallen", &gefallen).is_none());
        // Known verb: the separate noun reading does not block the verb link.
        assert_eq!(
            select_candidate(Some("verb"), "gefallen", &gefallen)
                .map(|entry| entry.lemma_key.as_str()),
            Some("fallen")
        );

        let ging = vec![
            candidate("ging", "gehen", "VERB", 311),
            candidate("ging", "ging", "VERB", 1),
        ];
        assert_eq!(
            select_candidate(Some("verb"), "ging", &ging).map(|entry| entry.lemma_key.as_str()),
            Some("gehen")
        );
    }

    #[test]
    fn strict_auto_decision_rejects_unknown_and_cross_pos_links() {
        let wanne = vec![candidate("wanne", "wann", "ADV", 12)];
        // An unknown term may adopt an unambiguous candidate's POS, but a
        // known noun term must never link to an adverb lemma.
        let unknown_decision = decide_candidate(None, "wanne", &wanne);
        assert_eq!(unknown_decision.reason, LinkReason::Linked);
        assert_eq!(
            unknown_decision.candidate.map(|entry| entry.lemma_key.as_str()),
            Some("wann")
        );

        let noun_term = decide_candidate(Some("noun"), "wanne", &wanne);
        assert_eq!(noun_term.reason, LinkReason::PosMismatch);
        assert!(noun_term.candidate.is_none());

        let raste = vec![candidate("raste", "rasen", "NOUN", 12)];
        assert_eq!(
            decide_candidate(Some("verb"), "raste", &raste).reason,
            LinkReason::PosMismatch
        );

        let unknown_tag = decide_candidate(Some("bogus"), "x", &wanne);
        assert_eq!(unknown_tag.reason, LinkReason::PosUnknown);
        assert!(unknown_tag.candidate.is_none());

        // An index row without any POS tag never authorises a provisional link.
        let untagged = vec![LemmaCandidate {
            surface_key: "häuser".into(),
            lemma_key: "haus".into(),
            lemma_display: "Haus".into(),
            pos: None,
            hits: 5,
        }];
        assert_eq!(
            decide_candidate(None, "häuser", &untagged).reason,
            LinkReason::PosUnknown
        );
    }

    #[test]
    fn picks_the_highest_matching_candidate_deterministically() {
        let entries = vec![
            candidate("häuser", "haus", "NOUN", 8),
            candidate("häuser", "häusern", "NOUN", 2),
        ];
        assert_eq!(
            select_candidate(Some("noun"), "häuser", &entries).map(|e| e.lemma_key.as_str()),
            Some("haus")
        );
        // Equal hits for different lemmas are ambiguous, never order-dependent.
        let tie = vec![
            candidate("x", "b", "NOUN", 5),
            candidate("x", "a", "NOUN", 5),
        ];
        assert_eq!(
            decide_candidate(Some("noun"), "x", &tie).reason,
            LinkReason::Ambiguous
        );
    }
}