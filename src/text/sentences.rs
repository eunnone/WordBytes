//! Shared sentence-boundary rules for German text.
//!
//! One definition used by both text import (page splitting over plain
//! paragraph strings) and the reader (sentence assignment over tokenizer
//! segments): a sentence ends after `.`, `!`, `?` or `…` (including CJK
//! variants), optionally followed by closing quotes or brackets, when the
//! next word starts with an uppercase letter or a digit — or the text ends.
//! A period between two digits is a decimal point, not a boundary.

use std::sync::Arc;

use crate::text::tokenize::{Segment, SegmentKind};

/// Characters that can end a sentence.
pub fn is_sentence_final(character: char) -> bool {
    matches!(character, '.' | '!' | '?' | '…' | '。' | '！' | '？')
}

/// Characters that stay attached to the end of a sentence: final
/// punctuation itself plus closing quotation marks and brackets.
pub fn is_sentence_closer(character: char) -> bool {
    is_sentence_final(character)
        || matches!(
            character,
            '"' | '\''
                | '\u{2019}'
                | '\u{201c}'
                | '\u{201d}'
                | '\u{00bb}'
                | '\u{00ab}'
                | ')'
                | ']'
                | '}'
        )
}

/// Abbreviation stems whose trailing period never ends a sentence
/// (`bzw.`, `Dr.`, …), compared lowercase. Dotted abbreviations such as
/// `z. B.` are covered by the single-letter rule in `is_abbreviation_dot`.
pub const ABBREVIATION_WORDS: &[&str] = &[
    "bzw", "ca", "evtl", "usw", "etc", "ggf", "inkl", "bzgl", "sog", "dr", "prof", "bspw",
];

/// German month names; `3. Mai` is a date ordinal, not a sentence end.
pub const MONTHS: &[&str] = &[
    "januar",
    "februar",
    "märz",
    "april",
    "mai",
    "juni",
    "juli",
    "august",
    "september",
    "oktober",
    "november",
    "dezember",
];

fn word_before(chars: &[(usize, char)], index: usize) -> String {
    let mut start = index;
    while start > 0 && chars[start - 1].1.is_alphabetic() {
        start -= 1;
    }
    chars[start..index].iter().map(|&(_, c)| c).collect()
}

fn word_after(chars: &[(usize, char)], index: usize) -> String {
    let mut pos = index + 1;
    while pos < chars.len() && chars[pos].1.is_whitespace() {
        pos += 1;
    }
    let start = pos;
    while pos < chars.len() && chars[pos].1.is_alphabetic() {
        pos += 1;
    }
    chars[start..pos].iter().map(|&(_, c)| c).collect()
}

/// A period that belongs to an abbreviation, not a sentence end:
/// a known stem (`bzw.`, `Dr.`), a single lowercase letter (`z.`), or the
/// closing dot of a dotted abbreviation (`z. B.`).
fn is_abbreviation_dot(chars: &[(usize, char)], index: usize) -> bool {
    if chars[index].1 != '.' {
        return false;
    }
    let before = word_before(chars, index);
    if ABBREVIATION_WORDS.contains(&before.to_lowercase().as_str()) {
        return true;
    }
    if before.chars().count() != 1 {
        return false;
    }
    let letter = before.chars().next().expect("one char");
    if letter.is_lowercase() {
        return true;
    }
    // `z. B.` pattern: letter, dot, whitespace, this letter, dot.
    index >= 4
        && chars[index - 2].1.is_whitespace()
        && chars[index - 3].1 == '.'
        && chars[index - 4].1.is_alphabetic()
}

/// `3. Mai` — a one/two-digit day number followed by a month name.
fn is_ordinal_date_dot(chars: &[(usize, char)], index: usize) -> bool {
    if chars[index].1 != '.' {
        return false;
    }
    let mut start = index;
    while start > 0 && chars[start - 1].1.is_numeric() {
        start -= 1;
    }
    let digits = index - start;
    (1..=2).contains(&digits) && MONTHS.contains(&word_after(chars, index).to_lowercase().as_str())
}

fn is_decimal_point(chars: &[(usize, char)], index: usize) -> bool {
    chars[index].1 == '.'
        && index > 0
        && chars[index - 1].1.is_numeric()
        && chars
            .get(index + 1)
            .is_some_and(|&(_, next)| next.is_numeric())
}

/// Splits a paragraph into sentences. The boundary lies after the final
/// punctuation (including closing quotation marks), never mid-sentence.
pub fn split_sentences(paragraph: &str) -> Vec<String> {
    split_sentence_ranges(paragraph)
        .into_iter()
        .map(|range| paragraph[range].to_string())
        .collect()
}

/// Byte ranges of the sentences of a paragraph (trimmed), in order. The
/// ranges slice exactly the strings [`split_sentences`] returns.
pub fn split_sentence_ranges(paragraph: &str) -> Vec<std::ops::Range<usize>> {
    let chars: Vec<(usize, char)> = paragraph.char_indices().collect();
    let mut sentences = Vec::new();
    let mut start = 0usize;
    let mut index = 0usize;

    while index < chars.len() {
        if !is_sentence_final(chars[index].1)
            || is_decimal_point(&chars, index)
            || is_abbreviation_dot(&chars, index)
            || is_ordinal_date_dot(&chars, index)
        {
            index += 1;
            continue;
        }

        let mut end_index = index;
        while end_index + 1 < chars.len() && is_sentence_closer(chars[end_index + 1].1) {
            end_index += 1;
        }

        let mut next = end_index + 1;
        while next < chars.len() && chars[next].1.is_whitespace() {
            next += 1;
        }
        let boundary =
            next >= chars.len() || chars[next].1.is_uppercase() || chars[next].1.is_numeric();

        if boundary {
            let (byte_index, character) = chars[end_index];
            let end = byte_index + character.len_utf8();
            if let Some(range) = trimmed_range(paragraph, start, end) {
                sentences.push(range);
            }
            start = end;
        }

        index = end_index + 1;
    }

    if let Some(range) = trimmed_range(paragraph, start, paragraph.len()) {
        sentences.push(range);
    }
    sentences
}

/// The sub-range of `paragraph[start..end]` without surrounding whitespace,
/// or `None` when only whitespace remains.
fn trimmed_range(
    paragraph: &str,
    start: usize,
    end: usize,
) -> Option<std::ops::Range<usize>> {
    let slice = &paragraph[start..end];
    let trimmed = slice.trim();
    if trimmed.is_empty() {
        return None;
    }
    let offset = slice.len() - slice.trim_start().len();
    Some(start + offset..start + offset + trimmed.len())
}

// ---------------------------------------------------------------------------
// Segment-based sentence assignment (used by the reader)
// ---------------------------------------------------------------------------

/// Returns the full sentence each segment belongs to.
///
/// The heuristic splits at `.`, `!`, `?` and `…` when a new sentence
/// begins afterwards with an uppercase letter or a number. Closing
/// quotation marks and brackets stay with the previous sentence.
pub fn segment_sentences(segments: &[Segment]) -> Vec<(Arc<str>, usize)> {
    let empty: Arc<str> = Arc::from("");
    let mut sentences = vec![(empty, 0); segments.len()];
    let mut start = 0;
    let mut index = 0;
    while index < segments.len() {
        if is_sentence_end_segment(&segments[index])
            && !is_decimal_segment(segments, index)
            && !is_abbreviation_segment(segments, index)
        {
            let mut end = index + 1;
            while end < segments.len() && is_closing_segment(&segments[end]) {
                end += 1;
            }
            if starts_new_sentence(segments, end) {
                assign_sentence(&mut sentences, segments, start, end);
                start = end;
            }
            index = end;
            continue;
        }
        index += 1;
    }
    if start < segments.len() {
        assign_sentence(&mut sentences, segments, start, segments.len());
    }
    sentences
}

fn assign_sentence(
    sentences: &mut [(Arc<str>, usize)],
    segments: &[Segment],
    start: usize,
    end: usize,
) {
    let text = segments[start..end]
        .iter()
        .map(|segment| segment.text.as_str())
        .collect::<String>();
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    let shared: Arc<str> = Arc::from(text);
    let mut offset = 0;
    for (slot, segment) in sentences[start..end].iter_mut().zip(&segments[start..end]) {
        if segment.kind == SegmentKind::Space {
            continue;
        }
        *slot = (Arc::clone(&shared), offset);
        offset += 1;
    }
}

fn is_sentence_end_segment(segment: &Segment) -> bool {
    segment.kind == SegmentKind::Punct && segment.text.chars().any(crate::text::is_sentence_final)
}

/// A period between two numbers is a decimal separator, not a sentence end.
fn is_decimal_segment(segments: &[Segment], index: usize) -> bool {
    segments[index].text == "."
        && index > 0
        && segments[index - 1].kind == SegmentKind::Number
        && segments
            .get(index + 1)
            .is_some_and(|segment| segment.kind == SegmentKind::Number)
}

fn previous_non_space(segments: &[Segment], before: usize) -> Option<usize> {
    (0..before)
        .rev()
        .find(|&index| segments[index].kind != SegmentKind::Space)
}

fn next_non_space(segments: &[Segment], after: usize) -> Option<usize> {
    (after + 1..segments.len()).find(|&index| segments[index].kind != SegmentKind::Space)
}

/// Abbreviation periods (`z. B.`, `bzw.`, `Dr.`) and date ordinals
/// (`3. Mai`) do not end the sentence a word belongs to. Uses the same rules as the char-based splitter above, expressed over tokenizer segments.
fn is_abbreviation_segment(segments: &[Segment], index: usize) -> bool {
    if segments[index].text != "." {
        return false;
    }
    let Some(previous) = previous_non_space(segments, index) else {
        return false;
    };
    let previous_segment = &segments[previous];
    match previous_segment.kind {
        SegmentKind::Word => {
            let word = previous_segment.text.as_str();
            if crate::text::ABBREVIATION_WORDS.contains(&word.to_lowercase().as_str()) {
                return true;
            }
            if word.chars().count() == 1 {
                let letter = word.chars().next().expect("one char");
                if letter.is_lowercase() {
                    return true;
                }
                // `z. B.`: single-letter word after a dotted single letter.
                if let Some(dot) = previous_non_space(segments, previous) {
                    if segments[dot].text == "." {
                        if let Some(letter_before) = previous_non_space(segments, dot) {
                            return segments[letter_before].kind == SegmentKind::Word;
                        }
                    }
                }
            }
            false
        }
        SegmentKind::Number => {
            let digits = previous_segment
                .text
                .chars()
                .filter(|c| c.is_numeric())
                .count();
            if !(1..=2).contains(&digits) {
                return false;
            }
            match next_non_space(segments, index) {
                Some(next) if segments[next].kind == SegmentKind::Word => {
                    crate::text::MONTHS.contains(&segments[next].text.to_lowercase().as_str())
                }
                _ => false,
            }
        }
        _ => false,
    }
}

fn is_closing_segment(segment: &Segment) -> bool {
    segment.kind == SegmentKind::Punct && segment.text.chars().all(crate::text::is_sentence_closer)
}

fn starts_new_sentence(segments: &[Segment], from: usize) -> bool {
    for segment in segments.iter().skip(from) {
        match segment.kind {
            SegmentKind::Word => {
                return segment
                    .text
                    .chars()
                    .find(|character| character.is_alphabetic())
                    .is_some_and(char::is_uppercase);
            }
            SegmentKind::Number => return true,
            SegmentKind::Space | SegmentKind::Punct => {}
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_at_sentence_boundaries() {
        assert_eq!(
            split_sentences("Er kam. Sie ging! Wirklich?"),
            vec!["Er kam.", "Sie ging!", "Wirklich?"]
        );
    }

    #[test]
    fn keeps_decimals_and_closing_quotes_together() {
        assert_eq!(
            split_sentences("Es kostete 3.50 Euro. Gut."),
            vec!["Es kostete 3.50 Euro.", "Gut."]
        );
        assert_eq!(
            split_sentences("Er sagte: \"Gut.\" Dann ging er."),
            vec!["Er sagte: \"Gut.\"", "Dann ging er."]
        );
    }
}
