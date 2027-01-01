//! Detection of separable verbs (trennbare Verben) in the clicked sentence.
//!
//! The module is pure Rust: it only proposes prefix/verb combinations. The
//! caller verifies the combined verb against the vocabulary.

use std::collections::{HashMap, HashSet};

use super::{normalize_key, tokenize_with_offsets, SegmentKind};

/// Hard limit for scanned word tokens in one direction.
const MAX_SCAN_WORD_TOKENS: usize = 25;

/// Separable prefixes from the standard list.
const SEPARABLE_PREFIXES: &[&str] = &[
    "ab",
    "an",
    "auf",
    "aus",
    "bei",
    "ein",
    "empor",
    "entgegen",
    "entlang",
    "fehl",
    "fest",
    "fort",
    "gegenüber",
    "heim",
    "her",
    "herab",
    "heran",
    "herauf",
    "heraus",
    "herbei",
    "herein",
    "herüber",
    "herum",
    "herunter",
    "hervor",
    "hin",
    "hinab",
    "hinauf",
    "hinaus",
    "hinein",
    "hintan",
    "hinterher",
    "hinüber",
    "hinunter",
    "hinweg",
    "hinzu",
    "los",
    "mit",
    "nach",
    "nieder",
    "vor",
    "voran",
    "voraus",
    "vorbei",
    "vorüber",
    "weg",
    "weiter",
    "wieder",
    "zu",
    "zurecht",
    "zurück",
    "zusammen",
    "zuvor",
];

const COORDINATORS: &[&str] = &["und", "aber", "oder", "denn", "sondern"];
const CONJUNCTIONS: &[&str] = &["als", "wie", "weil", "dass", "ob", "wenn"];
const ARTICLES: &[&str] = &[
    "der", "die", "das", "dem", "den", "des", "ein", "eine", "einem", "einen", "einer", "eines",
    "kein", "keine", "keinem", "keinen", "keiner", "keines",
];
const PRONOUNS: &[&str] = &[
    "ich", "du", "er", "sie", "es", "wir", "mir", "mich", "dir", "dich", "ihm", "ihn", "ihr",
    "ihnen", "sich", "uns", "euch", "man", "jemand", "niemand", "wer", "was",
];
const POSSESSIVE_STEMS: &[&str] = &["mein", "dein", "sein", "unser", "euer", "ihr"];
const PREPOSITIONS: &[&str] = &[
    "an", "auf", "aus", "bei", "bis", "durch", "für", "gegen", "in", "mit", "nach", "neben",
    "ohne", "seit", "über", "um", "unter", "von", "vor", "während", "wegen", "zu", "zwischen",
];

/// A proposed separable combination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub prefix_key: String,
    pub prefix_display: String,
    pub verb_key: String,
    pub verb_display: String,
    pub verb_token_index: usize,
    pub v2_index: usize,
    /// Surface form plus regular stem fallbacks such as `stehe` → `stehen`.
    pub verb_keys: Vec<String>,
}

#[derive(Debug, Clone)]
struct Token {
    text: String,
    lc: String,
    is_word: bool,
    is_capitalized: bool,
    is_punct: bool,
}

/// Finds plausible separable-verb candidates for the clicked token.
///
/// `clicked_index` is the token index inside the sentence (non-space tokens).
/// If it is missing or does not match `clicked_key`, the first occurrence of
/// the key is used.
pub fn find_candidates(
    sentence: &str,
    clicked_index: Option<usize>,
    clicked_key: &str,
) -> Vec<Candidate> {
    let (tokens, break_before) = tokenize(sentence);
    let Some(clicked_idx) = resolve_clicked_index(&tokens, clicked_index, clicked_key) else {
        return Vec::new();
    };
    let Some(clicked) = tokens.get(clicked_idx) else {
        return Vec::new();
    };
    if !clicked.is_word {
        return Vec::new();
    }

    if SEPARABLE_PREFIXES.contains(&clicked.lc.as_str()) {
        if !prefix_is_usable(&tokens, clicked_idx) {
            return Vec::new();
        }
        let verb_indices = collect_verbs_backward(&tokens, &break_before, clicked_idx);
        build_candidates(&tokens, &break_before, clicked_idx, &verb_indices)
    } else {
        if clicked.is_capitalized && clicked_idx != 0 {
            return Vec::new();
        }
        let Some(prefix_idx) = find_prefix_forward(&tokens, &break_before, clicked_idx) else {
            return Vec::new();
        };
        build_candidates(&tokens, &break_before, prefix_idx, &[clicked_idx])
    }
}

/// Checks whether the clicked token stands where a German imperative can:
/// as the first word of its sentence (leading quotes/brackets ignored), or
/// right after a clause-initial `und`/`jetzt` ("Und jetzt hör auf!").
///
/// On success returns the separable prefix that follows the token, if any:
/// `Some(Some(prefix))` for `Hör auf …`, `Some(None)` for a plain imperative
/// like `Kämm dir …`. Returns `None` when the token is not in imperative
/// position. Position alone never proves an imperative — callers verify the
/// rebuilt infinitive against the vocabulary.
pub fn find_imperative_prefix(
    sentence: &str,
    clicked_index: Option<usize>,
    clicked_key: &str,
) -> Option<Option<String>> {
    let (tokens, break_before) = tokenize(sentence);
    let clicked_idx = resolve_clicked_index(&tokens, clicked_index, clicked_key)?;
    let mut position = tokens.iter().position(|token| token.is_word)?;
    // Skip clause-initial connectors: "Und jetzt hör auf!"
    for _ in 0..2 {
        let token = &tokens[position];
        if token.is_word && (token.lc == "und" || token.lc == "jetzt") {
            position += tokens[position + 1..]
                .iter()
                .position(|next| next.is_word)?
                + 1;
        } else {
            break;
        }
    }
    if position != clicked_idx {
        return None;
    }
    match find_prefix_forward(&tokens, &break_before, clicked_idx) {
        Some(prefix_idx) => Some(Some(tokens[prefix_idx].lc.clone())),
        None => Some(None),
    }
}

fn build_candidates(
    tokens: &[Token],
    break_before: &HashSet<usize>,
    prefix_idx: usize,
    verb_indices: &[usize],
) -> Vec<Candidate> {
    let Some(prefix) = tokens.get(prefix_idx) else {
        return Vec::new();
    };
    let v2_index = clause_start(tokens, break_before, prefix_idx).saturating_add(1);
    let mut candidates = Vec::new();
    for &verb_idx in verb_indices {
        let Some(verb) = tokens.get(verb_idx) else {
            continue;
        };
        if !verb.is_word {
            continue;
        }
        candidates.push(Candidate {
            prefix_key: prefix.lc.clone(),
            prefix_display: prefix.text.clone(),
            verb_key: verb.lc.clone(),
            verb_display: verb.text.clone(),
            verb_token_index: verb_idx,
            v2_index,
            verb_keys: regular_verb_keys(&verb.lc),
        });
    }
    candidates
}

fn tokenize(sentence: &str) -> (Vec<Token>, HashSet<usize>) {
    let mut tokens = Vec::new();
    let mut break_before = HashSet::new();
    let mut pending_break = false;

    for token in tokenize_with_offsets(sentence) {
        if token.kind == SegmentKind::Space {
            if token.text.contains('\n') && !tokens.is_empty() {
                pending_break = true;
            }
            continue;
        }
        if pending_break {
            break_before.insert(tokens.len());
            pending_break = false;
        }
        let is_word = token.kind == SegmentKind::Word && token.key.is_some();
        let lc = token
            .key
            .clone()
            .unwrap_or_else(|| normalize_key(&token.text));
        tokens.push(Token {
            is_word,
            is_capitalized: token.text.chars().next().is_some_and(char::is_uppercase),
            is_punct: token.kind == SegmentKind::Punct,
            text: token.text,
            lc,
        });
    }
    (tokens, break_before)
}

fn resolve_clicked_index(
    tokens: &[Token],
    clicked_index: Option<usize>,
    clicked_key: &str,
) -> Option<usize> {
    if let Some(index) = clicked_index {
        if tokens
            .get(index)
            .is_some_and(|token| token.is_word && token.lc == clicked_key)
        {
            return Some(index);
        }
    }
    tokens
        .iter()
        .position(|token| token.is_word && token.lc == clicked_key)
}

fn find_prefix_forward(
    tokens: &[Token],
    break_before: &HashSet<usize>,
    clicked_idx: usize,
) -> Option<usize> {
    let pairs = comma_pairs(tokens);
    let mut index = clicked_idx + 1;
    let mut word_tokens = 0;
    while index < tokens.len() {
        if break_before.contains(&index) {
            break;
        }
        let token = &tokens[index];
        if token.is_word {
            word_tokens += 1;
            if word_tokens > MAX_SCAN_WORD_TOKENS {
                break;
            }
        }
        if token.is_punct {
            if is_clause_boundary(token) {
                break;
            }
            if token.text == "," {
                if is_coordinator(tokens.get(index + 1)) {
                    break;
                }
                if let Some(&other) = pairs.get(&index) {
                    if other > index {
                        index = other + 1;
                        if index < tokens.len() && break_before.contains(&index) {
                            break;
                        }
                        continue;
                    }
                }
                break;
            }
            index += 1;
            continue;
        }
        if token.is_word
            && SEPARABLE_PREFIXES.contains(&token.lc.as_str())
            && prefix_is_usable(tokens, index)
        {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn collect_verbs_backward(
    tokens: &[Token],
    break_before: &HashSet<usize>,
    prefix_idx: usize,
) -> Vec<usize> {
    let pairs = comma_pairs(tokens);
    let mut verbs = Vec::new();
    let mut word_tokens = 0;
    let mut index = prefix_idx;
    while index > 0 {
        if break_before.contains(&index) {
            break;
        }
        index -= 1;
        if break_before.contains(&(index + 1)) {
            break;
        }
        let token = &tokens[index];
        if token.is_word {
            word_tokens += 1;
            if word_tokens > MAX_SCAN_WORD_TOKENS {
                break;
            }
        }
        if token.is_punct {
            if is_clause_boundary(token) {
                break;
            }
            if token.text == "," {
                if let Some(&other) = pairs.get(&index) {
                    if other < index {
                        index = other;
                        continue;
                    }
                }
                break;
            }
            continue;
        }
        if is_eligible_verb(token, index) {
            verbs.push(index);
            if verbs.len() >= 4 {
                break;
            }
        }
    }
    verbs
}

fn is_eligible_verb(token: &Token, index: usize) -> bool {
    token.is_word
        && !is_article(token)
        && !is_pronoun(token)
        && !is_coordinator(Some(token))
        && !PREPOSITIONS.contains(&token.lc.as_str())
        && !SEPARABLE_PREFIXES.contains(&token.lc.as_str())
        && (!token.is_capitalized || index == 0)
}

fn prefix_is_usable(tokens: &[Token], prefix_idx: usize) -> bool {
    let Some(next) = tokens.get(prefix_idx + 1) else {
        return true;
    };
    if next.is_punct {
        return true;
    }
    if is_article(next) || is_pronoun(next) || next.is_capitalized {
        return false;
    }
    is_coordinator(Some(next))
        || CONJUNCTIONS.contains(&next.lc.as_str())
        || next.lc == "zu"
        || PREPOSITIONS.contains(&next.lc.as_str())
}

fn is_article(token: &Token) -> bool {
    ARTICLES.contains(&token.lc.as_str())
}

fn is_pronoun(token: &Token) -> bool {
    PRONOUNS.contains(&token.lc.as_str())
        || POSSESSIVE_STEMS
            .iter()
            .any(|stem| token.lc.starts_with(stem))
}

fn is_coordinator(token: Option<&Token>) -> bool {
    token.is_some_and(|token| COORDINATORS.contains(&token.lc.as_str()))
}

fn is_clause_boundary(token: &Token) -> bool {
    token.is_punct && matches!(token.text.as_str(), "." | ";" | "!" | "?" | ":" | "—" | "…")
}

fn comma_pairs(tokens: &[Token]) -> HashMap<usize, usize> {
    let commas: Vec<usize> = tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| token.is_punct && token.text == ",")
        .map(|(index, _)| index)
        .collect();
    let mut pairs = HashMap::new();
    for chunk in commas.chunks(2) {
        if let [open, close] = *chunk {
            pairs.insert(open, close);
            pairs.insert(close, open);
        }
    }
    pairs
}

fn clause_start(tokens: &[Token], break_before: &HashSet<usize>, index: usize) -> usize {
    let mut start = 0;
    for (position, token) in tokens.iter().enumerate().take(index) {
        if is_clause_boundary(token) || break_before.contains(&(position + 1)) {
            start = position + 1;
        }
    }
    start
}

fn regular_verb_keys(verb: &str) -> Vec<String> {
    let mut keys = vec![verb.to_string()];
    let mut push = |key: String| {
        if key != verb && key.chars().count() >= 4 && !keys.contains(&key) {
            keys.push(key);
        }
    };
    for suffix in [
        "ten", "te", "en", "st", "e", "t", "et", "est", "ete", "eten",
    ] {
        let Some(stem) = verb.strip_suffix(suffix) else {
            continue;
        };
        if stem.chars().count() < 2 {
            continue;
        }
        // Stems ending in -e take just -n: warte -> warten, arbeite -> arbeiten.
        let key = if stem.ends_with('e') {
            format!("{stem}n")
        } else {
            format!("{stem}en")
        };
        push(key);
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click(
        sentence: &str,
        occurrence: usize,
        clicked_key: &str,
        expected_verb: &str,
    ) -> Candidate {
        let (tokens, _) = tokenize(sentence);
        let mut seen = 0;
        let mut index = None;
        for (position, token) in tokens.iter().enumerate() {
            if token.is_word && token.lc == clicked_key {
                if seen == occurrence {
                    index = Some(position);
                    break;
                }
                seen += 1;
            }
        }
        let candidates = find_candidates(sentence, index, clicked_key);
        candidates
            .into_iter()
            .find(|candidate| candidate.verb_key == expected_verb)
            .unwrap_or_else(|| panic!("missing {expected_verb} in {sentence:?}"))
    }

    #[test]
    fn resolves_main_clause_from_verb_and_prefix() {
        let sentence = "Ich stehe um 7 Uhr auf.";
        let from_verb = click(sentence, 0, "stehe", "stehe");
        assert_eq!(from_verb.prefix_key, "auf");
        assert!(from_verb.verb_keys.contains(&"stehen".to_string()));

        let from_prefix = click(sentence, 0, "auf", "stehe");
        assert_eq!(from_prefix.verb_key, "stehe");
        assert!(from_prefix.verb_keys.contains(&"stehen".to_string()));
    }

    #[test]
    fn resolves_nachfeld_prefixes() {
        let sentence = "Er sieht heute besser aus als gestern.";
        let candidate = click(sentence, 0, "sieht", "sieht");
        assert_eq!(candidate.prefix_key, "aus");

        let sentence = "Ich fange jetzt an mit dem Buch.";
        let candidate = click(sentence, 0, "fange", "fange");
        assert_eq!(candidate.prefix_key, "an");
        assert!(candidate.verb_keys.contains(&"fangen".to_string()));
    }

    #[test]
    fn skips_embedded_relative_clauses() {
        let sentence = "Ich rufe den Mann, der gestern hier war, heute an.";
        let candidate = click(sentence, 0, "rufe", "rufe");
        assert_eq!(candidate.prefix_key, "an");
        assert_eq!(candidate.verb_key, "rufe");
    }

    #[test]
    fn stops_at_coordinated_main_clauses() {
        let sentence = "Ich stehe auf, und er geht raus.";
        let candidate = click(sentence, 0, "stehe", "stehe");
        assert_eq!(candidate.prefix_key, "auf");
        assert_eq!(candidate.verb_key, "stehe");

        let candidate = click(sentence, 0, "auf", "stehe");
        assert_eq!(candidate.verb_key, "stehe");
        assert!(!candidate.verb_keys.iter().any(|key| key.contains("raus")));
    }

    #[test]
    fn rejects_prepositions_before_determiners_and_nouns() {
        let sentence = "Das Buch liegt auf dem Tisch.";
        assert!(find_candidates(sentence, None, "liegt").is_empty());
        assert!(find_candidates(sentence, None, "auf").is_empty());
    }

    #[test]
    fn irregular_past_tense_keeps_its_surface_key_for_lemma_resolution() {
        let sentence = "Er stand um 7 Uhr auf.";
        let candidate = click(sentence, 0, "stand", "stand");
        assert_eq!(candidate.prefix_key, "auf");
        assert_eq!(candidate.verb_key, "stand");
        assert_eq!(candidate.verb_keys, ["stand"]);
    }

    #[test]
    fn unresolved_aux_combination_is_left_for_database_verification() {
        let sentence = "Ich bin heute weg.";
        let candidate = click(sentence, 0, "weg", "bin");
        assert_eq!(candidate.prefix_key, "weg");
        assert_eq!(candidate.verb_key, "bin");
    }

    #[test]
    fn newlines_are_hard_clause_boundaries() {
        let sentence = "Ich stehe hier\nauf.";
        assert!(find_candidates(sentence, None, "stehe").is_empty());
        assert!(find_candidates(sentence, None, "auf").is_empty());
    }

    #[test]
    fn imperative_position_accepts_sentence_initial_tokens() {
        // Separable imperative after an opening quote: » is token 0.
        let sentence = "»Hör auf zu fragen.«";
        assert_eq!(
            find_imperative_prefix(sentence, Some(1), "hör"),
            Some(Some("auf".to_string()))
        );
        // Plain imperative with no prefix following.
        let sentence = "»Kämm dir die Haare!«";
        assert_eq!(
            find_imperative_prefix(sentence, Some(1), "kämm"),
            Some(None)
        );
        // Imperative after clause-initial connectors.
        let sentence = "Und jetzt hör auf zu fragen.";
        assert_eq!(
            find_imperative_prefix(sentence, Some(2), "hör"),
            Some(Some("auf".to_string()))
        );
        let sentence = "Jetzt mach aber schnell.";
        assert_eq!(
            find_imperative_prefix(sentence, Some(1), "mach"),
            Some(None)
        );
    }

    #[test]
    fn imperative_position_rejects_mid_sentence_tokens() {
        let sentence = "Er kämmte sich die Haare.";
        assert_eq!(find_imperative_prefix(sentence, Some(1), "kämmte"), None);
        // Not even the first word: `und` itself is a connector, not a verb.
        let sentence = "Und dann kam er.";
        assert_eq!(find_imperative_prefix(sentence, Some(0), "und"), None);
        // A vocative name pushes the verb out of first position (accepted
        // limitation): the heuristic stays silent instead of guessing.
        let sentence = "Harry, komm her!";
        assert_eq!(find_imperative_prefix(sentence, Some(2), "komm"), None);
    }

    #[test]
    fn regular_verb_keys_cover_epenthetic_and_e_stems() {
        for (surface, base) in [
            ("arbeitet", "arbeiten"),
            ("arbeitest", "arbeiten"),
            ("arbeitete", "arbeiten"),
            ("arbeiteten", "arbeiten"),
            ("wartet", "warten"),
            ("redet", "reden"),
            ("öffnet", "öffnen"),
            ("findet", "finden"),
            ("regnet", "regnen"),
            ("macht", "machen"),
            ("spielt", "spielen"),
        ] {
            let keys = regular_verb_keys(surface);
            assert!(
                keys.iter().any(|key| key == base),
                "{surface} should rebuild {base}, got {keys:?}"
            );
            assert!(
                !keys.iter().any(|key| key.ends_with("een")),
                "{surface} must not produce broken keys, got {keys:?}"
            );
        }
    }

    #[test]
    fn stops_after_25_scanned_word_tokens() {
        let near = format!("Ich stehe {} auf.", vec!["wort"; 20].join(" "));
        assert!(!find_candidates(&near, None, "stehe").is_empty());

        let far = format!("Ich stehe {} auf.", vec!["wort"; 26].join(" "));
        assert!(find_candidates(&far, None, "stehe").is_empty());
    }
}
