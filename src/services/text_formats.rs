//! Text format parsers for imports. Each parser recognizes uploaded
//! bytes and turns them into a `ParsedText` (title plus chapters of
//! plain text) ready for page splitting in `text_import`. Adding a new
//! format means adding one `TextParser` implementation to `parsers()`;
//! handlers and importers stay unchanged.

use crate::i18n::Lang;
use crate::services::epub::{is_epub, parse_epub, EpubChapter, EpubError};

/// A parsed text ready for page splitting. EPUB books are the current
/// full implementation; plain text becomes a single chapter.
pub type ParsedText = crate::services::epub::EpubBook;

/// Maximum size of a plain-text upload.
pub const MAX_PLAIN_BYTES: usize = 10 * 1024 * 1024;

/// Errors a text parser can return. The web layer maps `TooLarge` and
/// `InvalidUtf8` to localized 400 responses; other errors are shown in
/// the import form.
#[derive(Debug, thiserror::Error)]
pub enum TextParseError {
    #[error(transparent)]
    Epub(#[from] EpubError),
    #[error("plain text upload too large")]
    TooLarge,
    #[error("plain text upload is not valid UTF-8")]
    InvalidUtf8,
    #[error("{0:#}")]
    Other(#[from] anyhow::Error),
}

/// Result type of text parsers.
pub type Result<T> = std::result::Result<T, TextParseError>;

/// A parser for one uploaded text format.
pub trait TextParser: Send + Sync {
    /// Value stored as `texts.source` for imports through this parser.
    fn source_kind(&self) -> &'static str;

    /// Whether this parser wants the given upload.
    fn matches(&self, filename: Option<&str>, bytes: &[u8]) -> bool;

    /// Metadata title of the parsed text, if the format provides one.
    fn title_hint<'a>(&self, parsed: &'a ParsedText) -> Option<&'a str> {
        let _ = parsed;
        None
    }

    /// Parses the upload into a `ParsedText`.
    fn parse(&self, bytes: &[u8], lang: Lang) -> Result<ParsedText>;
}

/// EPUB parser (ZIP container with XHTML spine documents).
pub struct EpubParser;

impl TextParser for EpubParser {
    fn source_kind(&self) -> &'static str {
        "epub"
    }

    fn matches(&self, filename: Option<&str>, bytes: &[u8]) -> bool {
        is_epub(filename, bytes)
    }

    fn title_hint<'a>(&self, parsed: &'a ParsedText) -> Option<&'a str> {
        parsed.title.as_deref()
    }

    fn parse(&self, bytes: &[u8], lang: Lang) -> Result<ParsedText> {
        Ok(parse_epub(bytes, lang)?)
    }
}

/// Plain-text fallback parser: UTF-8 `.txt`/`.md` uploads and pasted-like
/// file content, as a single chapter.
pub struct TxtParser;

impl TextParser for TxtParser {
    fn source_kind(&self) -> &'static str {
        "paste"
    }

    fn matches(&self, _filename: Option<&str>, _bytes: &[u8]) -> bool {
        true
    }

    fn parse(&self, bytes: &[u8], _lang: Lang) -> Result<ParsedText> {
        if bytes.len() > MAX_PLAIN_BYTES {
            return Err(TextParseError::TooLarge);
        }
        let text = String::from_utf8(bytes.to_vec()).map_err(|_| TextParseError::InvalidUtf8)?;
        Ok(ParsedText {
            title: None,
            chapters: vec![EpubChapter {
                title: String::new(),
                content: text,
            }],
        })
    }
}

/// All registered parsers, in matching order. The last entry is the
/// fallback that matches everything.
pub fn parsers() -> Vec<Box<dyn TextParser>> {
    vec![Box::new(EpubParser), Box::new(TxtParser)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_parser_reads_utf8_and_rejects_the_rest() {
        let parsed = TxtParser.parse(b"Hallo Welt.", Lang::De).unwrap();
        assert_eq!(parsed.chapters[0].content, "Hallo Welt.");
        assert!(matches!(
            TxtParser.parse(&[0xff, 0xfe], Lang::De),
            Err(TextParseError::InvalidUtf8)
        ));
        assert!(matches!(
            TxtParser.parse(&vec![b'a'; MAX_PLAIN_BYTES + 1], Lang::De),
            Err(TextParseError::TooLarge)
        ));
    }

    #[test]
    fn registry_falls_back_to_plain_text() {
        let parser = parsers()
            .into_iter()
            .find(|parser| parser.matches(Some("notizen.txt"), b"Hallo."))
            .unwrap();
        assert_eq!(parser.source_kind(), "paste");
    }
}
