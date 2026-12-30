//! German grammar catalog and sentence-level grammar detection.
//!
//! The catalog (`grammar_catalog.json`) is embedded at compile time. Each
//! topic can carry a small match spec; [`detect_grammar`] runs those specs
//! over the tokens of one sentence and returns the best ranked "likely
//! matches" for the reader word panel.

use std::sync::OnceLock;

use serde::Deserialize;

use crate::text::segment;

const CATALOG_JSON: &str = include_str!("../grammar_catalog.json");

/// Maximum number of grammar chips shown for one sentence.
pub const MAX_MATCHES: usize = 3;

#[derive(Debug, Deserialize)]
pub struct Catalog {
    pub version: u32,
    pub topics: Vec<Topic>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Topic {
    pub slug: String,
    pub title: String,
    pub level: String,
    pub level_rank: u32,
    pub order: u32,
    pub pattern: String,
    #[serde(rename = "use", default)]
    pub use_lines: Vec<String>,
    #[serde(default)]
    pub formation: Vec<String>,
    #[serde(default)]
    pub examples: Vec<Example>,
    #[serde(default)]
    pub watch_out: Option<String>,
    #[serde(default)]
    pub related: Vec<String>,
    #[serde(default)]
    pub tables: Vec<Table>,
    #[serde(default, rename = "match")]
    pub match_spec: Option<MatchSpec>,
}

/// One overview table shown on a topic page.
#[derive(Debug, Clone, Deserialize)]
pub struct Table {
    #[serde(default)]
    pub title: String,
    pub headers: Vec<String>,
    #[serde(default)]
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Example {
    pub text: String,
    pub plain: String,
    #[serde(default)]
    pub highlight: Option<String>,
    pub gloss: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MatchSpec {
    pub confidence: f32,
    #[serde(default)]
    pub rules: Vec<Rule>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Rule {
    Word {
        words: Vec<String>,
    },
    Sequence {
        parts: Vec<Vec<String>>,
        #[serde(default = "default_window")]
        window: usize,
    },
    Aux {
        aux: Vec<String>,
        tail: TailKind,
        #[serde(default = "default_window")]
        window: usize,
    },
    AuxParticipleWord {
        aux: Vec<String>,
        words: Vec<String>,
        #[serde(default = "default_window")]
        window: usize,
    },
    Participle,
    DoubleInfinitive {
        aux: Vec<String>,
    },
    Suffix {
        suffixes: Vec<String>,
        min_len: usize,
        #[serde(default)]
        exclude: Vec<String>,
    },
    Prefix {
        prefixes: Vec<String>,
    },
    StartWord {
        words: Vec<String>,
    },
    YesNoQuestion,
    ZuInfinitive,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TailKind {
    Participle,
    Infinitive,
}

fn default_window() -> usize {
    12
}

/// One grammar chip for the word panel, ready for the template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrammarMatchView {
    pub slug: String,
    pub title: String,
    pub level: String,
    pub pattern: String,
    /// Matched text from the sentence (the evidence for the chip).
    pub evidence: String,
    /// 0..=100; >= 80 is shown as a solid match, below as "likely".
    pub confidence: u8,
    pub solid: bool,
    /// Link to the topic notes.
    pub url: String,
}

/// The clicked sentence with the highest-ranked match highlighted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrammarSentenceView {
    pub before: String,
    pub matched: String,
    pub after: String,
}

pub fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(CATALOG_JSON).expect("embedded grammar catalog is valid JSON")
    })
}

pub fn topic(slug: &str) -> Option<&'static Topic> {
    catalog().topics.iter().find(|t| t.slug == slug)
}

/// Token used by the matcher: normalized key folded for ß, original surface
/// text, and byte offsets in the sentence.
#[derive(Debug, Clone)]
struct Token {
    key: String,
    text: String,
    start: usize,
    end: usize,
}

impl Token {
    fn starts_lowercase(&self) -> bool {
        self.text.chars().next().is_some_and(char::is_lowercase)
    }
}

fn fold_key(key: &str) -> String {
    key.replace('ß', "ss")
}

fn tokenize(sentence: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut offset = 0usize;
    for seg in segment(sentence) {
        let len = seg.text.len();
        if let Some(key) = seg.key {
            tokens.push(Token {
                key: fold_key(&key),
                text: seg.text.clone(),
                start: offset,
                end: offset + len,
            });
        }
        offset += len;
    }
    tokens
}

// --------------------------------------------------------------- morphology

const W_QUESTION_WORDS: &[&str] = &[
    "wer", "wie", "was", "wo", "wohin", "woher", "wann", "warum", "weshalb", "wieso",
    "welcher", "welche", "welches", "welchem", "welchen", "wem", "wen", "wessen",
];

/// Lowercase words ending in -en/-t that look like a participle but usually
/// are not (common infinitives/finite forms/adjectives starting with a
/// prefix that also appears on participles).
const PARTICIPLE_STOP: &[&str] = &[
    "gegen", "gestern", "gerade", "gerades", "genug", "genau", "genaue", "genauen",
    "gesund", "gesunde", "gesunden", "gesamt", "gesamte", "gesamten", "gemeinsam",
    "gemeinsame", "gemeinsamen", "gewiss", "gewisse", "gewissen", "gegenüber", "gelegentlich",
    "gehen", "gehst", "geht", "gehe", "gehören", "gehöre", "gehörst", "gehört", "gelingen",
    "gelingt", "genießen", "geniesse", "geniesst", "geschehen", "geschieht", "gewinnen",
    "gewinne", "gewinnst", "gewinnt", "gewöhnen", "gewöhnst", "gewöhnt", "gelten", "gelte",
    "gilt", "giltst", "gilt", "gebären", "gebäre", "gebärt", "gebieten", "gebiete", "gebietet",
    "gedeihen", "gedeiht", "gestehen", "gestehst", "gesteht", "genesen", "genest",
    "gefalle", "gefällst", "gefällt", "gehörte", "gehörten", "gehört",
    "beiden", "beide", "beider", "bereits", "bereit", "bereite", "bereiten", "besser", "bessere",
    "besseren", "besten", "beste", "bester", "bestes", "bestem", "besteht", "bestehen",
    "bestehe", "bestand", "bestanden", "bevor", "betragen", "beträgt", "betreffen", "betrifft",
    "betroffene", "betroffenen", "entweder", "entstehen", "entsteht", "entstehe", "enthalten",
    "enthält", "enthalte", "entsprechen", "entspricht", "entsprechend", "entsprechende",
    "entsprechenden", "ersten", "erste", "erster", "erstes", "erstem", "erhalten", "erhält",
    "erhalte", "ergeben", "ergibt", "erwarten", "erwartet", "erwartete", "erwarten",
    "verstehen", "versteht", "verstehe", "vergleich", "vergleichen", "vergleicht", "vergleichbar",
    "vergessen", "vergisst", "verlassen", "verlässt", "verlange", "verlangt", "verlangen",
    "verbinden", "verbindet", "verbunden", "verbunden", "verbessere", "verbessert",
    "verbessern", "verändern", "verändert", "verändern", "vorkommen", "vorkommt", "vorstellen",
    "vorstellt", "vorhanden", "vorliegen", "vorliegt", "vorgesehen", "verschieden", "verschiedene",
    "verschiedenen", "verschiedenem", "vergangen", "vergangene", "vergangenen",
    "zerstören", "zerstört", "zusammen", "zurück", "zuerst",
    // Common infinitives (and infinitive/participle-identical strong verbs)
    // that the inseparable-prefix heuristic would otherwise read as a
    // participle after an auxiliary (… werden mehr Geld bekommen).
    "bekommen", "beschreiben", "verstehen", "vergessen", "verlassen", "betreiben",
    "bewerben", "besitzen", "bestehen", "behalten", "erhalten", "entstehen", "empfehlen",
    "bedürfen", "bewegen", "beweisen", "bemerken", "benutzen", "beschweren", "bewundern",
    "vergleichen", "verkaufen", "verlieren", "vermeiden", "versuchen", "verändern",
    "verwenden", "erzählen", "erklären", "entwickeln", "entscheiden", "erreichen",
    "erinnern", "erleichtern", "ermöglichen", "erwarten", "verhindern", "verbessern",
    "vorbereiten", "verschieben", "versprechen", "übernehmen", "überlegen", "übersetzen",
];

const GE_INFINITIVE_STOP: &[&str] = &[
    "gehen", "gehören", "gehöre", "gehörst", "gehört", "gehören", "gelingen", "gelingt",
    "genießen", "geniesse", "geniesst", "geschehen", "geschieht", "gewinnen", "gewinne",
    "gewinnst", "gewinnt", "gewöhnen", "gewöhnst", "gewöhnt", "gelten", "gelte", "gilt",
    "giltst", "gebären", "gebäre", "gebärt", "gebieten", "gebiete", "gebietet", "gedeihen",
    "gedeiht", "gestehen", "gestehst", "gesteht", "genesen", "genest", "gegen", "gestern",
    "gerade", "gesund", "gesunde", "gesunden", "gesamt", "gesamte", "gesamten", "gemeinsam",
    "gemeinsame", "gemeinsamen", "genug", "genau", "genaue", "genauen", "gewiss", "gewisse",
    "gewissen", "gelegentlich", "gefalle", "gefällst", "gefällt", "geht", "gehe", "gehst",
];

const INFINITIVE_STOP: &[&str] = &[
    "eben", "gegen", "wegen", "neben", "seit", "über", "unter", "wieder", "aber", "oder",
    "dieser", "jener", "welcher", "welchen", "welchem", "welches", "welche", "beiden", "anderen",
    "ersten", "letzten", "eigenen", "neuen", "alten", "kleinen", "großen", "guten", "besten",
    "meisten", "vielen", "wenigen", "einigen", "manchen", "allen", "diesen", "dessen", "deren",
    "deinen", "meinen", "seinen", "ihren", "unseren", "euren", "keinen", "keinem", "keiner",
    "deinem", "meinem", "seinem", "ihrem", "unserem", "einem", "einen", "einer", "eines", "einem",
    "werden", "haben", "sind", "können", "müssen", "dürfen", "sollen", "wollen", "möchten",
    "wurden", "hatten", "waren", "worden", "geworden", "zusammen", "zurück",
];

fn is_participle_like(token: &Token) -> bool {
    if !token.starts_lowercase() {
        return false;
    }
    let key = token.key.as_str();
    let len = key.chars().count();
    if len < 5 {
        return false;
    }
    if PARTICIPLE_STOP.contains(&key) {
        return false;
    }
    let ends_t = key.ends_with('t');
    let ends_en = key.ends_with("en");
    if !(ends_t || ends_en) {
        return false;
    }
    if key.starts_with("ge") {
        return !GE_INFINITIVE_STOP.contains(&key);
    }
    const INSEPARABLE: &[&str] = &["be", "emp", "ent", "er", "ver", "zer", "miss", "wider"];
    if INSEPARABLE.iter().any(|prefix| key.starts_with(prefix)) && len >= 6 {
        return true;
    }
    // Separable verbs keep ge- between prefix and stem: eingekauft,
    // aufgestanden, zurückgekommen, mitgebracht.
    key.contains("ge") && len >= 7
}

fn is_infinitive_like(token: &Token) -> bool {
    if !token.starts_lowercase() {
        return false;
    }
    let key = token.key.as_str();
    let len = key.chars().count();
    if len < 4 {
        return false;
    }
    if INFINITIVE_STOP.contains(&key) {
        return false;
    }
    key.ends_with("en") || key.ends_with("ern") || key.ends_with("eln")
}

fn matches_any(key: &str, words: &[String]) -> bool {
    words.iter().any(|word| word == key)
}

// ------------------------------------------------------------------- rules

type Span = (usize, usize);

fn matches_word(tokens: &[Token], words: &[String]) -> Option<Span> {
    tokens
        .iter()
        .position(|token| matches_any(&token.key, words))
        .map(|index| (index, index))
}

fn matches_start_word(tokens: &[Token], words: &[String]) -> Option<Span> {
    let first = tokens.first()?;
    matches_any(&first.key, words).then_some((0, 0))
}

fn matches_sequence(tokens: &[Token], parts: &[Vec<String>], window: usize) -> Option<Span> {
    let mut first_index: Option<usize> = None;
    let mut last_index = 0usize;
    let mut search_from = 0usize;
    for part in parts {
        if part.is_empty() {
            continue;
        }
        let mut found = None;
        let limit = match first_index {
            Some(first) => (first + window).min(tokens.len()),
            None => tokens.len(),
        };
        for index in search_from..limit {
            if matches_any(&tokens[index].key, part) {
                found = Some(index);
                break;
            }
        }
        let index = found?;
        if first_index.is_none() {
            first_index = Some(index);
        }
        last_index = index;
        search_from = index + 1;
    }
    first_index.map(|first| (first, last_index))
}

fn matches_aux(tokens: &[Token], aux: &[String], tail: TailKind, window: usize) -> Option<Span> {
    let is_tail = |token: &Token| match tail {
        TailKind::Participle => is_participle_like(token),
        TailKind::Infinitive => is_infinitive_like(token),
    };
    for (index, token) in tokens.iter().enumerate() {
        if !matches_any(&token.key, aux) {
            continue;
        }
        let end = (index + 1 + window).min(tokens.len());
        for next in (index + 1)..end {
            if is_tail(&tokens[next]) {
                return Some((index, next));
            }
        }
        // Subordinate clause order: participle/infinitive before the
        // auxiliary (… gespielt habe / … kommen wird).
        let start = index.saturating_sub(3);
        for before in (start..index).rev() {
            if is_tail(&tokens[before]) {
                return Some((before, index));
            }
        }
    }
    None
}

fn matches_aux_participle_word(
    tokens: &[Token],
    aux: &[String],
    words: &[String],
    window: usize,
) -> Option<Span> {
    for (index, token) in tokens.iter().enumerate() {
        if !matches_any(&token.key, aux) {
            continue;
        }
        let limit = (index + window).min(tokens.len());
        let Some(participle_index) = ((index + 1)..limit)
            .find(|&next| is_participle_like(&tokens[next]))
        else {
            continue;
        };
        if let Some(word_index) = ((participle_index + 1)..limit)
            .find(|&next| matches_any(&tokens[next].key, words))
        {
            return Some((index, word_index));
        }
    }
    None
}

fn matches_double_infinitive(tokens: &[Token], aux: &[String]) -> Option<Span> {
    for (index, token) in tokens.iter().enumerate() {
        if !matches_any(&token.key, aux) {
            continue;
        }
        let limit = (index + 4).min(tokens.len());
        let mut first = None;
        for next in (index + 1)..limit {
            if is_infinitive_like(&tokens[next]) {
                if let Some(first_index) = first {
                    return Some((first_index, next));
                }
                first = Some(next);
            }
        }
    }
    None
}

fn matches_suffix(
    tokens: &[Token],
    suffixes: &[String],
    min_len: usize,
    exclude: &[String],
) -> Option<Span> {
    tokens
        .iter()
        .enumerate()
        .find(|(_, token)| {
            token.key.chars().count() >= min_len
                && !exclude.iter().any(|word| word == &token.key)
                && suffixes.iter().any(|suffix| token.key.ends_with(suffix))
        })
        .map(|(index, _)| (index, index))
}

fn matches_prefix(tokens: &[Token], prefixes: &[String]) -> Option<Span> {
    tokens
        .iter()
        .enumerate()
        .find(|(_, token)| prefixes.iter().any(|prefix| token.key.starts_with(prefix)))
        .map(|(index, _)| (index, index))
}

fn matches_yes_no_question(tokens: &[Token], sentence: &str) -> Option<Span> {
    if tokens.is_empty() || !sentence.trim_end().ends_with('?') {
        return None;
    }
    let first = tokens.first()?.key.as_str();
    if W_QUESTION_WORDS.contains(&first) {
        return None;
    }
    Some((0, tokens.len() - 1))
}

fn matches_zu_infinitive(tokens: &[Token]) -> Option<Span> {
    for (index, token) in tokens.iter().enumerate() {
        if token.key == "zu" {
            let limit = (index + 3).min(tokens.len());
            if let Some(next) = ((index + 1)..limit).find(|&i| is_infinitive_like(&tokens[i])) {
                return Some((index, next));
            }
        }
        // Separable verb with zu inside: einzukaufen, aufzustehen, anzurufen.
        if token.key.ends_with("en")
            && token.key.contains("zu")
            && !token.key.starts_with("zu")
            && token.key.chars().count() >= 6
            && is_infinitive_like(token)
        {
            return Some((index, index));
        }
    }
    None
}

fn match_rule(rule: &Rule, tokens: &[Token], sentence: &str) -> Option<Span> {
    match rule {
        Rule::Word { words } => matches_word(tokens, words),
        Rule::Sequence { parts, window } => matches_sequence(tokens, parts, *window),
        Rule::Aux { aux, tail, window } => matches_aux(tokens, aux, *tail, *window),
        Rule::AuxParticipleWord { aux, words, window } => {
            matches_aux_participle_word(tokens, aux, words, *window)
        }
        Rule::Participle => tokens
            .iter()
            .position(is_participle_like)
            .map(|index| (index, index)),
        Rule::DoubleInfinitive { aux } => matches_double_infinitive(tokens, aux),
        Rule::Suffix { suffixes, min_len, exclude } => {
            matches_suffix(tokens, suffixes, *min_len, exclude)
        }
        Rule::Prefix { prefixes } => matches_prefix(tokens, prefixes),
        Rule::StartWord { words } => matches_start_word(tokens, words),
        Rule::YesNoQuestion => matches_yes_no_question(tokens, sentence),
        Rule::ZuInfinitive => matches_zu_infinitive(tokens),
    }
}

// ------------------------------------------------------------------ detect

/// Raw detector hit before truncation to the panel's chip list.
#[derive(Debug, Clone)]
pub struct RawMatch {
    pub slug: String,
    pub title: String,
    pub level: String,
    pub pattern: String,
    pub confidence: f32,
    pub span_start: usize,
    pub span_end: usize,
    pub before: String,
    pub evidence: String,
    pub after: String,
}

fn raw_to_view(raw: RawMatch) -> GrammarMatchView {
    let confidence = (raw.confidence * 100.0).round().clamp(0.0, 100.0) as u8;
    GrammarMatchView {
        slug: raw.slug.clone(),
        title: raw.title,
        level: raw.level,
        pattern: raw.pattern,
        evidence: raw.evidence,
        confidence,
        solid: raw.confidence >= 0.8,
        url: format!("/grammar/{}", raw.slug),
    }
}

/// Runs every catalog topic spec over the sentence and returns ranked
/// matches (highest confidence first, at most [`MAX_MATCHES`]).
pub fn detect_grammar(sentence: &str) -> Vec<GrammarMatchView> {
    detect_raw(sentence)
        .into_iter()
        .take(MAX_MATCHES)
        .map(raw_to_view)
        .collect()
}

/// Panel bundle: the chip list plus the sentence split around the
/// top-ranked match for highlighting.
pub fn detect_grammar_for_panel(
    sentence: &str,
) -> (Vec<GrammarMatchView>, Option<GrammarSentenceView>) {
    let mut raw = detect_raw(sentence);
    let highlight = raw.first().map(|top| GrammarSentenceView {
        before: top.before.clone(),
        matched: top.evidence.clone(),
        after: top.after.clone(),
    });
    raw.truncate(MAX_MATCHES);
    (raw.into_iter().map(raw_to_view).collect(), highlight)
}

/// The clicked sentence with the top-ranked match highlighted.
pub fn detect_sentence_highlight(sentence: &str) -> Option<GrammarSentenceView> {
    detect_raw(sentence).into_iter().next().map(|raw| GrammarSentenceView {
        before: raw.before,
        matched: raw.evidence,
        after: raw.after,
    })
}

/// All topic hits sorted by confidence; not truncated.
pub fn detect_raw(sentence: &str) -> Vec<RawMatch> {
    let sentence = sentence.trim();
    if sentence.is_empty() {
        return Vec::new();
    }
    let tokens = tokenize(sentence);
    if tokens.is_empty() {
        return Vec::new();
    }
    let mut matches: Vec<RawMatch> = Vec::new();
    for topic in &catalog().topics {
        let Some(spec) = &topic.match_spec else {
            continue;
        };
        let mut best: Option<Span> = None;
        for rule in &spec.rules {
            if let Some(span) = match_rule(rule, &tokens, sentence) {
                let replace = match best {
                    Some((start, end)) => (span.1 - span.0) > (end - start),
                    None => true,
                };
                if replace {
                    best = Some(span);
                }
            }
        }
        let Some((start, end)) = best else {
            continue;
        };
        let byte_start = tokens[start].start;
        let byte_end = tokens[end].end;
        matches.push(RawMatch {
            slug: topic.slug.clone(),
            title: topic.title.clone(),
            level: topic.level.clone(),
            pattern: topic.pattern.clone(),
            confidence: spec.confidence,
            span_start: start,
            span_end: end,
            before: sentence[..byte_start].to_string(),
            evidence: sentence[byte_start..byte_end].to_string(),
            after: sentence[byte_end..].to_string(),
        });
    }
    matches.sort_by(|left, right| {
        right
            .confidence
            .partial_cmp(&left.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                (right.span_end - right.span_start).cmp(&(left.span_end - left.span_start))
            })
            .then_with(|| left.slug.cmp(&right.slug))
    });
    matches
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slugs(sentence: &str) -> Vec<String> {
        detect_raw(sentence).into_iter().map(|m| m.slug).collect()
    }

    fn has(sentence: &str, slug: &str) -> bool {
        slugs(sentence).iter().any(|s| s == slug)
    }

    #[test]
    fn embedded_catalog_parses_with_topics_and_match_specs() {
        let catalog = catalog();
        assert!(catalog.topics.len() > 150);
        assert!(catalog.version >= 2);
        let with_specs = catalog.topics.iter().filter(|t| t.match_spec.is_some()).count();
        assert!(with_specs >= 80, "expected many topics with match specs, got {with_specs}");
        for topic in &catalog.topics {
            assert!(!topic.slug.is_empty());
            assert!(!topic.title.is_empty());
            assert!(topic.examples.iter().all(|e| !e.gloss.is_empty()));
        }
    }

    #[test]
    fn empty_or_punctuation_only_sentence_has_no_matches() {
        assert!(detect_grammar("").is_empty());
        assert!(detect_grammar("   ").is_empty());
        assert!(detect_grammar("Hallo.").is_empty() || !detect_grammar("Hallo.").iter().any(|m| m.confidence > 0));
    }

    #[test]
    fn subordinate_clause_connectors_match() {
        assert!(has("Ich bleibe zu Hause, weil ich krank bin.", "nebensaetze-weil-wenn-dass"));
        assert!(has("Ich bleibe zu Hause, obwohl ich gesund bin.", "kausale-konzessive-nebensaetze"));
    }

    #[test]
    fn perfekt_with_haben_and_sein_match() {
        assert!(has("Ich habe gestern Fußball gespielt.", "perfekt-haben"));
        assert!(has("Sie ist nach Hause gegangen.", "perfekt-sein"));
    }

    #[test]
    fn passiv_matches_werden_plus_participle() {
        assert!(has("Der Baum wird gepflanzt.", "passiv-grundlagen"));
        assert!(has("Das Haus wurde 1900 gebaut.", "passiv-vergangenheit"));
    }

    #[test]
    fn konjunktiv_two_matches_forms_and_past() {
        assert!(has("Wenn ich mehr Zeit hätte, käme ich öfter.", "konjunktiv2-formen"));
        assert!(has("Wenn ich das gewusst hätte, wäre ich gekommen.", "konjunktiv2-vergangenheit"));
    }

    #[test]
    fn future_purpose_and_double_connectors_match() {
        assert!(has("Die Schulen werden mehr Geld bekommen.", "futur1"));
        assert!(has("Ich spare Geld, um ein Fahrrad zu kaufen.", "finalsaetze"));
        assert!(has("Ich trinke Wasser weder still noch mit Kohlensäure.", "doppelkonnektoren"));
        assert!(has("Je länger der Film ist, desto müder werden wir.", "vergleichssaetze-je-desto"));
    }

    #[test]
    fn question_and_particle_heuristics() {
        assert!(has("Woher kommt sie?", "w-fragen"));
        assert!(has("Fahren Sie morgen?", "ja-nein-fragen"));
        assert!(has("Hat irgendjemand meinen Schlüssel gesehen?", "irgend"));
    }

    #[test]
    fn seins_rule_does_not_panic_on_catalog_examples_and_some_match_own_slug() {
        let mut checked = 0;
        let mut matched = 0;
        for topic in &catalog().topics {
            let Some(spec) = &topic.match_spec else { continue };
            if spec.rules.is_empty() {
                continue;
            }
            checked += 1;
            if topic.examples.iter().any(|example| {
                let text = example.plain.replace("**", "");
                has(&text, &topic.slug)
            }) {
                matched += 1;
            }
        }
        // Sanity floor for the rule engine; not every example sentence is
        // phrased to trigger its own topic (e.g. form tables, word lists).
        assert!(checked > 50, "checked {checked}");
        assert!(matched * 3 >= checked, "only {matched}/{checked} topics matched an own example");
    }
}
