//! Shared row enrichment for vocabulary, Analyze, and Lab Study List views.

use crate::domain::frequency_rank_class;
use crate::models::Term;

/// Longest meaning preview shown in table rows.
pub(crate) const MEANING_PREVIEW_CHARS: usize = 80;
/// Placeholder shown when a vocabulary entry has no meaning.
pub(crate) const MISSING_MEANING: &str = "–";

/// Display-ready enrichment shared by table rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RowEnrichment {
    pub meaning: String,
    pub meaning_inherited: bool,
    pub meaning_missing: bool,
    pub has_example: bool,
    pub frequency_rank: Option<i64>,
    pub frequency_rank_is_base: bool,
    pub frequency_rank_class: String,
    pub base_word: String,
    pub base_panel_url: String,
}

impl RowEnrichment {
    /// Enrichment for a word that has no vocabulary row yet.
    pub(crate) fn missing() -> Self {
        Self {
            meaning: MISSING_MEANING.to_string(),
            meaning_inherited: false,
            meaning_missing: true,
            has_example: false,
            frequency_rank: None,
            frequency_rank_is_base: false,
            frequency_rank_class: String::new(),
            base_word: String::new(),
            base_panel_url: String::new(),
        }
    }
}

/// Truncates Unicode-safely to at most `max_chars` characters, appending an
/// ellipsis when shortened.
pub(crate) fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut shortened: String = text.chars().take(max_chars).collect();
    shortened.push('…');
    shortened
}

/// Effective meaning for a term: the base word's value wins over a form-level
/// copy; empty text becomes the shared missing placeholder.
pub(crate) fn effective_meaning(term: &Term, parent: Option<&Term>) -> (String, bool) {
    if let Some(parent) = parent {
        let parent_meaning = parent.meaning.trim();
        if !parent_meaning.is_empty() {
            return (parent_meaning.to_string(), true);
        }
    }
    let own_meaning = term.meaning.trim();
    if !own_meaning.is_empty() {
        return (own_meaning.to_string(), false);
    }
    (MISSING_MEANING.to_string(), false)
}

/// Builds the display data for one stored vocabulary term and its optional
/// base word. `text_id` adds the reader context parameter to panel URLs when
/// relevant (Analyze uses it, Study List and Vocabulary do not).
pub(crate) fn enrich_term(term: &Term, parent: Option<&Term>, text_id: Option<i64>) -> RowEnrichment {
    let (raw_meaning, meaning_inherited) = effective_meaning(term, parent);
    let meaning_missing = raw_meaning == MISSING_MEANING;
    let meaning = if meaning_missing {
        MISSING_MEANING.to_string()
    } else {
        truncate_chars(&raw_meaning, MEANING_PREVIEW_CHARS)
    };
    let (frequency_rank, frequency_rank_is_base) = match parent {
        Some(parent) => {
            let base_rank = parent.frequency_rank;
            (base_rank, base_rank.is_some())
        }
        None => (term.frequency_rank, false),
    };
    let has_example = !term.example_sentence.trim().is_empty()
        || parent.is_some_and(|parent| !parent.example_sentence.trim().is_empty());
    RowEnrichment {
        meaning,
        meaning_inherited,
        meaning_missing,
        has_example,
        frequency_rank,
        frequency_rank_is_base,
        frequency_rank_class: frequency_rank
            .map(frequency_rank_class)
            .unwrap_or("")
            .to_string(),
        base_word: parent.map(|parent| parent.text.clone()).unwrap_or_default(),
        base_panel_url: parent
            .map(|parent| panel_url_existing(parent.id, text_id))
            .unwrap_or_default(),
    }
}

/// Panel URL of an existing vocabulary entry.
pub(crate) fn panel_url_existing(term_id: i64, text_id: Option<i64>) -> String {
    match text_id.filter(|id| *id > 0) {
        Some(text_id) => format!("/terms/{term_id}/panel?context=reader&text_id={text_id}"),
        None => format!("/terms/{term_id}/panel?context=reader"),
    }
}

/// Panel URL of a word that has no vocabulary row yet.
pub(crate) fn panel_url_new(key: &str, display: &str, text_id: Option<i64>) -> String {
    let mut url = format!(
        "/terms/panel?key={}&text={}&context=reader",
        urlencoding::encode(key),
        urlencoding::encode(display)
    );
    if let Some(text_id) = text_id.filter(|id| *id > 0) {
        url.push_str(&format!("&text_id={text_id}"));
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Status;

    fn term(text: &str, meaning: &str, example: &str) -> Term {
        Term {
            id: 1,
            text: text.to_string(),
            text_lc: text.to_lowercase(),
            meaning: meaning.to_string(),
            example_sentence: example.to_string(),
            frequency_rank: None,
            status: Status::Unknown,
            parent_id: None,
            pos: None,
        }
    }

    #[test]
    fn form_inherits_base_meaning_rank_and_example_availability() {
        let mut base = term("Haus", "house", "Das Haus ist groß.");
        base.frequency_rank = Some(10);
        let mut form = term("Häuser", "", "");
        form.parent_id = Some(base.id);
        form.frequency_rank = None;
        let enriched = enrich_term(&form, Some(&base), None);
        assert_eq!(enriched.meaning, "house");
        assert!(enriched.meaning_inherited);
        assert!(enriched.has_example, "example on the base counts for the form");
        assert_eq!(enriched.frequency_rank, Some(10));
        assert!(enriched.frequency_rank_is_base);
        assert_eq!(enriched.base_word, "Haus");
        assert_eq!(enriched.base_panel_url, "/terms/1/panel?context=reader");
        assert_eq!(enriched.frequency_rank_class, "rank-500");
    }

    #[test]
    fn missing_meaning_and_truncation_follow_the_preview_limit() {
        let empty = term("Baum", "  ", "");
        let enriched = enrich_term(&empty, None, None);
        assert_eq!(enriched.meaning, MISSING_MEANING);
        assert!(enriched.meaning_missing);
        assert!(!enriched.has_example);

        let long = term("Baum", &"a".repeat(100), "");
        let enriched = enrich_term(&long, None, None);
        assert_eq!(enriched.meaning.chars().count(), MEANING_PREVIEW_CHARS + 1);
        assert!(enriched.meaning.ends_with('…'));
    }
}
