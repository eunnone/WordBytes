//! Data models for vocabulary and their status.

use crate::i18n::Lang;

/// CEFR difficulty levels live in the domain layer; re-exported here for
/// existing `crate::models::DifficultyLevel` paths.
pub use crate::domain::DifficultyLevel;

/// Learning status of a vocabulary entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum Status {
    Unknown = 0,
    Learning = 1,
    Known = 2,
    Ignored = 3,
}

impl Status {
    /// Converts the stored numeric value into a status.
    pub fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Status::Unknown),
            1 => Some(Status::Learning),
            2 => Some(Status::Known),
            3 => Some(Status::Ignored),
            _ => None,
        }
    }

    /// Numeric value as stored in the database.
    pub fn as_i32(self) -> i32 {
        self as i32
    }

    /// CSS class for display in the reader and the vocabulary list.
    pub fn css_class(self) -> &'static str {
        match self {
            Status::Unknown => "status-unknown",
            Status::Learning => "status-learning",
            Status::Known => "status-known",
            Status::Ignored => "status-ignored",
        }
    }

    /// Label for display in the selected language.
    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            Status::Unknown => lang.pick("Unknown", "Unbekannt"),
            Status::Learning => lang.pick("Learning", "Lernend"),
            Status::Known => lang.pick("Known", "Bekannt"),
            Status::Ignored => lang.pick("Ignored", "Ignoriert"),
        }
    }

    /// Rank for family merging:
    /// `Known` 3 > `Learning` 2 > `Ignored` 1 > `Unknown` 0.
    pub fn rank(self) -> u8 {
        match self {
            Status::Unknown => 0,
            Status::Ignored => 1,
            Status::Learning => 2,
            Status::Known => 3,
        }
    }

    /// Higher status of two family members.
    pub fn merge(self, other: Status) -> Status {
        if self.rank() >= other.rank() {
            self
        } else {
            other
        }
    }

    /// Lowercase display key used in filters, CSV export, and Anki tags.
    pub fn key(self) -> &'static str {
        match self {
            Status::Unknown => "unknown",
            Status::Learning => "learning",
            Status::Known => "known",
            Status::Ignored => "ignored",
        }
    }

    /// Parses a status key; unknown values yield `None`.
    pub fn from_key(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "unknown" => Some(Status::Unknown),
            "learning" => Some(Status::Learning),
            "known" => Some(Status::Known),
            "ignored" => Some(Status::Ignored),
            _ => None,
        }
    }

    /// All statuses in display order.
    pub fn all() -> [Status; 4] {
        [
            Status::Unknown,
            Status::Learning,
            Status::Known,
            Status::Ignored,
        ]
    }
}

/// Normalized part of speech used by the Vocabulary column and filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pos {
    Noun,
    ProperNoun,
    Verb,
    Adjective,
    Adverb,
    Article,
    Pronoun,
    Preposition,
    Conjunction,
    Numeral,
    Particle,
    Interjection,
    Other,
}

impl Pos {
    /// All selectable filter values in display order.
    pub const ALL: [Pos; 13] = [
        Pos::Noun,
        Pos::ProperNoun,
        Pos::Verb,
        Pos::Adjective,
        Pos::Adverb,
        Pos::Article,
        Pos::Pronoun,
        Pos::Preposition,
        Pos::Conjunction,
        Pos::Numeral,
        Pos::Particle,
        Pos::Interjection,
        Pos::Other,
    ];

    /// Reads a canonical storage key (`noun`, `adjective`, ...).
    pub fn from_key(value: &str) -> Option<Self> {
        let value = value.trim();
        Self::ALL.into_iter().find(|pos| pos.key() == value)
    }

    /// Reads the curated CSV `pos` attribute vocabulary.
    pub fn from_attribute(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "noun" | "nomen" | "substantiv" => Some(Pos::Noun),
            "propn" | "proper noun" | "propernoun" | "eigenname" => Some(Pos::ProperNoun),
            "verb" => Some(Pos::Verb),
            "adj" | "adjective" | "adjektiv" => Some(Pos::Adjective),
            "adv" | "adverb" => Some(Pos::Adverb),
            "article" | "artikel" | "det" | "bestimmter artikel" => Some(Pos::Article),
            "pron" | "pronoun" | "pronomen" => Some(Pos::Pronoun),
            "prep" | "preposition" | "präposition" | "praeposition" => Some(Pos::Preposition),
            "conj" | "conjunction" | "konjunktion" => Some(Pos::Conjunction),
            "num" | "numeral" | "zahlwort" => Some(Pos::Numeral),
            "part" | "particle" | "partikel" => Some(Pos::Particle),
            "interj" | "interjection" | "interjektion" => Some(Pos::Interjection),
            "other" | "sonstiges" => Some(Pos::Other),
            _ => None,
        }
    }

    /// Reads a spaCy universal POS tag (`NOUN`, `PROPN`, ...).
    pub fn from_tag(value: &str) -> Option<Self> {
        match value.trim().to_ascii_uppercase().as_str() {
            "NOUN" => Some(Pos::Noun),
            "PROPN" => Some(Pos::ProperNoun),
            "VERB" | "AUX" => Some(Pos::Verb),
            "ADJ" => Some(Pos::Adjective),
            "ADV" => Some(Pos::Adverb),
            "DET" => Some(Pos::Article),
            "PRON" => Some(Pos::Pronoun),
            "ADP" => Some(Pos::Preposition),
            "CCONJ" | "SCONJ" => Some(Pos::Conjunction),
            "NUM" => Some(Pos::Numeral),
            "PART" => Some(Pos::Particle),
            "INTJ" => Some(Pos::Interjection),
            "X" => Some(Pos::Other),
            _ => None,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Pos::Noun => "noun",
            Pos::ProperNoun => "proper_noun",
            Pos::Verb => "verb",
            Pos::Adjective => "adjective",
            Pos::Adverb => "adverb",
            Pos::Article => "article",
            Pos::Pronoun => "pronoun",
            Pos::Preposition => "preposition",
            Pos::Conjunction => "conjunction",
            Pos::Numeral => "numeral",
            Pos::Particle => "particle",
            Pos::Interjection => "interjection",
            Pos::Other => "other",
        }
    }

    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            Pos::Noun => lang.pick("Noun", "Substantiv"),
            Pos::ProperNoun => lang.pick("Proper noun", "Eigenname"),
            Pos::Verb => lang.pick("Verb", "Verb"),
            Pos::Adjective => lang.pick("Adjective", "Adjektiv"),
            Pos::Adverb => lang.pick("Adverb", "Adverb"),
            Pos::Article => lang.pick("Article", "Artikel"),
            Pos::Pronoun => lang.pick("Pronoun", "Pronomen"),
            Pos::Preposition => lang.pick("Preposition", "Präposition"),
            Pos::Conjunction => lang.pick("Conjunction", "Konjunktion"),
            Pos::Numeral => lang.pick("Numeral", "Zahlwort"),
            Pos::Particle => lang.pick("Particle", "Partikel"),
            Pos::Interjection => lang.pick("Interjection", "Interjektion"),
            Pos::Other => lang.pick("Other", "Sonstiges"),
        }
    }
}

/// A vocabulary entry as read from the database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    pub id: i64,
    pub text: String,
    pub text_lc: String,
    pub meaning: String,
    pub example_sentence: String,
    pub frequency_rank: Option<i64>,
    pub status: Status,
    pub parent_id: Option<i64>,
    /// Normalized part of speech key (see migration 0008), if known.
    pub pos: Option<String>,
}

/// A stored vocabulary entry used as one part of a compound-noun hint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompoundPart {
    pub key: String,
    pub text: String,
    pub meaning: String,
    pub status: Status,
    pub frequency_rank: Option<i64>,
    pub gender: Option<String>,
    pub pos: Option<String>,
}

/// A vocabulary match with its inherited base-word meaning and rank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedTerm {
    pub id: i64,
    pub key: String,
    pub text: String,
    pub meaning: String,
    pub status: Status,
    pub frequency_rank: Option<i64>,
    /// Normalized part of speech, if known.
    pub pos: Option<Pos>,
}

/// Origin of a base word link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParentSource {
    Manual,
    Auto,
}

impl ParentSource {
    pub fn as_str(self) -> &'static str {
        match self {
            ParentSource::Manual => "manual",
            ParentSource::Auto => "auto",
        }
    }
}

/// Editable fields of a vocabulary entry.
#[derive(Debug, Clone)]
pub struct TermUpdate {
    pub meaning: String,
    pub example_sentence: String,
    pub frequency_rank: Option<i64>,
    pub status: Status,
}

/// Search, filter, sort, and pagination settings of the vocabulary list.
#[derive(Debug, Clone)]
pub struct TermQuery {
    pub search: Option<String>,
    pub status: Option<Status>,
    pub pos: Option<Pos>,
    pub sort: TermSort,
    pub descending: bool,
    pub kind: TermKind,
    /// Optional: only forms of this base form (normalized key).
    pub base: Option<String>,
    pub page: i64,
    pub per_page: i64,
}

/// Restriction to base words or forms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TermKind {
    #[default]
    All,
    Base,
    Form,
}

impl TermKind {
    /// Reads `kind=all|base|form`; anything else yields the default.
    pub fn parse(raw: Option<&str>, default: TermKind) -> Self {
        match raw.map(str::trim) {
            Some("base") => TermKind::Base,
            Some("form") => TermKind::Form,
            Some("all") => TermKind::All,
            _ => default,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            TermKind::All => "all",
            TermKind::Base => "base",
            TermKind::Form => "form",
        }
    }
}

/// Sort order of the vocabulary list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermSort {
    Frequency,
    Alphabetical,
    RecentlyUpdated,
    Status,
    PartOfSpeech,
    Meaning,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_rank_and_merge_follow_the_family_order() {
        assert_eq!(Status::Unknown.rank(), 0);
        assert_eq!(Status::Ignored.rank(), 1);
        assert_eq!(Status::Learning.rank(), 2);
        assert_eq!(Status::Known.rank(), 3);
        assert_eq!(Status::Known.merge(Status::Ignored), Status::Known);
        assert_eq!(Status::Learning.merge(Status::Unknown), Status::Learning);
        assert_eq!(Status::Ignored.merge(Status::Unknown), Status::Ignored);
        assert_eq!(Status::Unknown.merge(Status::Ignored), Status::Ignored);
        for status in Status::all() {
            assert_eq!(Status::from_key(status.key()), Some(status));
        }
        assert_eq!(Status::from_key(" bogus "), None);
    }

    #[test]
    fn pos_parses_curated_values_and_spacy_tags() {
        assert_eq!(Pos::from_attribute("Noun"), Some(Pos::Noun));
        assert_eq!(Pos::from_attribute("adj"), Some(Pos::Adjective));
        assert_eq!(Pos::from_attribute("adverb"), Some(Pos::Adverb));
        assert_eq!(Pos::from_attribute("artikel"), Some(Pos::Article));
        assert_eq!(Pos::from_attribute("unclear"), None);
        assert_eq!(Pos::from_tag("PROPN"), Some(Pos::ProperNoun));
        assert_eq!(Pos::from_tag("AUX"), Some(Pos::Verb));
        assert_eq!(Pos::from_tag("DET"), Some(Pos::Article));
        assert_eq!(Pos::from_key("adjective"), Some(Pos::Adjective));
        assert_eq!(Pos::from_key("bogus"), None);
    }
}
