//! Semantic inline formatting and block structure for imported texts.
//!
//! A [`StyledText`] is plain text plus formatting *runs* (byte ranges with a
//! flag bitmask) and per-paragraph block marks. The plain text stays the
//! single source of truth for tokenization, search and stats; runs are a
//! sidecar (persisted as JSON in `pages.formats`) that only the reader reads.

use std::ops::Range;

/// Bold (`<strong>`, `**…**`, CSS `font-weight`).
pub const FMT_BOLD: u8 = 1;
/// Italic (`<em>`, `*…*`, CSS `font-style`).
pub const FMT_ITALIC: u8 = 2;
/// Underline (`<u>`, CSS `text-decoration: underline`).
pub const FMT_UNDERLINE: u8 = 4;
/// Strikethrough (`<s>`/`<del>`, `~~…~~`).
pub const FMT_STRIKE: u8 = 8;
/// Superscript (`<sup>`, CSS `vertical-align: super`).
pub const FMT_SUPER: u8 = 16;
/// Subscript (`<sub>`, CSS `vertical-align: sub`).
pub const FMT_SUB: u8 = 32;
/// Inline code (`` `…` ``, `<code>`, monospace CSS).
pub const FMT_CODE: u8 = 64;
/// Small caps (CSS `font-variant: small-caps`).
pub const FMT_SMALLCAPS: u8 = 128;

/// CSS classes for a flag bitmask, in a fixed order; empty when no flags.
pub fn format_class(flags: u8) -> String {
    let mut classes = Vec::new();
    if flags & FMT_BOLD != 0 {
        classes.push("fmt-bold");
    }
    if flags & FMT_ITALIC != 0 {
        classes.push("fmt-italic");
    }
    if flags & FMT_UNDERLINE != 0 {
        classes.push("fmt-underline");
    }
    if flags & FMT_STRIKE != 0 {
        classes.push("fmt-strike");
    }
    if flags & FMT_SUPER != 0 {
        classes.push("fmt-sup");
    }
    if flags & FMT_SUB != 0 {
        classes.push("fmt-sub");
    }
    if flags & FMT_CODE != 0 {
        classes.push("fmt-code");
    }
    if flags & FMT_SMALLCAPS != 0 {
        classes.push("fmt-smallcaps");
    }
    classes.join(" ")
}

/// One formatted byte range over [`StyledText::text`] (UTF-8 byte offsets).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatRun {
    pub start: usize,
    pub end: usize,
    pub flags: u8,
}

/// Semantic kind of one paragraph; paragraphs are separated by blank lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlockKind {
    #[default]
    Normal,
    /// In-body subheading, level 1–6. Chapter-leading headings are consumed
    /// as chapter titles at import and never reach the reader as blocks.
    Heading(u8),
    Blockquote,
    /// List item; `number` is the 1-based ordinal for ordered lists.
    ListItem {
        ordered: bool,
        number: u32,
        depth: u8,
    },
    /// Preformatted/code block; internal newlines are preserved.
    CodeBlock,
    /// Scene break (`* * *`, `<hr>`); rendered as a centered marker.
    SceneBreak,
}

impl BlockKind {
    fn encode(self) -> String {
        match self {
            BlockKind::Normal => "normal".to_string(),
            BlockKind::Heading(level) => format!("h{}", level.clamp(1, 6)),
            BlockKind::Blockquote => "quote".to_string(),
            BlockKind::CodeBlock => "code".to_string(),
            BlockKind::SceneBreak => "scene".to_string(),
            BlockKind::ListItem {
                ordered,
                number,
                depth,
            } => {
                if ordered {
                    format!("ol{}~{}", number.max(1), depth)
                } else {
                    format!("li~{}", depth)
                }
            }
        }
    }

    fn decode(code: &str) -> Option<BlockKind> {
        match code {
            "normal" => Some(BlockKind::Normal),
            "quote" => Some(BlockKind::Blockquote),
            "code" => Some(BlockKind::CodeBlock),
            "scene" => Some(BlockKind::SceneBreak),
            _ if code.starts_with('h') && code.len() == 2 => {
                let level = code[1..].parse::<u8>().ok()?;
                (1..=6).contains(&level).then_some(BlockKind::Heading(level))
            }
            _ if code.starts_with("ol") => {
                let (num, depth) = code[2..].split_once('~')?;
                Some(BlockKind::ListItem {
                    ordered: true,
                    number: num.parse().ok()?,
                    depth: depth.parse().ok()?,
                })
            }
            _ if code.starts_with("li~") => Some(BlockKind::ListItem {
                ordered: false,
                number: 0,
                depth: code[3..].parse().ok()?,
            }),
            _ => None,
        }
    }
}

/// Block kind attached to the paragraph with this index (blank-line order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockMark {
    pub paragraph: usize,
    pub kind: BlockKind,
}

/// Plain text plus formatting sidecar data.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StyledText {
    pub text: String,
    pub runs: Vec<FormatRun>,
    pub blocks: Vec<BlockMark>,
}

impl StyledText {
    /// Styled text without any formatting.
    pub fn plain(text: impl Into<String>) -> Self {
        StyledText {
            text: text.into(),
            runs: Vec::new(),
            blocks: Vec::new(),
        }
    }

    /// True when there is nothing to store or render differently.
    pub fn is_plain(&self) -> bool {
        self.runs.is_empty() && self.blocks.is_empty()
    }

    /// Block kind of the paragraph at `index` (`Normal` when unmarked).
    pub fn kind_for_paragraph(&self, index: usize) -> BlockKind {
        self.blocks
            .iter()
            .find(|mark| mark.paragraph == index)
            .map(|mark| mark.kind)
            .unwrap_or_default()
    }

    /// Byte ranges of the blank-line-separated paragraphs, in order. The
    /// ranges exclude the separators, mirroring `text.split("\n\n")`.
    pub fn paragraph_ranges(&self) -> Vec<Range<usize>> {
        paragraph_ranges(&self.text)
    }

    /// Union of flags of all runs overlapping `range`.
    pub fn flags_at(&self, range: Range<usize>) -> u8 {
        let mut flags = 0u8;
        for run in &self.runs {
            if run.start < range.end && range.start < run.end {
                flags |= run.flags;
            }
        }
        flags
    }

    /// The slice of this text; runs are clamped and shifted. Block marks are
    /// dropped (the caller tracks the block kind of the slice).
    pub fn slice(&self, range: Range<usize>) -> StyledText {
        let start = range.start.min(self.text.len());
        let end = range.end.min(self.text.len()).max(start);
        let runs = self
            .runs
            .iter()
            .filter_map(|run| {
                let s = run.start.max(start);
                let e = run.end.min(end);
                if s < e {
                    Some(FormatRun {
                        start: s - start,
                        end: e - start,
                        flags: run.flags,
                    })
                } else {
                    None
                }
            })
            .collect();
        StyledText {
            text: self.text[start..end].to_string(),
            runs,
            blocks: Vec::new(),
        }
    }

    /// Concatenates styled texts paragraph by paragraph (blank-line joins),
    /// shifting runs and paragraph indices.
    pub fn concat(pieces: &[StyledText]) -> StyledText {
        let mut builder = StyledBuilder::new();
        for piece in pieces {
            for (index, range) in piece.paragraph_ranges().into_iter().enumerate() {
                let slice = piece.slice(range);
                if slice.text.is_empty() {
                    continue;
                }
                builder.add_styled_paragraph(
                    piece.kind_for_paragraph(index),
                    &slice.text,
                    &slice.runs,
                );
            }
        }
        builder.build()
    }

    /// Serializes runs and block marks as JSON, or `None` for plain text.
    pub fn to_payload(&self) -> Option<String> {
        if self.is_plain() {
            return None;
        }
        let runs: Vec<serde_json::Value> = self
            .runs
            .iter()
            .map(|run| serde_json::json!([run.start, run.end, run.flags]))
            .collect();
        let blocks: Vec<serde_json::Value> = self
            .blocks
            .iter()
            .map(|mark| serde_json::json!([mark.paragraph, mark.kind.encode()]))
            .collect();
        Some(serde_json::json!({ "runs": runs, "blocks": blocks }).to_string())
    }

    /// Inverse of [`StyledText::to_payload`]. Defensive: invalid entries are
    /// dropped and ranges clamped to char boundaries of `text`.
    pub fn from_payload(text: String, payload: &str) -> StyledText {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(payload) else {
            return StyledText::plain(text);
        };
        let clamp = |offset: usize| -> usize {
            let mut offset = offset.min(text.len());
            while offset > 0 && !text.is_char_boundary(offset) {
                offset -= 1;
            }
            offset
        };
        let mut runs = Vec::new();
        if let Some(array) = value.get("runs").and_then(|v| v.as_array()) {
            for entry in array {
                let Some(parts) = entry.as_array() else { continue };
                let (Some(start), Some(end), Some(flags)) = (
                    parts.first().and_then(|v| v.as_u64()),
                    parts.get(1).and_then(|v| v.as_u64()),
                    parts.get(2).and_then(|v| v.as_u64()),
                ) else {
                    continue;
                };
                let (start, end) = (
                    clamp(start as usize),
                    clamp((end as usize).min(text.len())),
                );
                if start < end && flags > 0 && flags <= u8::MAX as u64 {
                    runs.push(FormatRun {
                        start,
                        end,
                        flags: flags as u8,
                    });
                }
            }
        }
        let mut blocks = Vec::new();
        if let Some(array) = value.get("blocks").and_then(|v| v.as_array()) {
            for entry in array {
                let Some(parts) = entry.as_array() else { continue };
                let (Some(paragraph), Some(code)) = (
                    parts.first().and_then(|v| v.as_u64()),
                    parts.get(1).and_then(|v| v.as_str()),
                ) else {
                    continue;
                };
                if let Some(kind) = BlockKind::decode(code) {
                    if kind != BlockKind::Normal {
                        blocks.push(BlockMark {
                            paragraph: paragraph as usize,
                            kind,
                        });
                    }
                }
            }
        }
        let mut styled = StyledText {
            text,
            runs,
            blocks,
        };
        styled.normalize_runs();
        styled
    }

    /// Sorts runs, drops empty/zero ones and merges adjacent equal flags.
    pub fn normalize_runs(&mut self) {
        self.runs.retain(|run| run.start < run.end && run.flags != 0);
        self.runs
            .sort_by_key(|run| (run.start, run.end, run.flags));
        let mut merged: Vec<FormatRun> = Vec::with_capacity(self.runs.len());
        for run in self.runs.drain(..) {
            let merges = matches!(merged.last(), Some(last) if last.end == run.start && last.flags == run.flags);
            if merges {
                merged.last_mut().expect("checked above").end = run.end;
                continue;
            }
            merged.push(run);
        }
        self.runs = merged;
        self.blocks.sort_by_key(|mark| mark.paragraph);
        self.blocks.dedup_by_key(|mark| mark.paragraph);
    }
}

/// Byte ranges of the blank-line-separated paragraphs of `text`.
pub fn paragraph_ranges(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0usize;
    let bytes = text.as_bytes();
    let mut index = 0usize;
    while index + 1 < bytes.len() {
        if bytes[index] == b'\n' && bytes[index + 1] == b'\n' {
            ranges.push(start..index);
            index += 2;
            start = index;
        } else {
            index += 1;
        }
    }
    ranges.push(start..text.len());
    ranges
}

/// Normalizes `(text, flags)` segments into plain text plus runs: whitespace
/// collapses to single spaces (or, with `preserve`, newlines and indentation
/// survive), invisible characters are dropped, ends are trimmed.
pub fn normalize_segments(segments: &[(String, u8)], preserve: bool) -> (String, Vec<FormatRun>) {
    let mut out = String::new();
    let mut runs: Vec<FormatRun> = Vec::new();
    let mut pending_space: Option<u8> = None;
    let mut pending_newlines = 0usize;
    let mut pending_newline_flags = 0u8;

    fn push_run(runs: &mut Vec<FormatRun>, start: usize, end: usize, flags: u8) {
        if flags == 0 || start >= end {
            return;
        }
        let merges = matches!(runs.last(), Some(last) if last.end == start && last.flags == flags);
        if merges {
            runs.last_mut().expect("checked above").end = end;
            return;
        }
        runs.push(FormatRun { start, end, flags });
    }

    for (segment, flags) in segments {
        for ch in segment.chars() {
            if matches!(ch, '\u{00AD}' | '\u{200B}' | '\u{200C}' | '\u{200D}') {
                continue;
            }
            if preserve && ch == '\n' {
                pending_space = None;
                pending_newlines += 1;
                pending_newline_flags = *flags;
                continue;
            }
            let ch = if ch == '\u{00A0}' { ' ' } else { ch };
            if ch.is_whitespace() {
                if preserve && pending_newlines > 0 && !out.is_empty() {
                    // Emit the pending newlines first; indentation after
                    // them is then kept verbatim.
                    let emit = pending_newlines.min(2);
                    pending_newlines = 0;
                    for _ in 0..emit {
                        let start = out.len();
                        out.push('\n');
                        push_run(&mut runs, start, out.len(), pending_newline_flags);
                    }
                    let start = out.len();
                    out.push(ch);
                    push_run(&mut runs, start, out.len(), *flags);
                } else if pending_space.is_none() && !out.is_empty() {
                    pending_space = Some(*flags);
                }
                continue;
            }
            if preserve && pending_newlines > 0 && !out.is_empty() {
                let emit = pending_newlines.min(2);
                for _ in 0..emit {
                    let start = out.len();
                    out.push('\n');
                    push_run(&mut runs, start, out.len(), pending_newline_flags);
                }
            }
            pending_newlines = 0;
            if let Some(space_flags) = pending_space.take() {
                let start = out.len();
                out.push(' ');
                push_run(&mut runs, start, out.len(), space_flags);
            }
            let start = out.len();
            out.push(ch);
            push_run(&mut runs, start, out.len(), *flags);
        }
    }
    let trimmed_len = out.trim_end().len();
    out.truncate(trimmed_len);
    for run in runs.iter_mut() {
        run.end = run.end.min(trimmed_len);
    }
    runs.retain(|run| run.start < run.end);
    (out, runs)
}

/// Builds a [`StyledText`] paragraph by paragraph.
#[derive(Default)]
pub struct StyledBuilder {
    text: String,
    runs: Vec<FormatRun>,
    blocks: Vec<BlockMark>,
    paragraphs: usize,
}

impl StyledBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one paragraph from `(text, flags)` segments. Empty paragraphs
    /// are skipped.
    pub fn add_paragraph(&mut self, kind: BlockKind, segments: &[(String, u8)], preserve: bool) {
        let (text, runs) = normalize_segments(segments, preserve);
        self.add_styled_paragraph(kind, &text, &runs);
    }

    /// Adds one already-normalized paragraph with runs relative to it.
    pub fn add_styled_paragraph(&mut self, kind: BlockKind, text: &str, runs: &[FormatRun]) {
        if text.is_empty() {
            return;
        }
        if !self.text.is_empty() {
            self.text.push_str("\n\n");
        }
        let base = self.text.len();
        self.text.push_str(text);
        for run in runs {
            if run.start < run.end && run.end <= text.len() {
                self.runs.push(FormatRun {
                    start: base + run.start,
                    end: base + run.end,
                    flags: run.flags,
                });
            }
        }
        if kind != BlockKind::Normal {
            self.blocks.push(BlockMark {
                paragraph: self.paragraphs,
                kind,
            });
        }
        self.paragraphs += 1;
    }

    pub fn build(self) -> StyledText {
        let mut styled = StyledText {
            text: self.text,
            runs: self.runs,
            blocks: self.blocks,
        };
        styled.normalize_runs();
        styled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn styled(segs: &[(&str, u8)]) -> StyledText {
        let segments: Vec<(String, u8)> =
            segs.iter().map(|(t, f)| (t.to_string(), *f)).collect();
        let mut builder = StyledBuilder::new();
        builder.add_paragraph(BlockKind::Normal, &segments, false);
        builder.build()
    }

    #[test]
    fn normalization_collapses_whitespace_and_keeps_flags() {
        let s = styled(&[("Der ", 0), ("Hund", FMT_BOLD), ("  schläft\n\n gut.", FMT_ITALIC)]);
        assert_eq!(s.text, "Der Hund schläft gut.");
        assert_eq!(s.flags_at(4..8), FMT_BOLD);
        assert_eq!(s.flags_at(15..19), FMT_ITALIC);
        assert_eq!(s.flags_at(0..3), 0);
    }

    #[test]
    fn preserve_keeps_newlines_and_indentation() {
        let segments = vec![("fn x() {\n  return 1;\n}\n".to_string(), FMT_CODE)];
        let mut builder = StyledBuilder::new();
        builder.add_paragraph(BlockKind::CodeBlock, &segments, true);
        let s = builder.build();
        assert_eq!(s.text, "fn x() {\n  return 1;\n}");
        assert_eq!(s.kind_for_paragraph(0), BlockKind::CodeBlock);
    }

    #[test]
    fn payload_roundtrips_and_clamps() {
        let mut builder = StyledBuilder::new();
        builder.add_paragraph(
            BlockKind::Heading(2),
            &[("Titel".to_string(), FMT_BOLD)],
            false,
        );
        builder.add_paragraph(
            BlockKind::ListItem {
                ordered: true,
                number: 3,
                depth: 1,
            },
            &[("Punkt".to_string(), 0)],
            false,
        );
        let s = builder.build();
        let payload = s.to_payload().unwrap();
        let back = StyledText::from_payload(s.text.clone(), &payload);
        assert_eq!(back, s);

        let broken = StyledText::from_payload(
            "Hallo".to_string(),
            "{\"runs\":[[0,999,1],[3,2,4]],\"blocks\":[[0,\"h9\"],[0,\"quote\"]]}",
        );
        assert_eq!(broken.flags_at(0..5), FMT_BOLD);
        assert_eq!(broken.kind_for_paragraph(0), BlockKind::Blockquote);
        assert!(StyledText::from_payload("x".to_string(), "not json").is_plain());
    }

    #[test]
    fn slice_clamps_and_shifts_runs() {
        let s = styled(&[("abcdefgh", FMT_BOLD)]);
        let slice = s.slice(3..6);
        assert_eq!(slice.text, "def");
        assert_eq!(slice.runs, vec![FormatRun { start: 0, end: 3, flags: FMT_BOLD }]);
        // Runs entirely before the slice must not underflow the shift.
        let before = styled(&[("ab", FMT_BOLD), ("cdef", 0)]);
        assert!(before.slice(2..5).runs.is_empty());
        assert_eq!(before.slice(2..5).text, "cde");
    }

    #[test]
    fn format_class_lists_flags_in_order() {
        assert_eq!(format_class(0), "");
        assert_eq!(
            format_class(FMT_ITALIC | FMT_BOLD | FMT_SUPER),
            "fmt-bold fmt-italic fmt-sup"
        );
    }
}
