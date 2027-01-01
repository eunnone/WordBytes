//! Text format parsers for imports. Each parser recognizes uploaded
//! bytes and turns them into a `ParsedText` (title plus chapters of
//! plain text) ready for page splitting in `text_import`. Adding a new
//! format means adding one `TextParser` implementation to `parsers()`;
//! handlers and importers stay unchanged.

use crate::i18n::Lang;
use crate::services::epub::{is_epub, parse_epub, EpubChapter, EpubError};
use crate::text::{
    BlockKind, StyledBuilder, StyledText, FMT_BOLD, FMT_CODE, FMT_ITALIC, FMT_STRIKE, FMT_SUB,
    FMT_SUPER, FMT_UNDERLINE,
};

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
                formats: None,
            }],
        })
    }
}

/// Markdown parser (`.md`/`.markdown` uploads): inline emphasis becomes
/// formatting runs and block structure (headings, quotes, lists, code,
/// scene breaks) becomes block marks. Link targets are dropped, link text
/// is kept. Raw HTML blocks are ignored; inline HTML emphasis tags map to
/// the same flags.
pub struct MdParser;

impl TextParser for MdParser {
    fn source_kind(&self) -> &'static str {
        "md"
    }

    fn matches(&self, filename: Option<&str>, _bytes: &[u8]) -> bool {
        filename.is_some_and(|name| {
            let lower = name.to_ascii_lowercase();
            lower.ends_with(".md") || lower.ends_with(".markdown")
        })
    }

    fn parse(&self, bytes: &[u8], _lang: Lang) -> Result<ParsedText> {
        if bytes.len() > MAX_PLAIN_BYTES {
            return Err(TextParseError::TooLarge);
        }
        let text = String::from_utf8(bytes.to_vec()).map_err(|_| TextParseError::InvalidUtf8)?;
        let styled = parse_markdown(&text);
        Ok(ParsedText {
            title: None,
            chapters: vec![EpubChapter {
                title: String::new(),
                content: styled.text.clone(),
                formats: styled.to_payload(),
            }],
        })
    }
}

/// Accumulates Markdown events into a [`StyledText`].
struct MdState {
    builder: StyledBuilder,
    cur: Option<(BlockKind, Vec<(String, u8)>, bool)>,
    quote_depth: usize,
    lists: Vec<(bool, u64)>,
    items: Vec<BlockKind>,
    heading: Option<u8>,
    code: bool,
    bold: i32,
    italic: i32,
    strike: i32,
    html: u8,
    cell: Option<Vec<(String, u8)>>,
    row: Vec<Vec<(String, u8)>>,
}

impl MdState {
    fn new() -> Self {
        MdState {
            builder: StyledBuilder::new(),
            cur: None,
            quote_depth: 0,
            lists: Vec::new(),
            items: Vec::new(),
            heading: None,
            code: false,
            bold: 0,
            italic: 0,
            strike: 0,
            html: 0,
            cell: None,
            row: Vec::new(),
        }
    }

    fn flags(&self) -> u8 {
        let mut flags = self.html;
        if self.bold > 0 {
            flags |= FMT_BOLD;
        }
        if self.italic > 0 {
            flags |= FMT_ITALIC;
        }
        if self.strike > 0 {
            flags |= FMT_STRIKE;
        }
        flags
    }

    fn paragraph_kind(&self) -> BlockKind {
        if let Some(level) = self.heading {
            BlockKind::Heading(level)
        } else if let Some(kind) = self.items.last() {
            *kind
        } else if self.quote_depth > 0 {
            BlockKind::Blockquote
        } else {
            BlockKind::Normal
        }
    }

    fn ensure_cur(&mut self) {
        if self.cur.is_none() {
            let kind = self.paragraph_kind();
            self.cur = Some((kind, Vec::new(), false));
        }
    }

    fn push_text(&mut self, text: &str, extra: u8) {
        let flags = self.flags() | extra;
        if self.code {
            if let Some((_, segments, _)) = &mut self.cur {
                segments.push((text.to_string(), flags | FMT_CODE));
            }
            return;
        }
        if let Some(cell) = &mut self.cell {
            cell.push((text.to_string(), flags));
            return;
        }
        self.ensure_cur();
        if let Some((_, segments, _)) = &mut self.cur {
            segments.push((text.to_string(), flags));
        }
    }

    fn flush_cur(&mut self) {
        if let Some((kind, segments, preserve)) = self.cur.take() {
            self.builder.add_paragraph(kind, &segments, preserve);
        }
    }

    fn html_tag(&mut self, raw: &str) {
        let tag = raw.trim().to_ascii_lowercase();
        let (name, closing) = if let Some(rest) = tag.strip_prefix("</") {
            (rest.trim_end_matches('>').trim(), true)
        } else {
            (
                tag.trim_start_matches('<')
                    .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
                    .next()
                    .unwrap_or(""),
                false,
            )
        };
        let bit = match name {
            "strong" | "b" => FMT_BOLD,
            "em" | "i" => FMT_ITALIC,
            "u" | "ins" => FMT_UNDERLINE,
            "s" | "del" | "strike" => FMT_STRIKE,
            "sup" => FMT_SUPER,
            "sub" => FMT_SUB,
            "code" => FMT_CODE,
            "br" if !closing => {
                self.push_text(" ", 0);
                return;
            }
            _ => return,
        };
        if closing {
            self.html &= !bit;
        } else {
            self.html |= bit;
        }
    }
}

fn parse_markdown(text: &str) -> StyledText {
    use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

    let options = Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_TABLES;
    let mut state = MdState::new();

    for event in Parser::new_ext(text, options) {
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {
                    state.flush_cur();
                    state.ensure_cur();
                }
                Tag::Heading { level, .. } => {
                    state.flush_cur();
                    state.heading = Some(match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    });
                    state.ensure_cur();
                }
                Tag::BlockQuote(_) => state.quote_depth += 1,
                Tag::CodeBlock(_) => {
                    state.flush_cur();
                    state.code = true;
                    state.cur = Some((BlockKind::CodeBlock, Vec::new(), true));
                }
                Tag::List(start) => state.lists.push((start.is_some(), start.unwrap_or(1))),
                Tag::Item => {
                    state.flush_cur();
                    let depth = state.lists.len().saturating_sub(1) as u8;
                    let kind = match state.lists.last_mut() {
                        Some((true, next)) => {
                            let number = *next;
                            *next += 1;
                            BlockKind::ListItem {
                                ordered: true,
                                number: number as u32,
                                depth,
                            }
                        }
                        Some((false, _)) => BlockKind::ListItem {
                            ordered: false,
                            number: 0,
                            depth,
                        },
                        None => BlockKind::Normal,
                    };
                    state.items.push(kind);
                }
                Tag::Table(_) => state.flush_cur(),
                Tag::TableRow => {
                    state.cell = None;
                    state.row.clear();
                }
                Tag::TableCell => state.cell = Some(Vec::new()),
                Tag::Emphasis => state.italic += 1,
                Tag::Strong => state.bold += 1,
                Tag::Strikethrough => state.strike += 1,
                _ => {}
            },
            Event::End(end) => match end {
                TagEnd::Paragraph => state.flush_cur(),
                TagEnd::Heading(_) => {
                    state.flush_cur();
                    state.heading = None;
                }
                TagEnd::BlockQuote(_) => {
                    state.flush_cur();
                    state.quote_depth = state.quote_depth.saturating_sub(1);
                }
                TagEnd::CodeBlock => {
                    state.flush_cur();
                    state.code = false;
                }
                TagEnd::List(_) => {
                    state.flush_cur();
                    state.lists.pop();
                }
                TagEnd::Item => {
                    state.flush_cur();
                    state.items.pop();
                }
                TagEnd::TableCell => {
                    if let Some(cell) = state.cell.take() {
                        state.row.push(cell);
                    }
                }
                TagEnd::TableRow => {
                    if !state.row.is_empty() {
                        let mut segments: Vec<(String, u8)> = Vec::new();
                        for (index, cell) in state.row.drain(..).enumerate() {
                            if index > 0 {
                                segments.push((" · ".to_string(), 0));
                            }
                            segments.extend(cell);
                        }
                        state
                            .builder
                            .add_paragraph(BlockKind::Normal, &segments, false);
                    }
                }
                TagEnd::Emphasis => state.italic = (state.italic - 1).max(0),
                TagEnd::Strong => state.bold = (state.bold - 1).max(0),
                TagEnd::Strikethrough => state.strike = (state.strike - 1).max(0),
                _ => {}
            },
            Event::Text(text) => state.push_text(&text, 0),
            Event::Code(code) => state.push_text(&code, FMT_CODE),
            Event::SoftBreak | Event::HardBreak => state.push_text(" ", 0),
            Event::Rule => {
                state.flush_cur();
                state
                    .builder
                    .add_paragraph(BlockKind::SceneBreak, &[("* * *".to_string(), 0)], false);
            }
            Event::InlineHtml(html) => state.html_tag(&html),
            Event::FootnoteReference(name) => state.push_text(&name, FMT_SUPER),
            _ => {}
        }
    }
    state.flush_cur();
    state.builder.build()
}

/// All registered parsers, in matching order. The last entry is the
/// fallback that matches everything.
pub fn parsers() -> Vec<Box<dyn TextParser>> {
    vec![Box::new(EpubParser), Box::new(MdParser), Box::new(TxtParser)]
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
    fn markdown_parser_keeps_emphasis_and_blocks() {
        let md = "# Titel\n\nEin **fetter** und *kursiver* und ***beides*** Text mit ~~alt~~ und `Code`.\n\n- eins\n- zwei\n\n> Zitat hier.\n\n---\n";
        let parsed = MdParser
            .parse(md.as_bytes(), Lang::De)
            .expect("markdown parses");
        let chapter = &parsed.chapters[0];
        assert!(!chapter.content.contains("**"), "markers gone: {}", chapter.content);
        let styled =
            crate::text::StyledText::from_payload(chapter.content.clone(), chapter.formats.as_deref().unwrap());
        assert_eq!(styled.kind_for_paragraph(0), crate::text::BlockKind::Heading(1));
        let bold_at = styled.text.find("fetter").unwrap();
        assert_eq!(styled.flags_at(bold_at..bold_at + 6), crate::text::FMT_BOLD);
        let both_at = styled.text.find("beides").unwrap();
        assert_eq!(
            styled.flags_at(both_at..both_at + 6),
            crate::text::FMT_BOLD | crate::text::FMT_ITALIC
        );
        let code_at = styled.text.find("Code").unwrap();
        assert_eq!(styled.flags_at(code_at..code_at + 4), crate::text::FMT_CODE);
        let strike_at = styled.text.find("alt").unwrap();
        assert_eq!(styled.flags_at(strike_at..strike_at + 3), crate::text::FMT_STRIKE);
        assert_eq!(
            styled.kind_for_paragraph(2),
            crate::text::BlockKind::ListItem { ordered: false, number: 0, depth: 0 }
        );
        assert_eq!(styled.kind_for_paragraph(4), crate::text::BlockKind::Blockquote);
        assert_eq!(styled.kind_for_paragraph(5), crate::text::BlockKind::SceneBreak);
    }

    #[test]
    fn markdown_unmatched_markers_stay_literal() {
        let parsed = MdParser.parse(b"Ein ** offener Marker.", Lang::De).unwrap();
        assert!(parsed.chapters[0].content.contains("**"));
    }

    #[test]
    fn markdown_parser_matches_only_md_names() {
        assert!(MdParser.matches(Some("buch.md"), b""));
        assert!(MdParser.matches(Some("buch.MARKDOWN"), b""));
        assert!(!MdParser.matches(Some("buch.txt"), b"# x"));
        assert!(!MdParser.matches(None, b"# x"));
        let parser = parsers()
            .into_iter()
            .find(|parser| parser.matches(Some("buch.md"), b"# Titel"))
            .unwrap();
        assert_eq!(parser.source_kind(), "md");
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
