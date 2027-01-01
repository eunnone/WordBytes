//! German tokenizer that keeps the original text exactly reconstructible.

use super::normalize::normalize_key;
use unicode_normalization::char::is_combining_mark;

/// Kind of a segment in the original text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentKind {
    Word,
    Space,
    Punct,
    Number,
}

/// A contiguous piece of the original text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub text: String,
    pub kind: SegmentKind,
    /// Normalized key; set only for learnable [`SegmentKind::Word`] segments.
    pub key: Option<String>,
}

/// A learnable word has at least two letters and contains no digits.
/// Single letters, numbers, and codes such as `B2` or `MP3` stay plain text.
fn is_term_word(text: &str) -> bool {
    let mut letters = 0;
    for c in text.chars() {
        if c.is_numeric() {
            return false;
        }
        if c.is_alphabetic() {
            letters += 1;
        }
    }
    letters >= 2
}

/// Splits the text into words, whitespace, punctuation, and numbers.
///
/// Combining marks stay attached to the preceding word character.
/// Concatenating all `text` fields yields exactly the input. Only learnable
/// words receive a normalized key; single letters and alphanumeric codes do
/// not become vocabulary entries.
pub fn segment(text: &str) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut chars = text.char_indices().peekable();

    while let Some((start, c)) = chars.next() {
        let kind = if c.is_alphabetic() {
            SegmentKind::Word
        } else if c.is_numeric() {
            SegmentKind::Number
        } else if c.is_whitespace() {
            SegmentKind::Space
        } else {
            SegmentKind::Punct
        };

        let mut end = start + c.len_utf8();
        while let Some(&(idx, next)) = chars.peek() {
            let continues = match kind {
                SegmentKind::Word => {
                    next.is_alphanumeric()
                        || is_combining_mark(next)
                        || (is_word_joiner(next)
                            && text[idx + next.len_utf8()..]
                                .chars()
                                .next()
                                .is_some_and(char::is_alphabetic))
                }
                SegmentKind::Number => next.is_alphanumeric(),
                SegmentKind::Space => next.is_whitespace(),
                SegmentKind::Punct => false,
            };
            if !continues {
                break;
            }
            chars.next();
            end = idx + next.len_utf8();
        }

        let slice = &text[start..end];
        let key = (kind == SegmentKind::Word && is_term_word(slice)).then(|| normalize_key(slice));
        segments.push(Segment {
            text: slice.to_string(),
            kind,
            key,
        });
    }

    segments
}

/// A segment together with its byte offsets in the original text.
/// Shared by consumers that need positions (grammar matching) or token
/// flags derived from the segment kind (separable-verb detection).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordToken {
    pub text: String,
    pub kind: SegmentKind,
    /// Normalized key; set only for learnable [`SegmentKind::Word`] tokens.
    pub key: Option<String>,
    /// Byte offset of the token start in the original text.
    pub start: usize,
    /// Byte offset just past the token end in the original text.
    pub end: usize,
}

/// Segments the text and annotates each segment with its byte offsets.
/// Concatenating all `text` fields yields exactly the input, and
/// `&text[token.start..token.end] == token.text` for every token.
pub fn tokenize_with_offsets(text: &str) -> Vec<WordToken> {
    let mut offset = 0usize;
    segment(text)
        .into_iter()
        .map(|seg| {
            let start = offset;
            offset += seg.text.len();
            WordToken {
                text: seg.text,
                kind: seg.kind,
                key: seg.key,
                start,
                end: offset,
            }
        })
        .collect()
}

/// Returns the display forms of all learnable words in the text.
pub fn word_tokens(text: &str) -> Vec<String> {
    segment(text)
        .into_iter()
        .filter(|s| s.key.is_some())
        .map(|s| s.text)
        .collect()
}

/// Checks whether the trimmed text consists of exactly one learnable word.
/// The normalized keys of all learnable words in `text`, in order.
/// This is the shared scan loop for whole-text counting.
pub fn segment_keys(text: &str) -> Vec<String> {
    segment(text)
        .into_iter()
        .filter_map(|segment| segment.key)
        .collect()
}

pub fn is_single_word(s: &str) -> bool {
    let mut segments = segment(s.trim()).into_iter();
    matches!(segments.next(), Some(segment) if segment.kind == SegmentKind::Word && segment.key.is_some())
        && segments.next().is_none()
}

/// Hyphen, apostrophe, and typographic apostrophe join word parts.
fn is_word_joiner(c: char) -> bool {
    matches!(c, '-' | '\'' | '\u{2019}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(text: &str) -> String {
        segment(text).into_iter().map(|s| s.text).collect()
    }

    #[test]
    fn segments_reconstruct_the_original_exactly() {
        let text = "Hallo, Welt!\nStraße 42 – geht's?\r\n";
        assert_eq!(joined(text), text);

        let decomposed = "Ha\u{0308}user, scho\u{0308}n!";
        assert_eq!(joined(decomposed), decomposed);
    }

    #[test]
    fn decomposed_word_stays_one_word_segment() {
        let decomposed = "Ha\u{0308}user";
        let segs = segment(decomposed);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].kind, SegmentKind::Word);
        assert_eq!(segs[0].text, decomposed);
        assert_eq!(segs[0].key.as_deref(), Some("häuser"));
        assert!(is_single_word(decomposed));
    }

    #[test]
    fn words_include_umlauts_sharp_s_hyphens_and_apostrophes() {
        let words: Vec<_> = segment("Die E-Mail über Straße geht's")
            .into_iter()
            .filter(|s| s.kind == SegmentKind::Word)
            .map(|s| s.text)
            .collect();
        assert_eq!(words, vec!["Die", "E-Mail", "über", "Straße", "geht's"]);
        let keys: Vec<_> = segment("E-Mail")
            .into_iter()
            .filter_map(|s| s.key)
            .collect();
        assert_eq!(keys, vec!["e-mail"]);
    }

    #[test]
    fn punctuation_and_numbers_are_not_terms() {
        let segs = segment("3 3D 42,5");
        assert!(segs
            .iter()
            .any(|s| s.kind == SegmentKind::Number && s.text == "3D"));
        assert!(segs
            .iter()
            .any(|s| s.kind == SegmentKind::Punct && s.text == ","));
        assert!(segs.iter().all(|s| s.kind != SegmentKind::Word));
    }

    #[test]
    fn single_letters_and_alphanumeric_codes_are_not_terms() {
        let segs = segment("a B2 H1 3D USA E-Mail");
        let keys: Vec<_> = segs.iter().filter_map(|s| s.key.as_deref()).collect();
        assert_eq!(keys, vec!["usa", "e-mail"]);
        assert_eq!(word_tokens("a B2 USA"), vec!["USA"]);
        assert!(!is_single_word("a"));
        assert!(!is_single_word("B2"));
        assert!(is_single_word("USA"));
    }

    #[test]
    fn word_tokens_and_single_word_helpers() {
        assert_eq!(word_tokens("Haus, Häuser!"), vec!["Haus", "Häuser"]);
        assert!(is_single_word("E-Mail"));
        assert!(is_single_word("Haus"));
        assert!(!is_single_word("z. B."));
        assert!(!is_single_word("zwei Wörter"));
        assert!(!is_single_word(""));
    }

    #[test]
    fn tokenize_with_offsets_slices_back_to_the_input() {
        let text = "Hallo, Welt! Straße 42";
        for token in tokenize_with_offsets(text) {
            assert_eq!(&text[token.start..token.end], token.text);
        }
        let keys: Vec<_> = tokenize_with_offsets(text)
            .into_iter()
            .filter_map(|token| token.key)
            .collect();
        assert_eq!(keys, vec!["hallo", "welt", "straße"]);
    }

    #[test]
    fn is_single_word_requires_exactly_one_word_segment() {
        assert!(!is_single_word("Haus,"));
        assert!(!is_single_word("(Haus)"));
        assert!(!is_single_word("Haus 42"));
        assert!(!is_single_word("   "));
        assert!(is_single_word(" geht's "));
    }
}
