//! Transient subtitle cue tokenization for the Player tab.
//!
//! Cues are tokenized with the same segmenter and vocabulary span builder as
//! the Reader, but without a book text id or book-specific lemma hints.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::Connection;

use crate::services::reader::{build_paragraph, load_span_terms, ParagraphContext, WordSpan};
use crate::services::subtitles::SubtitleCue;
use crate::text::{segment, Segment};

/// A subtitle cue ready for rendering as interactive HTML spans.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerCueView {
    pub start_ms: i64,
    pub end_ms: i64,
    pub lines: Vec<Vec<WordSpan>>,
}

/// Tokenizes parsed subtitle cues with current vocabulary statuses and panel
/// links. All cue keys are looked up in one batch; no database rows are
/// written.
pub fn build_player_cues(conn: &Connection, cues: &[SubtitleCue]) -> Result<Vec<PlayerCueView>> {
    let mut segmented_cues: Vec<Vec<Vec<Segment>>> = Vec::with_capacity(cues.len());
    let mut seen_keys = HashSet::new();
    let mut keys = Vec::new();

    for cue in cues {
        let mut lines = Vec::with_capacity(cue.lines.len());
        for line in &cue.lines {
            let segments = segment(line);
            for item in &segments {
                if let Some(key) = &item.key {
                    if seen_keys.insert(key.clone()) {
                        keys.push(key.clone());
                    }
                }
            }
            lines.push(segments);
        }
        segmented_cues.push(lines);
    }

    let span_terms = load_span_terms(conn, &keys)?;
    let pos_hints = HashMap::new();
    let likely_names = HashSet::new();
    let context = ParagraphContext {
        terms: &span_terms.terms,
        pos_hints: &pos_hints,
        phrase_index: &span_terms.phrase_index,
        likely_names: &likely_names,
        parent_ranks: &span_terms.parent_ranks,
        stretch_limit: span_terms.stretch_limit,
        context: "player",
        text_id: None,
    };

    let mut views = Vec::with_capacity(cues.len());
    for (cue, line_segments) in cues.iter().zip(segmented_cues) {
        let cue_sentence = cue.lines.join(" ");
        let mut token_index = 0usize;
        let mut lines = Vec::with_capacity(line_segments.len());
        for segments in line_segments {
            let mut spans = build_paragraph(segments, &context);
            for span in &mut spans {
                if span.is_word {
                    span.sentence = cue_sentence.clone();
                    span.sentence_index = token_index;
                    token_index += 1;
                }
            }
            lines.push(spans);
        }
        views.push(PlayerCueView {
            start_ms: cue.start_ms,
            end_ms: cue.end_ms,
            lines,
        });
    }
    Ok(views)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Status;
    use crate::repo::TermRepo;
    use crate::services::parse_subtitles;

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    #[test]
    fn tokenizes_cues_with_statuses_meanings_and_player_panel_links() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "house", "", Some(10), Status::Known, &[])
            .unwrap();
        repo.upsert_seed("Baum", "tree", "", None, Status::Learning, &[])
            .unwrap();

        let parsed = parse_subtitles(
            b"1\n00:00:01,000 --> 00:00:02,000\nDas Haus am Baum.\n\n2\n00:00:03,000 --> 00:00:04,000\nKatze!\n",
        )
        .unwrap();
        let cues = build_player_cues(&conn, &parsed.cues).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].start_ms, 1_000);
        assert_eq!(cues[0].end_ms, 2_000);

        let spans: Vec<&WordSpan> = cues[0].lines[0].iter().filter(|span| span.is_word).collect();
        let haus = spans.iter().find(|span| span.key == "haus").unwrap();
        assert_eq!(haus.status_class, "status-known");
        assert_eq!(haus.meaning, "house");
        assert!(haus.has_meaning);
        assert!(haus.panel_url.starts_with("/terms/"));
        assert!(haus.panel_url.contains("context=player"));
        assert!(!haus.panel_url.contains("text_id"));

        let baum = spans.iter().find(|span| span.key == "baum").unwrap();
        assert_eq!(baum.status_class, "status-learning");
        let katze = cues[1].lines[0]
            .iter()
            .find(|span| span.key == "katze")
            .unwrap();
        assert_eq!(katze.status_class, "status-unknown");
        assert_eq!(katze.term_id, 0);
        assert!(katze.panel_url.starts_with("/terms/panel?key=katze&"));
        assert!(katze.panel_url.contains("context=player"));
        assert!(!katze.panel_url.contains("text_id"));
    }
}
