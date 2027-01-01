//! Shared form helpers for the web handlers: status/rank parsing,
//! checkbox evaluation and the bulk-status form parser.
//!
//! The bulk parser is hand-written on purpose: the body is deliberately
//! parsed manually because repeated fields such as
//! `term_ids=1&term_ids=2` must collect into a `Vec`.

use serde::Deserialize;

use crate::models::Status;

/// Hidden panel context shared by the reader-panel forms and queries:
/// where the panel was opened from, in which text, and the clicked
/// sentence (with the clicked token's index inside it), so actions can
/// rebuild the panel in the same surroundings.
///
/// The JSON extension API flattens this into its request DTOs. The
/// urlencoded reader-panel forms cannot: axum's `Form`/`Query`
/// (`serde_urlencoded`) cannot deserialize flattened non-string fields,
/// so those structs keep flat copies of the same fields instead.
#[derive(Debug, Default, Deserialize)]
pub struct PanelContext {
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub text_id: Option<i64>,
    #[serde(default)]
    pub sentence: String,
    #[serde(default)]
    pub sentence_index: Option<usize>,
}

/// Reads a status value from a form; invalid values yield `Unknown`.
pub fn parse_status(value: i32) -> Status {
    Status::from_i32(value).unwrap_or(Status::Unknown)
}

/// Reads an optional frequency rank; empty or non-numeric inputs yield `None`.
pub fn parse_frequency_rank(raw: Option<&str>) -> Option<i64> {
    raw.map(str::trim)
        .filter(|value| !value.is_empty())
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|rank| *rank > 0)
}

/// Evaluates HTML checkboxes: anything except an explicit false counts as set.
/// This is the reader panel's convention.
pub fn checkbox_checked(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty()
        && !matches!(
            value.to_ascii_lowercase().as_str(),
            "false" | "0" | "off" | "no"
        )
}

/// Truthy values for the vocabulary bulk form: only an explicit
/// affirmative counts. Deliberately stricter than `checkbox_checked`.
pub fn is_truthy(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "on" | "yes"
    )
}

/// Form for a bulk status change on the vocabulary page.
#[derive(Debug, Default)]
pub struct BulkStatusForm {
    pub term_ids: Vec<i64>,
    pub status: Option<i32>,
    pub all: Option<String>,
    pub q: Option<String>,
    pub filter_status: Option<String>,
    pub filter_pos: Option<String>,
    pub sort: Option<String>,
    pub dir: Option<String>,
    pub kind: Option<String>,
    pub base: Option<String>,
    pub page: Option<String>,
}

/// Parses the urlencoded bulk-status body, collecting repeated `term_ids`.
pub fn parse_bulk_form(body: &[u8]) -> BulkStatusForm {
    let mut form = BulkStatusForm::default();

    for (key, value) in parse_form_pairs(body) {
        match key.as_str() {
            "term_ids" => {
                if let Ok(id) = value.parse::<i64>() {
                    form.term_ids.push(id);
                }
            }
            "status" => form.status = value.parse::<i32>().ok(),
            "all" => form.all = Some(value),
            "q" => form.q = Some(value),
            "filter_status" => form.filter_status = Some(value),
            "filter_pos" => form.filter_pos = Some(value),
            "sort" => form.sort = Some(value),
            "dir" => form.dir = Some(value),
            "kind" => form.kind = Some(value),
            "base" => form.base = Some(value),
            "page" => form.page = Some(value),
            _ => {}
        }
    }

    form
}

/// Dictionary settings form: repeated template inputs plus the active row.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct DictionaryForm {
    pub templates: Vec<String>,
    pub active: usize,
}

/// Parses the dictionary settings body, collecting repeated
/// `dictionary_template` fields in DOM order.
pub fn parse_dictionary_form(body: &[u8]) -> DictionaryForm {
    let mut form = DictionaryForm::default();
    for (key, value) in parse_form_pairs(body) {
        match key.as_str() {
            "dictionary_template" => form.templates.push(value),
            "dictionary_active" => {
                if let Ok(index) = value.trim().parse::<usize>() {
                    form.active = index;
                }
            }
            _ => {}
        }
    }
    form
}

pub(crate) fn parse_form_pairs(body: &[u8]) -> Vec<(String, String)> {
    let body = String::from_utf8_lossy(body);
    body.split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode_component(key), decode_component(value))
        })
        .collect()
}

fn decode_component(value: &str) -> String {
    let value = value.replace('+', " ");
    match urlencoding::decode(&value) {
        Ok(decoded) => decoded.into_owned(),
        Err(_) => value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_frequency_rank_is_none() {
        assert_eq!(parse_frequency_rank(None), None);
        assert_eq!(parse_frequency_rank(Some("")), None);
        assert_eq!(parse_frequency_rank(Some("   ")), None);
        assert_eq!(parse_frequency_rank(Some("42")), Some(42));
        assert_eq!(parse_frequency_rank(Some("0")), None);
        assert_eq!(parse_frequency_rank(Some("-3")), None);
        assert_eq!(parse_frequency_rank(Some("keine Zahl")), None);
    }

    #[test]
    fn checkbox_values_are_parsed_conservatively() {
        assert!(checkbox_checked("true"));
        assert!(checkbox_checked("on"));
        assert!(checkbox_checked("1"));
        assert!(!checkbox_checked(""));
        assert!(!checkbox_checked("false"));
        assert!(!checkbox_checked("off"));
    }

    #[test]
    fn bulk_form_collects_repeated_term_ids() {
        let form = parse_bulk_form(b"term_ids=1&term_ids=2&status=2&all=on");
        assert_eq!(form.term_ids, vec![1, 2]);
        assert_eq!(form.status, Some(2));
        assert!(form.all.as_deref().is_some_and(is_truthy));
    }

    #[test]
    fn dictionary_form_collects_repeated_templates_and_active_index() {
        let form = parse_dictionary_form(
            b"dictionary_template=https%3A%2F%2Fexample.org%2F%3Fq%3D%7BWORD%7D\
              &dictionary_template=https%3A%2F%2Fexample.net%2F%3Fw%3D%7BWORD%7D\
              &dictionary_active=1",
        );
        assert_eq!(
            form,
            DictionaryForm {
                templates: vec![
                    "https://example.org/?q={WORD}".to_string(),
                    "https://example.net/?w={WORD}".to_string(),
                ],
                active: 1,
            }
        );
    }
}
