//! Compound-noun splitting for the term panel.
//!
//! The splitter is deliberately conservative and only runs for long,
//! capitalized, still-unknown words. It returns the normalized keys of the
//! parts it found; the caller decides whether those parts exist in Vocabulary.

use std::collections::{HashMap, HashSet};

/// Shortest acceptable part, e.g. `Tag`, `Uhr`, `Eis`.
pub const MIN_PART_CHARS: usize = 3;
/// Compounds shorter than this are usually not worth a lookup.
pub const MIN_COMPOUND_CHARS: usize = 7;
/// Guards against pathological input and keeps the substring search bounded.
pub const MAX_COMPOUND_CHARS: usize = 40;

const THREE_LETTER_MAX_RANK: i64 = 10_000;
const MISSING_RANK: i64 = 100_000;

/// Endings that usually make the final part a suffix, not a compound part.
const SUFFIX_GUARD: &[&str] = &[
    "ung", "heit", "keit", "schaft", "lich", "isch", "bar", "sam", "los", "tum", "chen", "lein",
];

/// Inflection endings stripped from a part to find its stored base.
const INFLECTION_SUFFIXES: &[&str] = &["en", "n", "e", "s", "es", "er", "ern", "nen"];

/// Linking sounds that may sit between two parts.
const FUGENLAUTE: &[&str] = &["", "s", "es", "n", "en", "er", "e"];

/// Information the splitter needs about an existing vocabulary part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartMeta {
    pub known: bool,
    pub frequency_rank: Option<i64>,
    pub pos: Option<String>,
}

/// True when a stored part-of-speech value names a noun or proper noun.
/// Compound hints are noun-headed; unknown POS is handled separately.
pub fn is_noun_pos(pos: Option<&str>) -> bool {
    pos.is_some_and(|pos| {
        matches!(
            pos.trim().to_ascii_lowercase().as_str(),
            "noun"
                | "proper_noun"
                | "propn"
                | "propernoun"
                | "proper noun"
                | "nomen"
                | "substantiv"
                | "eigenname"
        )
    })
}

fn is_noun_or_unknown(pos: Option<&str>) -> bool {
    pos.is_none_or(|value| value.trim().is_empty() || is_noun_pos(Some(value)))
}

/// Maps umlaut vowels to their unaccented stems for compound matching:
/// Gäste -> Gaste -> Gast, Bücher -> Bucher -> Buch.
fn fold_umlaut(text: &str) -> String {
    text.chars()
        .map(|character| match character {
            'ä' => 'a',
            'ö' => 'o',
            'ü' => 'u',
            other => other,
        })
        .collect()
}

/// Returns true when a surface is worth trying to split at all.
pub fn is_compound_candidate(surface: &str) -> bool {
    let count = surface.chars().count();
    (MIN_COMPOUND_CHARS..=MAX_COMPOUND_CHARS).contains(&count)
        && surface
            .chars()
            .next()
            .is_some_and(|first| first.is_uppercase())
}

/// Generates the keys that could match a part of `word`.
///
/// Besides every substring, it includes the stem forms `+e` and `+en` and
/// common inflected endings, so one indexed `IN (...)` query is enough.
pub fn candidate_keys(word: &str) -> Vec<String> {
    let chars: Vec<char> = word.chars().collect();
    let n = chars.len();
    if !(MIN_COMPOUND_CHARS..=MAX_COMPOUND_CHARS).contains(&n) {
        return Vec::new();
    }

    let mut keys = HashSet::new();
    for start in 0..n {
        let mut slice = String::new();
        for (offset, ch) in chars[start..].iter().enumerate() {
            slice.push(*ch);
            let len = offset + 1;
            if len < MIN_PART_CHARS {
                continue;
            }
            insert_part_keys(&mut keys, &slice);
            let folded = fold_umlaut(&slice);
            if folded != slice {
                insert_part_keys(&mut keys, &folded);
            }
        }
    }
    keys.into_iter().collect()
}

fn insert_part_keys(keys: &mut HashSet<String>, slice: &str) {
    keys.insert(slice.to_string());
    keys.insert(format!("{slice}e"));
    keys.insert(format!("{slice}en"));
}

/// Splits `word` into at least two parts that all exist in the lookup.
///
/// Fewest parts wins; ties prefer parts that are already Known/Learning and
/// then the lowest total frequency rank.
pub fn split_compound(
    word: &str,
    meta_of: impl Fn(&str) -> Option<PartMeta>,
) -> Option<Vec<String>> {
    let chars: Vec<char> = word.chars().collect();
    let n = chars.len();
    if !(MIN_COMPOUND_CHARS..=MAX_COMPOUND_CHARS).contains(&n) {
        return None;
    }

    let mut splitter = Splitter {
        chars: &chars,
        n,
        meta_of,
        memo: HashMap::new(),
    };

    // The first part must leave room for at least one more part.
    let mut best: Option<Path> = None;
    for end in MIN_PART_CHARS..n {
        let slice: String = chars[..end].iter().collect();
        let Some((key, meta)) = match_slice(&slice, false, &splitter.meta_of) else {
            continue;
        };
        for next in fugen_positions(&chars, end) {
            if next >= n {
                continue;
            }
            if let Some(suffix) = splitter.best_suffix(next) {
                let path = Path::prepend(key.clone(), &meta, suffix);
                if best
                    .as_ref()
                    .is_none_or(|current| path.better_than(current))
                {
                    best = Some(path);
                }
            }
        }
    }
    best.map(|path| path.keys)
}

struct Splitter<'a, F> {
    chars: &'a [char],
    n: usize,
    meta_of: F,
    memo: HashMap<usize, Option<Path>>,
}

impl<F: Fn(&str) -> Option<PartMeta>> Splitter<'_, F> {
    fn best_suffix(&mut self, pos: usize) -> Option<Path> {
        if let Some(cached) = self.memo.get(&pos) {
            return cached.clone();
        }

        let mut best: Option<Path> = None;
        for end in (pos + MIN_PART_CHARS)..=self.n {
            let slice: String = self.chars[pos..end].iter().collect();
            let is_final = end == self.n;
            let Some((key, meta)) = match_slice(&slice, is_final, &self.meta_of) else {
                continue;
            };

            if is_final {
                let path = Path::single(key, &meta);
                if best
                    .as_ref()
                    .is_none_or(|current| path.better_than(current))
                {
                    best = Some(path);
                }
            } else {
                for next in fugen_positions(self.chars, end) {
                    if next >= self.n {
                        continue;
                    }
                    if let Some(suffix) = self.best_suffix(next) {
                        let path = Path::prepend(key.clone(), &meta, suffix);
                        if best
                            .as_ref()
                            .is_none_or(|current| path.better_than(current))
                        {
                            best = Some(path);
                        }
                    }
                }
            }
        }

        self.memo.insert(pos, best.clone());
        best
    }
}

#[derive(Debug, Clone)]
struct Path {
    keys: Vec<String>,
    known: usize,
    rank_sum: i64,
}

impl Path {
    fn single(key: String, meta: &PartMeta) -> Self {
        Self {
            keys: vec![key],
            known: if meta.known { 1 } else { 0 },
            rank_sum: meta.frequency_rank.unwrap_or(MISSING_RANK),
        }
    }

    fn prepend(key: String, meta: &PartMeta, suffix: Self) -> Self {
        let mut keys = Vec::with_capacity(suffix.keys.len() + 1);
        keys.push(key);
        keys.extend(suffix.keys);
        Self {
            keys,
            known: (if meta.known { 1 } else { 0 }) + suffix.known,
            rank_sum: meta.frequency_rank.unwrap_or(MISSING_RANK) + suffix.rank_sum,
        }
    }

    fn better_than(&self, other: &Self) -> bool {
        if self.keys.len() != other.keys.len() {
            return self.keys.len() < other.keys.len();
        }
        if self.known != other.known {
            return self.known > other.known;
        }
        self.rank_sum < other.rank_sum
    }
}

fn match_slice(
    slice: &str,
    is_final: bool,
    meta_of: &impl Fn(&str) -> Option<PartMeta>,
) -> Option<(String, PartMeta)> {
    let mut candidates = Vec::with_capacity(12 + 2 * INFLECTION_SUFFIXES.len());
    push_match_candidates(&mut candidates, slice);
    let folded = fold_umlaut(slice);
    if folded != slice {
        push_match_candidates(&mut candidates, &folded);
    }

    let slice_len = slice.chars().count();
    for candidate in candidates {
        let Some(meta) = meta_of(&candidate) else {
            continue;
        };
        if is_final {
            // Suffix-like final parts are only accepted when they are a real
            // noun entry (Milch + Bar), not an adjective suffix (arbeitslos).
            if SUFFIX_GUARD.contains(&slice)
                && (candidate != slice || !is_noun_pos(meta.pos.as_deref()))
            {
                continue;
            }
            // German compounds are noun-headed. If POS is known and differs,
            // this is an adjective/adverb split such as Kinder + leicht.
            if !is_noun_or_unknown(meta.pos.as_deref()) {
                continue;
            }
        }
        // Three-letter parts use a wider, but still bounded, rank window.
        if slice_len == MIN_PART_CHARS
            && !meta
                .frequency_rank
                .is_some_and(|rank| rank <= THREE_LETTER_MAX_RANK)
        {
            continue;
        }
        return Some((candidate, meta));
    }
    None
}

fn push_match_candidates(candidates: &mut Vec<String>, base: &str) {
    candidates.push(base.to_string());
    candidates.push(format!("{base}e"));
    candidates.push(format!("{base}en"));
    for suffix in INFLECTION_SUFFIXES {
        if let Some(stem) = base.strip_suffix(suffix) {
            if stem.chars().count() >= MIN_PART_CHARS {
                candidates.push(stem.to_string());
            }
        }
    }
}

fn fugen_positions(chars: &[char], end: usize) -> Vec<usize> {
    let mut positions = Vec::with_capacity(FUGENLAUTE.len() + 1);
    // A hyphen is an explicit compound boundary (Stunden-Blume).
    if chars.get(end) == Some(&'-') {
        positions.push(end + 1);
    }
    for fugen in FUGENLAUTE {
        let len = fugen.chars().count();
        if end + len <= chars.len() && fugen.chars().eq(chars[end..end + len].iter().copied()) {
            positions.push(end + len);
        }
    }
    positions.sort_unstable();
    positions.dedup();
    positions
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(rank: Option<i64>) -> Option<PartMeta> {
        Some(PartMeta {
            known: false,
            frequency_rank: rank,
            pos: None,
        })
    }

    fn split<'a>(word: &str, parts: &'a [(&'a str, Option<i64>)]) -> Option<Vec<String>> {
        split_compound(word, |key| {
            parts
                .iter()
                .find(|(part, _)| *part == key)
                .and_then(|(_, rank)| part(*rank))
        })
    }

    #[test]
    fn splits_two_part_compounds() {
        let hint = split("bahnhof", &[("bahn", Some(800)), ("hof", Some(1_200))]).unwrap();
        assert_eq!(hint, ["bahn", "hof"]);
    }

    #[test]
    fn handles_linking_sounds() {
        let hint = split("geburtstag", &[("geburt", Some(1_500)), ("tag", Some(200))]).unwrap();
        assert_eq!(hint, ["geburt", "tag"]);
    }

    #[test]
    fn handles_stem_and_plural_endings() {
        let hint = split("schulbuch", &[("schule", Some(900)), ("buch", Some(700))]).unwrap();
        assert_eq!(hint, ["schule", "buch"]);

        let hint = split(
            "krankenhausbetten",
            &[
                ("krank", Some(1_000)),
                ("haus", Some(300)),
                ("bett", Some(1_100)),
            ],
        )
        .unwrap();
        assert_eq!(hint, ["krank", "haus", "bett"]);
    }

    #[test]
    fn blocks_suffix_guard_and_single_parts() {
        assert!(split(
            "freundschaft",
            &[("freund", Some(500)), ("schaft", Some(2_000))]
        )
        .is_none());
        assert!(split("bahnhof", &[("bahnhof", Some(100))]).is_none());
    }

    #[test]
    fn three_letter_parts_use_a_10k_cutoff() {
        let hint = split("eisberg", &[("eis", Some(9_000)), ("berg", Some(900))]).unwrap();
        assert_eq!(hint, ["eis", "berg"]);
        let hint = split("eisberg", &[("eis", Some(10_000)), ("berg", Some(900))]).unwrap();
        assert_eq!(hint, ["eis", "berg"]);
        assert!(split("eisberg", &[("eis", Some(10_001)), ("berg", Some(900))]).is_none());
        assert!(split("eisberg", &[("eis", None), ("berg", Some(900))]).is_none());
    }

    #[test]
    fn splits_hyphenated_compounds_at_the_hyphen() {
        let hint = split(
            "stunden-blume",
            &[("stunde", Some(300)), ("blume", Some(2_000))],
        )
        .unwrap();
        assert_eq!(hint, ["stunde", "blume"]);

        let hint = split(
            "existenz-ressourcen-punkte",
            &[
                ("existenz", Some(3_000)),
                ("ressource", Some(2_500)),
                ("punkt", Some(500)),
            ],
        )
        .unwrap();
        assert_eq!(hint, ["existenz", "ressource", "punkt"]);
    }

    #[test]
    fn prefers_lower_rank_on_equal_parts() {
        let hint = split(
            "kindergarten",
            &[
                ("kind", Some(200)),
                ("kinder", Some(300)),
                ("garten", Some(800)),
            ],
        )
        .unwrap();
        assert_eq!(hint, ["kind", "garten"]);
    }

    #[test]
    fn splits_umlauting_plural_and_compound_stems() {
        let hint = split("gästebuch", &[("gast", Some(500)), ("buch", Some(100))]).unwrap();
        assert_eq!(hint, ["gast", "buch"]);

        let hint = split("bücherregal", &[("buch", Some(100)), ("regal", Some(900))]).unwrap();
        assert_eq!(hint, ["buch", "regal"]);

        let hint = split(
            "häuserfassade",
            &[("haus", Some(50)), ("fassade", Some(1_500))],
        )
        .unwrap();
        assert_eq!(hint, ["haus", "fassade"]);

        let hint = split("männerchor", &[("mann", Some(120)), ("chor", Some(900))]).unwrap();
        assert_eq!(hint, ["mann", "chor"]);
    }

    #[test]
    fn rejects_non_noun_final_parts_when_pos_is_known() {
        let hint = split_compound("kinderleicht", |key| match key {
            "kind" => Some(PartMeta {
                known: true,
                frequency_rank: Some(500),
                pos: Some("noun".into()),
            }),
            "leicht" => Some(PartMeta {
                known: true,
                frequency_rank: Some(800),
                pos: Some("adjective".into()),
            }),
            _ => None,
        });
        assert!(hint.is_none());

        let hint = split_compound("milchbar", |key| match key {
            "milch" => Some(PartMeta {
                known: true,
                frequency_rank: Some(900),
                pos: Some("noun".into()),
            }),
            "bar" => Some(PartMeta {
                known: true,
                frequency_rank: Some(4_000),
                pos: Some("noun".into()),
            }),
            _ => None,
        });
        assert_eq!(hint.unwrap(), ["milch", "bar"]);
    }

    #[test]
    fn candidate_count_stays_bounded_for_long_words() {
        let word = "abcdefghijklmnopqrstuvwxyzabcdefghijklmn";
        assert_eq!(word.chars().count(), 40);
        let keys = candidate_keys(word);
        assert!(keys.len() < 3_000, "candidate list grew to {}", keys.len());
    }

    #[test]
    fn guards_short_and_lowercase_surfaces() {
        assert!(is_compound_candidate("Bahnhof"));
        assert!(is_compound_candidate("Krankenhausbetten"));
        assert!(!is_compound_candidate("bahnhof"));
        assert!(!is_compound_candidate("Haus"));
        assert!(!is_compound_candidate(
            "Krankenhausbettenkrankenhausbettenkranken"
        ));
    }
}
