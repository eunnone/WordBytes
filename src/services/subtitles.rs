//! SRT/VTT subtitle parsing for the session-only Player tab.
//!
//! Files are transient: parse the bytes, normalize timing and markup, and
//! return timed cue lines to the tokenizer. Nothing is persisted.

use anyhow::{anyhow, Result};

/// One timed subtitle cue with cleaned non-empty display lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleCue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub lines: Vec<String>,
}

/// Parsed subtitle cues plus the number of blocks that could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSubtitles {
    pub cues: Vec<SubtitleCue>,
    pub skipped: usize,
}

/// Parses an `.srt` or `.vtt` subtitle file from raw bytes.
pub fn parse_subtitles(bytes: &[u8]) -> Result<ParsedSubtitles> {
    if bytes.is_empty() {
        return Err(anyhow!("the subtitle file is empty"));
    }
    let text = decode_subtitle_bytes(bytes);
    if text.trim().is_empty() {
        return Err(anyhow!("the subtitle file is empty"));
    }
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let is_vtt = normalized.trim_start().starts_with("WEBVTT");
    let blocks = split_blocks(&normalized);
    let mut cues = Vec::new();
    let mut skipped = 0usize;

    for block in blocks {
        let lines: Vec<&str> = block.lines().collect();
        let first = lines.first().map(|line| line.trim()).unwrap_or("");
        if is_vtt
            && (first.starts_with("WEBVTT")
                || first.starts_with("NOTE")
                || first.starts_with("STYLE")
                || first.starts_with("REGION"))
        {
            continue;
        }
        let Some(timing_index) = lines.iter().position(|line| line.contains("-->")) else {
            skipped += 1;
            continue;
        };
        let Some((start_ms, end_ms)) = parse_timing_line(lines[timing_index]) else {
            skipped += 1;
            continue;
        };
        if end_ms <= start_ms {
            skipped += 1;
            continue;
        }
        let mut cue_lines = Vec::new();
        for raw_line in &lines[timing_index + 1..] {
            let cleaned = clean_subtitle_line(raw_line);
            if !cleaned.is_empty() {
                cue_lines.push(cleaned);
            }
        }
        if cue_lines.is_empty() {
            skipped += 1;
            continue;
        }
        cues.push(SubtitleCue {
            start_ms,
            end_ms,
            lines: cue_lines,
        });
    }

    if cues.is_empty() {
        return Err(anyhow!("no valid subtitle cues were found"));
    }
    cues.sort_by_key(|cue| cue.start_ms);
    Ok(ParsedSubtitles { cues, skipped })
}

pub(crate) fn decode_subtitle_bytes(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
    }
}

fn split_blocks(text: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in text.split('\n') {
        if line.trim().is_empty() {
            if !current.is_empty() {
                blocks.push(current.join("\n"));
                current.clear();
            }
        } else {
            current.push(line);
        }
    }
    if !current.is_empty() {
        blocks.push(current.join("\n"));
    }
    blocks
}

fn parse_timing_line(line: &str) -> Option<(i64, i64)> {
    let (start, rest) = line.split_once("-->")?;
    let start_ms = parse_timestamp(start.trim())?;
    let end_token = rest.split_whitespace().next()?;
    let end_ms = parse_timestamp(end_token)?;
    Some((start_ms, end_ms))
}

fn parse_timestamp(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    let separator = raw.rfind(|ch| ch == ',' || ch == '.')?;
    let (clock, fraction) = raw.split_at(separator);
    let fraction = &fraction[1..];
    if fraction.is_empty()
        || fraction.len() > 3
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let fraction_value: i64 = fraction.parse().ok()?;
    let millis = match fraction.len() {
        1 => fraction_value * 100,
        2 => fraction_value * 10,
        3 => fraction_value,
        _ => return None,
    };
    let parts: Vec<&str> = clock.split(':').collect();
    let (hours, minutes, seconds) = match parts.as_slice() {
        [hours, minutes, seconds] => (
            hours.parse::<i64>().ok()?,
            minutes.parse::<i64>().ok()?,
            seconds.parse::<i64>().ok()?,
        ),
        [minutes, seconds] => (
            0,
            minutes.parse::<i64>().ok()?,
            seconds.parse::<i64>().ok()?,
        ),
        _ => return None,
    };
    if hours < 0 || !(0..60).contains(&minutes) || !(0..60).contains(&seconds) {
        return None;
    }
    Some(((hours * 3_600 + minutes * 60 + seconds) * 1_000) + millis)
}

pub(crate) fn clean_subtitle_line(line: &str) -> String {
    let without_overrides = strip_ass_overrides(line);
    let without_tags = strip_html_tags(&without_overrides);
    let decoded = decode_html_entities(&without_tags);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Removes ASS/SSA override blocks such as `{\an8}`.
fn strip_ass_overrides(line: &str) -> String {
    let mut output = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(position) = rest.find("{\\") {
        output.push_str(&rest[..position]);
        let after = &rest[position + 2..];
        if let Some(end) = after.find('}') {
            rest = &after[end + 1..];
        } else {
            output.push_str("{\\");
            rest = after;
            break;
        }
    }
    output.push_str(rest);
    output
}

/// Removes simple HTML-style subtitle tags such as `<i>` or `<font ...>`.
fn strip_html_tags(line: &str) -> String {
    let mut output = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '<'
            && matches!(
                chars.peek(),
                Some(next) if next.is_ascii_alphabetic() || *next == '/'
            )
        {
            let mut consumed = String::new();
            let mut closed = false;
            while let Some(next) = chars.next() {
                consumed.push(next);
                if next == '>' {
                    closed = true;
                    break;
                }
            }
            if !closed {
                output.push('<');
                output.push_str(&consumed);
            }
            continue;
        }
        output.push(character);
    }
    output
}

fn decode_html_entities(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(position) = rest.find('&') {
        output.push_str(&rest[..position]);
        let after = &rest[position + 1..];
        let Some(semicolon) = after.find(';').filter(|index| *index <= 10) else {
            output.push('&');
            rest = after;
            continue;
        };
        let entity = &after[..semicolon];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{00A0}'),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => entity[1..]
                .parse::<u32>()
                .ok()
                .and_then(char::from_u32),
            _ => None,
        };
        if let Some(character) = decoded {
            output.push(character);
            rest = &after[semicolon + 1..];
        } else {
            output.push('&');
            rest = after;
        }
    }
    output.push_str(rest);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_srt_cues_and_cleans_markup() {
        let input = b"\xEF\xBB\xBF1\r\n00:00:00,500 --> 00:00:02,250\r\n<i>Hallo</i> {\x5can8}Welt\r\nZweite Zeile\r\n\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\nTsch\xc3\xbcss!\r\n";
        let parsed = parse_subtitles(input).unwrap();
        assert_eq!(parsed.skipped, 0);
        assert_eq!(parsed.cues.len(), 2);
        assert_eq!(
            parsed.cues[0],
            SubtitleCue {
                start_ms: 500,
                end_ms: 2_250,
                lines: vec!["Hallo Welt".into(), "Zweite Zeile".into()]
            }
        );
        assert_eq!(
            parsed.cues[1],
            SubtitleCue {
                start_ms: 3_000,
                end_ms: 4_000,
                lines: vec!["Tschüss!".into()]
            }
        );
    }

    #[test]
    fn parses_vtt_header_settings_notes_and_short_timestamps() {
        let input = "WEBVTT - Demo\n\nNOTE this is a comment\nspanning lines\n\ncue-id\n00:01.500 --> 00:03.250 align:start position:10%\nHallo &amp; <b>Tschüss</b>\na &lt; b\n\n00:00:04.000 --> 00:00:05.000\nEnde\n";
        let parsed = parse_subtitles(input.as_bytes()).unwrap();
        assert_eq!(parsed.cues.len(), 2);
        assert_eq!(
            parsed.cues[0],
            SubtitleCue {
                start_ms: 1_500,
                end_ms: 3_250,
                lines: vec!["Hallo & Tschüss".into(), "a < b".into()]
            }
        );
        assert_eq!(
            parsed.cues[1],
            SubtitleCue {
                start_ms: 4_000,
                end_ms: 5_000,
                lines: vec!["Ende".into()]
            }
        );
    }

    #[test]
    fn falls_back_to_windows_1252() {
        let input = b"1\n00:00:00,000 --> 00:00:01,000\nSch\xf6n\n";
        let parsed = parse_subtitles(input).unwrap();
        assert_eq!(parsed.cues[0].lines, vec!["Schön".to_string()]);
    }

    #[test]
    fn skips_invalid_blocks_and_rejects_empty_files() {
        let input = b"1\nnot a timing line\nHallo\n\n2\n00:00:05,000 --> 00:00:04,000\nBackwards\n\n3\n00:00:06,000 --> 00:00:07,000\nGueltig\n";
        let parsed = parse_subtitles(input).unwrap();
        assert_eq!(parsed.skipped, 2);
        assert_eq!(parsed.cues.len(), 1);
        assert_eq!(parsed.cues[0].lines, vec!["Gueltig".to_string()]);

        assert!(parse_subtitles(b"").is_err());
        assert!(parse_subtitles(b"1\nnot a cue\n").is_err());
    }

    #[test]
    fn timestamp_parser_handles_short_and_long_forms() {
        assert_eq!(parse_timestamp("00:01.5"), Some(1_500));
        assert_eq!(parse_timestamp("01:02:03,004"), Some(3_723_004));
        assert_eq!(parse_timestamp("1:60:00.000"), None);
        assert_eq!(parse_timestamp("nope"), None);
    }
}
