//! Conservative guesses for verb bases the index may have missed.
//!
//! The reader regularly sees zu-infinitives (`anzurufen`, `aufzustehen`) and
//! separable participles (`eingekauft`, `zurückgekommen`) that neither the CSV
//! word list nor spaCy stores as their own entry. These helpers only rebuild
//! candidates; callers should show a suggestion only when the candidate really
//! exists in the vocabulary.

/// Returns plausible base verbs for a normalized word, zu-infinitives first.
///
/// `allow_participle` should be false for capitalized surfaces, so nouns such
/// as `Gehalt` are not mistaken for a `ge-` participle.
pub fn base_verb_candidates(word: &str, allow_participle: bool) -> Vec<String> {
    let word = word.trim();
    if word.chars().count() < 4 || word.chars().any(char::is_whitespace) {
        return Vec::new();
    }
    if let Some(base) = zu_infinitive_base(word) {
        return vec![base];
    }
    if allow_participle {
        if let Some(base) = ge_participle_base(word) {
            return vec![base];
        }
        if let Some(base) = general_participle_base(word) {
            return vec![base];
        }
    }
    Vec::new()
}

/// Rebuilds `anzurufen` → `anrufen` and `aufzustehen` → `aufstehen`.
fn zu_infinitive_base(word: &str) -> Option<String> {
    if !(word.ends_with("en") || word.ends_with('n')) {
        return None;
    }
    for (index, _) in word.match_indices("zu") {
        // A leading `zu` belongs to the word itself (`Zukunft`).
        if index == 0 {
            continue;
        }
        let base = format!("{}{}", &word[..index], &word[index + 2..]);
        if base.ends_with('n') && base.chars().count() >= 4 && base != word {
            return Some(base);
        }
    }
    None
}

/// Strong participles whose vowel/stem change defeats the regular rules.
/// Keys include the participial `ge-` so separable prefixes combine with them:
/// `auf` + `gestanden` → `aufstehen`.
const IRREGULAR_GE_PARTICIPLES: &[(&str, &str)] = &[
    ("gegangen", "gehen"),
    ("gekommen", "kommen"),
    ("gestanden", "stehen"),
    ("geblieben", "bleiben"),
    ("gefunden", "finden"),
    ("getroffen", "treffen"),
    ("gesehen", "sehen"),
    ("gelesen", "lesen"),
    ("gegeben", "geben"),
    ("geschrieben", "schreiben"),
    ("genommen", "nehmen"),
    ("gelassen", "lassen"),
    ("gegessen", "essen"),
    ("getrunken", "trinken"),
    ("gesprochen", "sprechen"),
    ("geworfen", "werfen"),
    ("gelaufen", "laufen"),
    ("gefahren", "fahren"),
    ("geschlafen", "schlafen"),
    ("getragen", "tragen"),
    ("gewaschen", "waschen"),
    ("geladen", "laden"),
    ("geschlagen", "schlagen"),
    ("gehalten", "halten"),
    ("gebeten", "bitten"),
    ("gelegen", "liegen"),
    ("gesessen", "sitzen"),
    ("getan", "tun"),
    ("gebracht", "bringen"),
    ("gedacht", "denken"),
    ("gewusst", "wissen"),
    ("gekannt", "kennen"),
    ("genannt", "nennen"),
    ("gefangen", "fangen"),
    ("geheißen", "heißen"),
    ("gelitten", "leiden"),
    ("geschnitten", "schneiden"),
    ("geschlossen", "schließen"),
    ("geschossen", "schießen"),
    ("genossen", "genießen"),
    ("gehoben", "heben"),
    ("geflogen", "fliegen"),
    ("gezogen", "ziehen"),
    ("geritten", "reiten"),
    ("gestiegen", "steigen"),
    ("getrieben", "treiben"),
    ("geschienen", "scheinen"),
    ("geschrien", "schreien"),
    ("geschwiegen", "schweigen"),
    ("gedrungen", "dringen"),
    ("gezwungen", "zwingen"),
    ("gesunken", "sinken"),
    ("gestorben", "sterben"),
    ("geholfen", "helfen"),
    ("gelungen", "gelingen"),
    ("gewonnen", "gewinnen"),
];

/// Rebuilds `eingekauft` → `einkaufen` and `aufgemacht` → `aufmachen`.
fn ge_participle_base(word: &str) -> Option<String> {
    if word.chars().count() < 5 {
        return None;
    }
    for (index, _) in word.match_indices("ge") {
        let prefix = &word[..index];
        let participial = &word[index..];
        if let Some((_, base)) = IRREGULAR_GE_PARTICIPLES
            .iter()
            .find(|(form, _)| *form == participial)
        {
            return Some(format!("{prefix}{base}"));
        }
        let stem = format!("{prefix}{}", &word[index + 2..]);
        // `gehen`, `gehören`, `gewinnen`… are infinitives, not participles.
        if stem.chars().count() < 4 || (index == 0 && stem.ends_with("en")) {
            continue;
        }
        if let Some(base) = participle_to_infinitive(&stem) {
            return Some(base);
        }
    }
    None
}

/// Rebuilds participles without `ge-`: inseparable prefixes
/// (`verkauft` → `verkaufen`, `erklärt` → `erklären`) and `-ieren`
/// verbs (`studiert` → `studieren`). Only lowercase surfaces reach this
/// fallback and the caller still verifies the candidate against Vocabulary.
fn general_participle_base(word: &str) -> Option<String> {
    if word.chars().count() < 5
        || word.starts_with("ge")
        || !word.chars().all(char::is_alphabetic)
        || !word.ends_with('t')
    {
        return None;
    }
    // Nominal derivations (lowercase OCR/edge cases such as `zukunft`) are
    // not participles. Real German nouns are capitalized and skip this path
    // anyway.
    const NOMINAL_SUFFIXES: &[&str] = &[
        "ung", "heit", "keit", "schaft", "kunft", "tion", "tät", "nis", "tum", "ling", "chen",
        "lein", "ismus", "ik", "ur",
    ];
    if NOMINAL_SUFFIXES.iter().any(|suffix| word.ends_with(suffix)) {
        return None;
    }
    let stem = word.strip_suffix("et").or_else(|| word.strip_suffix('t'))?;
    if stem.chars().count() < 3 {
        return None;
    }
    let base = format!("{stem}en");
    (base != word).then_some(base)
}

fn participle_to_infinitive(stem: &str) -> Option<String> {
    if stem.ends_with("en") {
        Some(stem.to_string())
    } else if let Some(stripped) = stem.strip_suffix("et") {
        Some(format!("{stripped}en"))
    } else {
        stem.strip_suffix('t')
            .map(|stripped| format!("{stripped}en"))
    }
}

/// Rebuilds infinitive candidates from an imperative stem (`hör` → `hören`,
/// `warte` → `warten`, `gib` → `geben`, `nimm` → `nehmen`).
///
/// The du-imperative is the bare present stem, optionally with `-e`. Strong
/// verbs change their vowel (`geben` → `gib`, `lesen` → `lies`), so those
/// reversions are offered too. Callers must gate this on sentence position
/// (imperatives stand first in their clause) and verify the candidate
/// against the vocabulary: the guesses alone are far too ambiguous, since
/// any sentence-initial noun looks similar. The word is the normalized
/// (lowercase) lookup key.
pub fn imperative_base_candidates(word: &str) -> Vec<String> {
    let word = word.trim();
    let count = word.chars().count();
    if !(2..=9).contains(&count) || !word.chars().all(char::is_alphabetic) {
        return Vec::new();
    }
    let mut candidates: Vec<String> = Vec::new();
    let mut push = |candidate: String| {
        if candidate != word && candidate.chars().count() >= 3 && !candidates.contains(&candidate) {
            candidates.push(candidate);
        }
    };
    // Irregular imperatives the suffix rules cannot rebuild.
    match word {
        "nimm" => push("nehmen".to_string()),
        "sei" => push("sein".to_string()),
        "tu" => push("tun".to_string()),
        _ => {}
    }
    // Optional final -e: warte → warten, werde → werden.
    let stripped = word.strip_suffix('e');
    if let Some(stem) = stripped {
        if stem.chars().count() >= 2 {
            push(format!("{stem}en"));
        }
    }
    // Bare stem: hör → hören, mach → machen, geh → gehen.
    push(format!("{word}en"));
    // Vowel-final stems take just -n: sei → sein (above), tu → tun (above).
    if word
        .chars()
        .last()
        .is_some_and(|last| "aeiouäöü".contains(last))
    {
        push(format!("{word}n"));
    }
    // Strong-verb vowel reversions: gib → geben, lies → lesen, sieh → sehen.
    for base in [word, stripped.unwrap_or(word)] {
        if let Some(pos) = base.find("ie") {
            push(format!("{}e{}en", &base[..pos], &base[pos + 2..]));
        }
        if let Some(pos) = base.find('i') {
            push(format!("{}e{}en", &base[..pos], &base[pos + 1..]));
        }
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidates(word: &str) -> Vec<String> {
        base_verb_candidates(word, true)
    }

    fn assert_candidate(word: &str, expected: &str) {
        assert_eq!(candidates(word), vec![expected.to_string()], "word: {word}");
    }

    #[test]
    fn strips_zu_from_infinitives() {
        assert_candidate("anzurufen", "anrufen");
        assert_candidate("aufzustehen", "aufstehen");
        assert_candidate("mitzubringen", "mitbringen");
        assert_candidate("weiterzugehen", "weitergehen");
        assert_candidate("zuzuhören", "zuhören");
        assert_candidate("herumzulungern", "herumlungern");
        assert_candidate("herumzuwandern", "herumwandern");
    }

    #[test]
    fn rebuilds_separable_participle_bases() {
        assert_candidate("eingekauft", "einkaufen");
        assert_candidate("aufgemacht", "aufmachen");
        assert_candidate("zurückgekommen", "zurückkommen");
    }

    #[test]
    fn rebuilds_plain_participle_bases() {
        assert_candidate("gemacht", "machen");
        assert_candidate("gearbeitet", "arbeiten");
        assert_candidate("geöffnet", "öffnen");
    }

    #[test]
    fn rebuilds_strong_ge_participles_and_separable_prefixed_ones() {
        for (surface, base) in [
            ("gelesen", "lesen"),
            ("gesehen", "sehen"),
            ("gegeben", "geben"),
            ("gefunden", "finden"),
            ("getroffen", "treffen"),
            ("geschrieben", "schreiben"),
            ("genommen", "nehmen"),
            ("geblieben", "bleiben"),
            ("gegessen", "essen"),
            ("getrunken", "trinken"),
            ("gesprochen", "sprechen"),
            ("aufgestanden", "aufstehen"),
            ("mitgegangen", "mitgehen"),
            ("zurückgeblieben", "zurückbleiben"),
        ] {
            assert_candidate(surface, base);
        }
    }

    #[test]
    fn rebuilds_particibles_without_ge_prefix() {
        for (surface, base) in [
            ("verkauft", "verkaufen"),
            ("erklärt", "erklären"),
            ("bezahlt", "bezahlen"),
            ("erzählt", "erzählen"),
            ("versucht", "versuchen"),
            ("studiert", "studieren"),
            ("probiert", "probieren"),
            ("arbeitet", "arbeiten"),
            ("wartet", "warten"),
        ] {
            assert_candidate(surface, base);
        }
    }

    #[test]
    fn leaves_infinitives_and_nouns_alone() {
        assert!(candidates("gehen").is_empty());
        assert!(candidates("gehören").is_empty());
        assert!(candidates("gewinnen").is_empty());
        assert!(candidates("zukunft").is_empty());
        assert!(candidates("haus").is_empty());
    }

    #[test]
    fn capitalized_words_skip_the_participle_fallback() {
        assert!(base_verb_candidates("gehalt", false).is_empty());
        assert!(base_verb_candidates("Gehalt", false).is_empty());
        // zu-infinitives still work when the surface is not capitalized.
        assert_eq!(
            base_verb_candidates("anzurufen", false),
            vec!["anrufen".to_string()]
        );
    }

    #[test]
    fn rebuilds_regular_imperative_stems() {
        for (surface, base) in [
            ("hör", "hören"),
            ("mach", "machen"),
            ("komm", "kommen"),
            ("kämm", "kämmen"),
            ("fahr", "fahren"),
            ("steh", "stehen"),
            ("geh", "gehen"),
            ("warte", "warten"),
            ("öffne", "öffnen"),
            ("komme", "kommen"),
            ("werde", "werden"),
            ("antworte", "antworten"),
        ] {
            let candidates = imperative_base_candidates(surface);
            assert!(
                candidates.iter().any(|c| c == base),
                "{surface} should rebuild {base}, got {candidates:?}"
            );
            assert!(
                !candidates.iter().any(|c| c == surface),
                "{surface} must not offer itself"
            );
        }
    }

    #[test]
    fn rebuilds_strong_and_irregular_imperatives() {
        for (surface, base) in [
            ("gib", "geben"),
            ("lies", "lesen"),
            ("sieh", "sehen"),
            ("hilf", "helfen"),
            ("sprich", "sprechen"),
            ("iss", "essen"),
            ("wirf", "werfen"),
            ("sei", "sein"),
            ("tu", "tun"),
            ("hab", "haben"),
            ("nimm", "nehmen"),
        ] {
            let candidates = imperative_base_candidates(surface);
            assert!(
                candidates.first().is_some_and(|c| c == base)
                    || candidates.iter().any(|c| c == base),
                "{surface} should rebuild {base}, got {candidates:?}"
            );
        }
        // The irregular rebuilds come first, before the suffix guesses.
        assert_eq!(imperative_base_candidates("nimm")[0], "nehmen");
        assert_eq!(imperative_base_candidates("sei")[0], "sein");
    }

    #[test]
    fn imperative_candidates_reject_unusual_shapes() {
        assert!(imperative_base_candidates("a").is_empty());
        assert!(imperative_base_candidates("kindergarten").is_empty());
        assert!(imperative_base_candidates("abc123").is_empty());
        assert!(imperative_base_candidates("zwei worte").is_empty());
        assert!(imperative_base_candidates("").is_empty());
    }

    #[test]
    fn ge_infinitives_stay_silent() {
        assert!(candidates("gehören").is_empty());
        assert!(candidates("gebieten").is_empty());
        assert!(candidates("gestehen").is_empty());
        assert!(candidates("gewinnen").is_empty());
        assert!(candidates("gehen").is_empty());
        assert!(candidates("geht").is_empty());
    }
}
