//! Golden corpus for German sentence/token behavior: real-world sentence
//! shapes pinned as tests. Cases that fail document known limitations or
//! drive fixes in `text::sentences`, `text::tokenize`, and the separator
//! heuristics in `text_import`.

use wordbytes::services::split_into_pages;
use wordbytes::text::{find_separable_candidates, segment, segment_keys, split_sentences};

fn owned(text: &str) -> Vec<String> {
    split_sentences(text)
}

#[test]
fn abbreviations_do_not_split_sentences() {
    assert_eq!(
        owned("Das gilt z. B. für Häuser und Höfe. Es ist groß."),
        vec!["Das gilt z. B. für Häuser und Höfe.", "Es ist groß."]
    );
    assert_eq!(
        owned("Häuser bzw. Wohnungen stiegen. Sie fielen wieder."),
        vec!["Häuser bzw. Wohnungen stiegen.", "Sie fielen wieder."]
    );
    assert_eq!(
        owned("Dr. Müller kam herein. Er las die Zeitung."),
        vec!["Dr. Müller kam herein.", "Er las die Zeitung."]
    );
}

#[test]
fn dates_and_decimals_do_not_split_sentences() {
    assert_eq!(
        owned("Am 3. Mai kam er zu Besuch. Er blieb lange."),
        vec!["Am 3. Mai kam er zu Besuch.", "Er blieb lange."]
    );
    assert_eq!(
        owned("Das war im Jahr 2024. Dann kam Neues."),
        vec!["Das war im Jahr 2024.", "Dann kam Neues."]
    );
    assert_eq!(
        owned("Es kostete 3,50 Euro. Das war billig."),
        vec!["Es kostete 3,50 Euro.", "Das war billig."]
    );
    assert_eq!(
        owned("Es kostete 3.50 Euro. Das war billig."),
        vec!["Es kostete 3.50 Euro.", "Das war billig."]
    );
}

#[test]
fn dialogue_brackets_and_multiple_punctuation() {
    assert_eq!(
        owned("„Kommst du heute mit?“ fragte sie. Er nickte nur."),
        vec!["„Kommst du heute mit?“ fragte sie.", "Er nickte nur."]
    );
    assert_eq!(
        owned("Das Haus (es war schon alt.) stand leer. Es regnete."),
        vec!["Das Haus (es war schon alt.) stand leer.", "Es regnete."]
    );
    assert_eq!(
        owned("Er wartete… Dann kam sie. Wirklich?! Alle schwiegen."),
        vec![
            "Er wartete…",
            "Dann kam sie.",
            "Wirklich?!",
            "Alle schwiegen."
        ]
    );
}

#[test]
fn digit_start_and_capitalized_starts() {
    assert_eq!(
        owned("Er kam spät. 3 Männer warteten schon."),
        vec!["Er kam spät.", "3 Männer warteten schon."]
    );
}

#[test]
fn token_keys_cover_hyphenation_quotes_and_abbreviations() {
    assert_eq!(
        segment_keys("Die E-Mail-Adresse des Bundesligaspiels"),
        vec!["die", "e-mail-adresse", "des", "bundesligaspiels"]
    );
    assert_eq!(
        segment_keys("„Häuser“ sind groß."),
        vec!["häuser", "sind", "groß"]
    );
    assert_eq!(
        segment_keys("Das gilt z. B. für Häuser."),
        vec!["das", "gilt", "für", "häuser"]
    );
    let reconstructed: String = segment("„Häuser“ sind groß.")
        .iter()
        .map(|segment| segment.text.as_str())
        .collect();
    assert_eq!(reconstructed, "„Häuser“ sind groß.");
}

#[test]
fn hard_wrapped_hyphenation_is_rejoined_without_the_hyphen() {
    let text = "Die Häu-\nser waren groß und alt. Sie standen ruhig da.";
    let pages = split_into_pages(text, 150);
    let content = &pages[0].content;
    assert!(content.contains("Häuser"), "content: {content}");
    assert!(segment_keys(content).contains(&"häuser".to_string()));
}

#[test]
fn separable_candidates_in_main_and_subordinate_clauses() {
    let main = find_separable_candidates("Sie stand um sieben Uhr auf.", None, "stand");
    assert!(
        !main.is_empty(),
        "expected an aufstehen candidate, got: {main:?}"
    );
    assert!(main.iter().any(|candidate| candidate.prefix_key == "auf"));

    let subordinate = find_separable_candidates("Er sagte, er stehe um sieben auf.", None, "stehe");
    assert!(
        !subordinate.is_empty(),
        "expected an aufstehen candidate in subordinate clause"
    );
    assert!(subordinate
        .iter()
        .any(|candidate| candidate.prefix_key == "auf"));

    let distant = find_separable_candidates(
        "Er hörte mit der schweren Arbeit endlich auf.",
        None,
        "hörte",
    );
    assert!(distant
        .iter()
        .any(|candidate| candidate.prefix_key == "auf"));

    let none = find_separable_candidates("Sie stand am Fenster.", None, "stand");
    assert!(!none.iter().any(|candidate| candidate.prefix_key == "auf"));
}

#[test]
fn sharp_s_spelling_variant_is_a_known_limitation() {
    // KNOWN LIMITATION: "STRASSE" (all-caps spelling) does not normalize to
    // the same key as "Straße". Fixing this requires a key migration for
    // existing ß vocabulary, so it is pinned here rather than silently
    // diverging. See the executive audit.
    assert_eq!(
        segment_keys("Die Straße ist lang."),
        vec!["die", "straße", "ist", "lang"]
    );
    assert_eq!(
        segment_keys("Die STRASSE ist lang."),
        vec!["die", "strasse", "ist", "lang"]
    );
}
