//! Reader service: prepares a page as paragraphs of [`WordSpan`]s and
//! marks a page's unknown words as known.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;

use crate::models::{Status, Term};
use crate::repo::{LemmaRepo, TermRepo, TextRepo};
use crate::text::{
    format_class, segment, BlockKind, FormatRun, Segment, SegmentKind, StyledText,
};

/// A renderable piece of a page: word or unchanged text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordSpan {
    pub text: String,
    pub is_word: bool,
    pub status_class: String,
    /// ID of the vocabulary item; `0` if the word has no row in `terms`.
    pub term_id: i64,
    /// Normalized key; empty for non-word spans.
    pub key: String,
    pub panel_url: String,
    pub has_meaning: bool,
    pub meaning: String,
    /// Full sentence in which the word occurs; empty for non-words.
    pub sentence: String,
    /// Token index inside [`WordSpan::sentence`] (non-space tokens).
    pub sentence_index: usize,
    /// True when the normalized key has more than one vocabulary sense
    /// (e.g. Essen/NOUN and essen/VERB). The reader shows the chosen sense
    /// and marks the word as ambiguous.
    pub ambiguous: bool,
    /// True when the word's effective frequency rank (own rank, or the base
    /// word's rank for a linked form) lies within the violet next-words band.
    /// CSS only colours unknown words, so status changes keep working.
    pub in_stretch_band: bool,
    /// CSS classes for the source formatting of this span (`fmt-bold`, …);
    /// empty when the source text is unformatted.
    pub format_class: String,
}

/// One paragraph of a reader page with its semantic block kind resolved to
/// rendering form. Derefs to its word spans for the existing call sites.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParagraphView {
    /// HTML tag to render (`p`, `h2`, `blockquote`, `pre`, …).
    pub tag: String,
    /// Extra CSS class for the block kind; empty for normal paragraphs.
    pub css_class: String,
    /// List marker (`•`, `3.`) or scene-break marker (`* * *`).
    pub marker: Option<String>,
    pub spans: Vec<WordSpan>,
}

impl ParagraphView {
    fn new(kind: BlockKind, spans: Vec<WordSpan>) -> Self {
        match kind {
            BlockKind::Normal => ParagraphView {
                tag: "p".to_string(),
                css_class: String::new(),
                marker: None,
                spans,
            },
            BlockKind::Heading(level) => ParagraphView {
                tag: format!("h{}", level.clamp(1, 6)),
                css_class: format!("reader-heading-{}", level.clamp(1, 6)),
                marker: None,
                spans,
            },
            BlockKind::Blockquote => ParagraphView {
                tag: "blockquote".to_string(),
                css_class: "reader-blockquote".to_string(),
                marker: None,
                spans,
            },
            BlockKind::ListItem {
                ordered,
                number,
                depth,
            } => ParagraphView {
                tag: "p".to_string(),
                css_class: format!(
                    "reader-list-item{} reader-list-depth-{}",
                    if ordered { " reader-list-ordered" } else { "" },
                    depth.min(3)
                ),
                marker: Some(if ordered {
                    format!("{}.", number.max(1))
                } else {
                    "•".to_string()
                }),
                spans,
            },
            BlockKind::CodeBlock => ParagraphView {
                tag: "pre".to_string(),
                css_class: "reader-code-block".to_string(),
                marker: None,
                spans,
            },
            BlockKind::SceneBreak => ParagraphView {
                tag: "div".to_string(),
                css_class: "reader-scene-break".to_string(),
                marker: Some("* * *".to_string()),
                spans: Vec::new(),
            },
        }
    }
}

impl std::ops::Deref for ParagraphView {
    type Target = [WordSpan];

    fn deref(&self) -> &[WordSpan] {
        &self.spans
    }
}

impl<'a> IntoIterator for &'a ParagraphView {
    type Item = &'a WordSpan;
    type IntoIter = std::slice::Iter<'a, WordSpan>;

    fn into_iter(self) -> Self::IntoIter {
        self.spans.iter()
    }
}

/// A chapter link shown in the reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChapterView {
    pub number: i64,
    pub title: String,
    pub start_page: i64,
    pub active: bool,
}

/// A fully prepared page for the reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderPage {
    pub text_id: i64,
    pub title: String,
    pub page_number: i64,
    /// Stored last-read page at the time this page was loaded.
    pub current_page: i64,
    pub page_count: i64,
    pub paragraphs: Vec<ParagraphView>,
    pub prev_page: Option<i64>,
    pub next_page: Option<i64>,
    pub read_at: Option<String>,
    pub chapter: Option<ChapterView>,
    /// First page of the current chapter, when the text has chapters.
    pub chapter_start: Option<i64>,
    pub chapters: Vec<ChapterView>,
    pub chapter_count: i64,
    /// True for the one-page onboarding Guide Book (smaller, wider reader layout).
    pub is_guide: bool,
    pub source: String,
    pub prev_chapter_page: Option<i64>,
    pub next_chapter_page: Option<i64>,
}

/// Loads text metadata and page, splits the content into paragraphs and enriches
/// each word with status, meaning and panel URL. Returns `None` if
/// text or page is missing.
pub fn load_reader_page(
    conn: &rusqlite::Connection,
    text_id: i64,
    page_number: i64,
) -> Result<Option<ReaderPage>> {
    let texts = TextRepo::new(conn);
    let Some(record) = texts.get(text_id)? else {
        return Ok(None);
    };
    let Some(page) = texts.get_page(text_id, page_number)? else {
        return Ok(None);
    };

    let paragraphs: Vec<Vec<Segment>> = page.content.split("\n\n").map(segment).collect();

    let mut seen = HashSet::new();
    let mut keys = Vec::new();
    for segment in paragraphs.iter().flatten() {
        if let Some(key) = &segment.key {
            if seen.insert(key.clone()) {
                keys.push(key.clone());
            }
        }
    }

    let span_terms = load_span_terms(conn, &keys)?;
    // Per-book POS evidence from the lemma index picks the right sense of
    // homographs (Essen/NOUN vs essen/VERB) for this text. Only homograph
    // keys need it, so the query stays tiny on pages without homographs.
    let ambiguous: Vec<String> = span_terms
        .terms
        .iter()
        .filter(|(_, senses)| senses.len() > 1)
        .map(|(key, _)| key.clone())
        .collect();
    let pos_hints = if ambiguous.is_empty() {
        HashMap::new()
    } else {
        LemmaRepo::new(conn).dominant_pos_for_surfaces(text_id, &ambiguous)?
    };
    // Likely names (spaCy PROPN/entities without a frequency rank) that have
    // no vocabulary row render like known words — plain text, no highlight.
    // Reading them must not burden the user with ignoring every name, and
    // no Ignored rows are created for them; clicking one still opens its
    // panel. Words that do have a row keep their real status color.
    let likely_names = LemmaRepo::new(conn).likely_name_surfaces(text_id)?;

    let styled_page = page
        .formats
        .as_deref()
        .map(|payload| StyledText::from_payload(page.content.clone(), payload));
    let fmt_runs: Vec<FormatRun> = styled_page
        .as_ref()
        .map(|styled| styled.runs.clone())
        .unwrap_or_default();
    let paragraph_ranges = StyledText::plain(page.content.clone()).paragraph_ranges();

    let context = ParagraphContext {
        terms: &span_terms.terms,
        pos_hints: &pos_hints,
        phrase_index: &span_terms.phrase_index,
        likely_names: &likely_names,
        parent_ranks: &span_terms.parent_ranks,
        stretch_limit: span_terms.stretch_limit,
        context: "reader",
        text_id: Some(text_id),
        fmt_runs: &fmt_runs,
    };
    let paragraphs = paragraphs
        .into_iter()
        .enumerate()
        .map(|(index, paragraph)| {
            let kind = styled_page
                .as_ref()
                .map(|styled| styled.kind_for_paragraph(index))
                .unwrap_or_default();
            let offset = paragraph_ranges
                .get(index)
                .map(|range| range.start)
                .unwrap_or(0);
            ParagraphView::new(kind, build_paragraph(paragraph, &context, offset))
        })
        .collect();

    let prev_page = (page.page_number > 1).then(|| page.page_number - 1);
    let next_page = (page.page_number < record.page_count).then(|| page.page_number + 1);

    let chapters = texts.chapters(text_id)?;
    let current_index = chapters.iter().position(|chapter| {
        chapter.start_page <= page.page_number && chapter.end_page >= page.page_number
    });
    let chapter_views = chapters
        .iter()
        .enumerate()
        .map(|(index, chapter)| ChapterView {
            number: chapter.chapter_number,
            title: chapter.title.clone(),
            start_page: chapter.start_page,
            active: current_index == Some(index),
        })
        .collect::<Vec<_>>();
    let chapter = current_index.map(|index| chapter_views[index].clone());
    let chapter_start = chapter.as_ref().map(|chapter| chapter.start_page);
    let chapter_count = chapter_views.len() as i64;
    let prev_chapter_page = current_index
        .and_then(|index| index.checked_sub(1))
        .map(|index| chapters[index].start_page);
    let next_chapter_page = current_index
        .and_then(|index| chapters.get(index + 1))
        .map(|chapter| chapter.start_page);

    Ok(Some(ReaderPage {
        text_id: record.id,
        source: record.source,
        is_guide: crate::services::onboarding::is_guide_text(conn, record.id)?,
        title: record.title,
        page_number: page.page_number,
        current_page: record.current_page,
        page_count: record.page_count,
        paragraphs,
        prev_page,
        next_page,
        read_at: page.read_at,
        chapter,
        chapter_start,
        chapters: chapter_views,
        chapter_count,
        prev_chapter_page,
        next_chapter_page,
    }))
}

/// Vocabulary lookups shared by Reader pages and Player subtitle cues.
pub(crate) struct SpanTermData {
    pub(crate) terms: HashMap<String, Vec<Term>>,
    pub(crate) phrase_index: HashMap<String, Vec<Vec<String>>>,
    pub(crate) parent_ranks: HashMap<i64, Option<i64>>,
    pub(crate) stretch_limit: i64,
}

/// Loads terms, multiword phrase matches, parent ranks/meanings and the
/// next-words stretch limit for a set of surface keys.
pub(crate) fn load_span_terms(
    conn: &rusqlite::Connection,
    keys: &[String],
) -> Result<SpanTermData> {
    let mut terms: HashMap<String, Vec<Term>> =
        crate::services::senses::group_by_key(TermRepo::new(conn).find_by_lcs(keys)?);
    // Multiword entries match against consecutive word segments. They are
    // indexed by their first key, longest phrase first, and merged into the
    // same lookup map (their keys contain spaces, so single-word lookups
    // never collide with them).
    let phrase_terms = TermRepo::new(conn).find_phrases()?;
    let mut phrase_index: HashMap<String, Vec<Vec<String>>> = HashMap::new();
    let mut seen_phrases: HashSet<String> = HashSet::new();
    for term in &phrase_terms {
        let phrase_keys: Vec<String> = term
            .text_lc
            .split_whitespace()
            .map(ToString::to_string)
            .collect();
        if phrase_keys.len() >= 2 && seen_phrases.insert(term.text_lc.clone()) {
            phrase_index
                .entry(phrase_keys[0].clone())
                .or_default()
                .push(phrase_keys);
        }
    }
    for candidates in phrase_index.values_mut() {
        candidates.sort_by_key(|keys| std::cmp::Reverse(keys.len()));
    }
    for term in phrase_terms {
        terms.entry(term.text_lc.clone()).or_default().push(term);
    }

    // Forms show their base word's meaning and inherit its frequency rank;
    // the base value wins over any form-level copy.
    let parent_ids: Vec<i64> = terms
        .values()
        .flatten()
        .filter_map(|term| term.parent_id)
        .collect();
    let mut parent_ranks: HashMap<i64, Option<i64>> = HashMap::new();
    if !parent_ids.is_empty() {
        let parents = TermRepo::new(conn).find_by_ids(&parent_ids)?;
        let parent_meanings: HashMap<i64, String> = parents
            .iter()
            .map(|parent| (parent.id, parent.meaning.clone()))
            .collect();
        parent_ranks = parents
            .into_iter()
            .map(|parent| (parent.id, parent.frequency_rank))
            .collect();
        for group in terms.values_mut() {
            for term in group.iter_mut() {
                if let Some(parent_id) = term.parent_id {
                    if let Some(meaning) = parent_meanings.get(&parent_id) {
                        if !meaning.trim().is_empty() {
                            term.meaning = meaning.clone();
                        }
                    }
                }
            }
        }
    }

    // Unknown words within `multiplier * known base words` ranks get the
    // solid violet underline. The multiplier is stored in tenths so decimal
    // values like 1.5 stay exact; 0 turns the band off.
    let stretch_multiplier_tenths =
        crate::repo::SettingsRepo::new(conn).get_reader_stretch_multiplier_tenths()?;
    let stretch_limit = if stretch_multiplier_tenths == 0 {
        0
    } else {
        TermRepo::new(conn)
            .count_known_base_words()?
            .saturating_mul(i64::from(stretch_multiplier_tenths))
            / 10
    };

    Ok(SpanTermData {
        terms,
        phrase_index,
        parent_ranks,
        stretch_limit,
    })
}

/// Shared lookups used while building the spans of one paragraph or cue line.
pub(crate) struct ParagraphContext<'a> {
    pub(crate) terms: &'a HashMap<String, Vec<Term>>,
    pub(crate) pos_hints: &'a HashMap<String, String>,
    pub(crate) phrase_index: &'a HashMap<String, Vec<Vec<String>>>,
    pub(crate) likely_names: &'a HashSet<String>,
    pub(crate) parent_ranks: &'a HashMap<i64, Option<i64>>,
    pub(crate) stretch_limit: i64,
    pub(crate) context: &'a str,
    pub(crate) text_id: Option<i64>,
    /// Source formatting runs over the whole page text. Empty for cues and
    /// plain pages.
    pub(crate) fmt_runs: &'a [FormatRun],
}

/// Builds all spans of a paragraph and attaches its sentence to each word.
/// `fmt_offset` is the paragraph's byte offset inside the page text the
/// context's formatting runs refer to (0 for cue lines).
pub(crate) fn build_paragraph(
    segments: Vec<Segment>,
    ctx: &ParagraphContext<'_>,
    fmt_offset: usize,
) -> Vec<WordSpan> {
    let sentences = crate::text::sentences::segment_sentences(&segments);
    let flags = segment_flags(&segments, fmt_offset, ctx.fmt_runs);
    let mut spans = Vec::new();
    let mut index = 0;
    let mut last_sentence: Option<Arc<str>> = None;
    let mut last_word_index: Option<usize> = None;
    while index < segments.len() {
        if let Some(key) = &segments[index].key {
            if let Some(candidates) = ctx.phrase_index.get(key) {
                if let Some((phrase_keys, end)) = match_phrase(&segments, index, candidates) {
                    let mut text = String::new();
                    for segment in &segments[index..end] {
                        text.push_str(&segment.text);
                    }
                    let mut synthetic = segments[index].clone();
                    synthetic.text = text;
                    synthetic.key = Some(phrase_keys.join(" "));
                    let (sentence, sentence_index) = sentences[index].clone();
                    let case_signal = token_case(
                        &synthetic.text,
                        &sentence,
                        sentence_index,
                        &mut last_sentence,
                        &mut last_word_index,
                    );
                    let phrase_flags = flags[index..end].iter().fold(0u8, |acc, flags| acc | flags);
                    spans.push(build_span(
                        synthetic,
                        ctx,
                        case_signal,
                        sentence,
                        sentence_index,
                        phrase_flags,
                    ));
                    index = end;
                    continue;
                }
            }
        }
        let (sentence, sentence_index) = sentences[index].clone();
        let case_signal = if segments[index].key.is_some() {
            token_case(
                &segments[index].text,
                &sentence,
                sentence_index,
                &mut last_sentence,
                &mut last_word_index,
            )
        } else {
            None
        };
        spans.push(build_span(
            segments[index].clone(),
            ctx,
            case_signal,
            sentence,
            sentence_index,
            flags[index],
        ));
        index += 1;
    }
    spans
}

/// Derives the capitalization signal for one word token and updates the
/// paragraph's sentence tracking.
fn token_case(
    text: &str,
    sentence: &Arc<str>,
    sentence_index: usize,
    last_sentence: &mut Option<Arc<str>>,
    last_word_index: &mut Option<usize>,
) -> Option<crate::services::senses::CaseSignal> {
    use crate::services::senses::CaseSignal;
    let first_in_sentence = last_sentence.as_deref() != Some(sentence.as_ref())
        || last_word_index.is_none_or(|previous| sentence_index <= previous);
    *last_sentence = Some(Arc::clone(sentence));
    *last_word_index = Some(sentence_index);
    match text.chars().next() {
        Some(character) if character.is_lowercase() => Some(CaseSignal::Lowercase),
        Some(character) if character.is_uppercase() => Some(if first_in_sentence {
            CaseSignal::SentenceStart
        } else {
            CaseSignal::Capitalized
        }),
        _ => None,
    }
}

/// Tries the phrases starting at `start` (longest first) against the word
/// segments from there. Only whitespace may separate the phrase's words.
/// Returns the phrase keys and the segment index just past the match.
fn match_phrase(
    segments: &[Segment],
    start: usize,
    candidates: &[Vec<String>],
) -> Option<(Vec<String>, usize)> {
    for candidate in candidates {
        let mut cursor = start;
        let mut matched = true;
        for (position, expected) in candidate.iter().enumerate() {
            if position > 0 {
                cursor += 1;
                while cursor < segments.len() && segments[cursor].kind == SegmentKind::Space {
                    cursor += 1;
                }
            }
            if cursor >= segments.len()
                || segments[cursor].key.as_deref() != Some(expected.as_str())
            {
                matched = false;
                break;
            }
        }
        if matched {
            return Some((candidate.clone(), cursor + 1));
        }
    }
    None
}

/// Per-segment union of formatting flags. Segments reconstruct the
/// paragraph exactly, so cumulative lengths give page-relative ranges.
fn segment_flags(segments: &[Segment], offset: usize, runs: &[FormatRun]) -> Vec<u8> {
    if runs.is_empty() {
        return vec![0; segments.len()];
    }
    let mut flags = vec![0u8; segments.len()];
    let mut position = offset;
    for (index, segment) in segments.iter().enumerate() {
        let range = position..position + segment.text.len();
        position = range.end;
        for run in runs {
            if run.start < range.end && range.start < run.end {
                flags[index] |= run.flags;
            }
        }
    }
    flags
}

/// Builds a span from a segment. Words without a vocabulary row stay
/// unknown and point to the create panel — except likely names in this
/// text, which render plain like known words (still clickable, still
/// row-less).
fn build_span(
    segment: Segment,
    ctx: &ParagraphContext<'_>,
    case_signal: Option<crate::services::senses::CaseSignal>,
    sentence: Arc<str>,
    sentence_index: usize,
    fmt_flags: u8,
) -> WordSpan {
    let format_class = format_class(fmt_flags);
    let Some(key) = segment.key else {
        return WordSpan {
            text: segment.text,
            is_word: false,
            status_class: String::new(),
            term_id: 0,
            key: String::new(),
            panel_url: String::new(),
            has_meaning: false,
            meaning: String::new(),
            sentence: String::new(),
            sentence_index: 0,
            ambiguous: false,
            in_stretch_band: false,
            format_class,
        };
    };

    match ctx.terms.get(&key) {
        Some(senses) => {
            let term = crate::services::senses::choose(
                senses,
                ctx.pos_hints.get(&key).map(String::as_str),
                case_signal,
            );
            let effective_rank = term.frequency_rank.or_else(|| {
                term.parent_id
                    .and_then(|parent_id| ctx.parent_ranks.get(&parent_id).copied().flatten())
            });
            let in_stretch_band =
                ctx.stretch_limit > 0 && effective_rank.is_some_and(|rank| rank <= ctx.stretch_limit);
            let mut panel_url = format!("/terms/{}/panel?context={}", term.id, ctx.context);
            if let Some(text_id) = ctx.text_id {
                panel_url.push_str(&format!("&text_id={text_id}"));
            }
            WordSpan {
                text: segment.text,
                is_word: true,
                status_class: term.status.css_class().to_string(),
                term_id: term.id,
                key,
                panel_url,
                has_meaning: !term.meaning.trim().is_empty(),
                meaning: term.meaning.clone(),
                sentence: sentence.to_string(),
                sentence_index,
                ambiguous: senses.len() > 1,
                in_stretch_band,
                format_class,
            }
        }
        None => {
            let mut panel_url = format!(
                "/terms/panel?key={}&text={}&context={}",
                urlencoding::encode(&key),
                urlencoding::encode(&segment.text),
                ctx.context,
            );
            if let Some(text_id) = ctx.text_id {
                panel_url.push_str(&format!("&text_id={text_id}"));
            }
            WordSpan {
                text: segment.text,
                is_word: true,
                status_class: if ctx.likely_names.contains(&key) {
                    Status::Known.css_class().to_string()
                } else {
                    Status::Unknown.css_class().to_string()
                },
                term_id: 0,
                key,
                panel_url,
                has_meaning: false,
                meaning: String::new(),
                sentence: sentence.to_string(),
                sentence_index,
                ambiguous: false,
                in_stretch_band: false,
                format_class,
            }
        }
    }
}

/// Marks a page as read and – if desired – sets the
/// unknown words of this page to known in the same transaction.
/// Returns the next page (the last page stays the last) or `None`
/// if the page does not exist.
pub fn mark_page_read(
    conn: &mut rusqlite::Connection,
    text_id: i64,
    page_number: i64,
    now: &str,
    set_unknowns_known: bool,
) -> Result<Option<i64>> {
    let tx = conn.transaction()?;
    let Some(page) = TextRepo::new(&tx).get_page(text_id, page_number)? else {
        return Ok(None);
    };

    let page_count = TextRepo::new(&tx).page_count(text_id)?.max(1);
    TextRepo::new(&tx).mark_page_read(text_id, page_number, now)?;
    if set_unknowns_known {
        let entries = page_unknown_entries(&page.content);
        TermRepo::new(&tx).ensure_terms_with_status(&entries, Status::Known)?;
        let keys: Vec<String> = entries.iter().map(|(_, key)| key.clone()).collect();
        for term in (TermRepo::new(&tx)).find_by_lcs(&keys)? {
            if let Err(error) = crate::services::families::auto_link(&tx, term.id) {
                tracing::warn!("Automatische Lemma-Verknüpfung fehlgeschlagen: {error:#}");
            }
        }
        mark_page_senses_known(&tx, text_id, &keys)?;
        crate::services::library_stats::mark_texts_for_keys(&tx, &keys, true, false)?;
    }
    tx.commit()?;

    Ok(Some(page_number.saturating_add(1).min(page_count)))
}

/// Visible dwell (seconds) a page needs before it counts as read.
/// Scales with the page length (~0.15 s per word, clamped to 10-45 s),
/// so an accidental click on Next never completes a page. Having seen
/// the page bottom halves the requirement (floor 5 s): reaching the end
/// of a long page is itself evidence of reading.
pub fn implicit_read_due(word_count: i64, seconds_viewed: i64, bottom_reached: bool) -> bool {
    let mut required = ((word_count.max(0) as f64 * 0.15).ceil() as i64).clamp(10, 45);
    if bottom_reached {
        required = (required / 2).max(5);
    }
    seconds_viewed >= required
}

/// Records one heartbeat chunk of visible dwell on a page and marks the
/// page completed once [`implicit_read_due`] passes. Completion only
/// stamps the page; vocabulary statuses are never touched implicitly.
pub fn record_page_view(
    conn: &rusqlite::Connection,
    text_id: i64,
    page_number: i64,
    seconds: i64,
    bottom_reached: bool,
    now: &str,
) -> Result<()> {
    let repo = TextRepo::new(conn);
    repo.add_page_view(text_id, page_number, seconds, bottom_reached)?;
    complete_page_if_due(conn, text_id, page_number, now)
}

/// Marks a page completed if its accumulated dwell passes the threshold.
/// Used when the reader moves forward past a page, and by the heartbeat.
pub fn complete_page_if_due(
    conn: &rusqlite::Connection,
    text_id: i64,
    page_number: i64,
    now: &str,
) -> Result<()> {
    let repo = TextRepo::new(conn);
    let Some(page) = repo.get_page(text_id, page_number)? else {
        return Ok(());
    };
    if page.read_at.is_none()
        && implicit_read_due(page.word_count, page.seconds_viewed, page.bottom_reached)
    {
        repo.mark_completed(text_id, page_number, now)?;
    }
    Ok(())
}

/// Marks all unknown words of a page as known and returns the
/// number of changed vocabulary items. Only keys from this page are
/// passed; the operation runs in a transaction.
pub fn mark_page_unknowns_known(
    conn: &mut rusqlite::Connection,
    text_id: i64,
    page_number: i64,
) -> Result<usize> {
    let tx = conn.transaction()?;
    let Some(page) = TextRepo::new(&tx).get_page(text_id, page_number)? else {
        return Ok(0);
    };

    let entries = page_unknown_entries(&page.content);
    let inserted = TermRepo::new(&tx).ensure_terms_with_status(&entries, Status::Known)?;
    let keys: Vec<String> = entries.iter().map(|(_, key)| key.clone()).collect();
    for term in (TermRepo::new(&tx)).find_by_lcs(&keys)? {
        if let Err(error) = crate::services::families::auto_link(&tx, term.id) {
            tracing::warn!("Automatische Lemma-Verknüpfung fehlgeschlagen: {error:#}");
        }
    }
    let updated = mark_page_senses_known(&tx, text_id, &keys)?;
    crate::services::library_stats::mark_texts_for_keys(&tx, &keys, true, false)?;
    tx.commit()?;
    Ok(inserted + updated)
}

/// Marks the reader-resolved sense of each key as known. For a homograph
/// only the sense that fits this book's POS evidence is touched, not every
/// sense sharing the surface.
fn mark_page_senses_known(
    conn: &rusqlite::Connection,
    text_id: i64,
    keys: &[String],
) -> Result<usize> {
    let grouped =
        crate::services::senses::group_by_key(crate::repo::TermRepo::new(conn).find_by_lcs(keys)?);
    let ambiguous: Vec<String> = grouped
        .iter()
        .filter(|(_, senses)| senses.len() > 1)
        .map(|(key, _)| key.clone())
        .collect();
    let hints = if ambiguous.is_empty() {
        std::collections::HashMap::new()
    } else {
        crate::repo::LemmaRepo::new(conn).dominant_pos_for_surfaces(text_id, &ambiguous)?
    };
    let ids: Vec<i64> = grouped
        .iter()
        .map(|(key, senses)| {
            crate::services::senses::choose(senses, hints.get(key).map(String::as_str), None).id
        })
        .collect();
    crate::services::families::mark_terms_known(conn, &ids)
}

/// Collects the unique words of a page as (display form, key).
fn page_unknown_entries(content: &str) -> Vec<(String, String)> {
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for segment in segment(content) {
        if let Some(key) = segment.key {
            if seen.insert(key.clone()) {
                entries.push((segment.text, key));
            }
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::setup;
    use crate::models::{ParentSource, Status};
    use crate::repo::TermRepo;
    use crate::services::import_text;


    #[test]
    fn implicit_read_threshold_scales_with_page_length() {
        // 300 words need 45 s without bottom, half of that with bottom.
        assert!(!implicit_read_due(300, 44, false));
        assert!(implicit_read_due(300, 45, false));
        assert!(!implicit_read_due(300, 21, true));
        assert!(implicit_read_due(300, 22, true));
        // Short pages clamp to a 10 s floor (5 s with bottom).
        assert!(!implicit_read_due(40, 9, false));
        assert!(implicit_read_due(40, 10, false));
        assert!(implicit_read_due(40, 5, true));
        // Long pages clamp to 45 s.
        assert!(!implicit_read_due(5_000, 44, false));
        assert!(implicit_read_due(5_000, 45, false));
    }

    #[test]
    fn words_carry_status_meaning_and_panel_url() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        {
            let repo = TermRepo::new(&conn);
            repo.upsert_seed("Haus", "house", "", Some(9), Status::Known, &[])
                .unwrap();
        }
        import_text(&mut conn, "T", "Das Haus ist groß.", 150).unwrap();
        let id = TermRepo::new(&conn).find_by_lc("haus").unwrap().unwrap().id;
        let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
        let span = page
            .paragraphs
            .iter()
            .flatten()
            .find(|s| s.text == "Haus")
            .unwrap();
        assert_eq!(span.status_class, "status-known");
        assert_eq!(span.term_id, id);
        assert_eq!(span.meaning, "house");
        assert_eq!(
            span.panel_url,
            format!("/terms/{id}/panel?context=reader&text_id=1")
        );
    }

    #[test]
    fn multiword_entries_span_consecutive_words() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        {
            let repo = TermRepo::new(&conn);
            repo.upsert_seed("im Allgemeinen", "in general", "", None, Status::Known, &[])
                .unwrap();
            repo.upsert_seed(
                "Allgemeinen",
                "general (single)",
                "",
                None,
                Status::Learning,
                &[],
            )
            .unwrap();
        }
        let phrase_id = TermRepo::new(&conn)
            .find_by_lc("im allgemeinen")
            .unwrap()
            .unwrap()
            .id;
        import_text(
            &mut conn,
            "T",
            "Im Allgemeinen war es gut. Alle schwiegen still.",
            150,
        )
        .unwrap();
        let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
        let span = page
            .paragraphs
            .iter()
            .flatten()
            .find(|s| s.key == "im allgemeinen")
            .unwrap();
        assert_eq!(span.text, "Im Allgemeinen");
        assert_eq!(span.term_id, phrase_id);
        assert_eq!(span.meaning, "in general");
        assert_eq!(span.status_class, "status-known");
        // The covered single words must not appear as separate spans.
        assert!(!page
            .paragraphs
            .iter()
            .flatten()
            .any(|s| s.text == "Allgemeinen"));
    }

    #[test]
    fn missing_term_row_renders_plain_unknown_without_error() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(&mut conn, "T", "Das Haus ist groß.", 150).unwrap();
        let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
        let span = page
            .paragraphs
            .iter()
            .flatten()
            .find(|s| s.text == "Haus")
            .unwrap();
        assert_eq!(span.term_id, 0);
        assert_eq!(span.status_class, "status-unknown");
        assert!(span.panel_url.starts_with("/terms/panel?key="));
    }

    #[test]
    fn single_letters_and_alphanumeric_codes_stay_plain_text() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(&mut conn, "T", "a B2 Haus ist", 150).unwrap();
        let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
        for text in ["a", "B2"] {
            let span = page
                .paragraphs
                .iter()
                .flatten()
                .find(|s| s.text == text)
                .unwrap();
            assert!(!span.is_word, "{text} must not be a vocabulary word");
            assert_eq!(span.term_id, 0);
        }
        let haus = page
            .paragraphs
            .iter()
            .flatten()
            .find(|s| s.text == "Haus")
            .unwrap();
        assert!(haus.is_word);
    }

    #[test]
    fn form_inherits_the_base_word_meaning() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        {
            let repo = TermRepo::new(&conn);
            repo.upsert_seed("Haus", "house", "", None, Status::Known, &[])
                .unwrap();
            repo.upsert_seed("Häuser", "", "", None, Status::Unknown, &[])
                .unwrap();
        }
        import_text(&mut conn, "T", "Die Häuser sind alt.", 150).unwrap();
        let (haus, haeuser) = {
            let repo = TermRepo::new(&conn);
            (
                repo.find_by_lc("haus").unwrap().unwrap().id,
                repo.find_by_lc("häuser").unwrap().unwrap().id,
            )
        };
        crate::services::families::link_parent(&conn, haeuser, haus, ParentSource::Manual).unwrap();

        let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
        let span = page
            .paragraphs
            .iter()
            .flatten()
            .find(|span| span.text == "Häuser")
            .unwrap();
        assert_eq!(span.meaning, "house");
        assert!(span.has_meaning);
        assert_eq!(span.status_class, "status-known");
    }

    #[test]
    fn span_text_reconstructs_the_page() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let content = "Hallo, Welt!\n\nStraße 42 – geht's?";
        import_text(&mut conn, "T", content, 150).unwrap();
        let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
        let rebuilt: String = page
            .paragraphs
            .iter()
            .map(|p| p.iter().map(|s| s.text.as_str()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n\n");
        assert_eq!(rebuilt, content);
    }

    #[test]
    fn words_carry_the_sentence_they_were_clicked_in() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(
            &mut conn,
            "T",
            "Das Haus ist groß. Der Baum ist grün!\n\nHäuser stehen hier.",
            150,
        )
        .unwrap();
        let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
        let sentence_of = |word: &str| {
            page.paragraphs
                .iter()
                .flatten()
                .find(|span| span.text == word)
                .unwrap()
                .sentence
                .clone()
        };
        assert_eq!(sentence_of("Haus"), "Das Haus ist groß.");
        assert_eq!(sentence_of("Baum"), "Der Baum ist grün!");
        assert_eq!(sentence_of("Häuser"), "Häuser stehen hier.");
    }

    #[test]
    fn sentence_split_keeps_quotes_with_the_sentence() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(
            &mut conn,
            "T",
            "Er sagte: „Halt.“ Dann ging er. Sie blieb.",
            150,
        )
        .unwrap();
        let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
        let sentence_of = |word: &str| {
            page.paragraphs
                .iter()
                .flatten()
                .find(|span| span.text == word)
                .unwrap()
                .sentence
                .clone()
        };
        assert_eq!(sentence_of("Halt"), "Er sagte: „Halt.“");
        assert_eq!(sentence_of("Dann"), "Dann ging er.");
        assert_eq!(sentence_of("Sie"), "Sie blieb.");
    }

    #[test]
    fn decimal_numbers_do_not_split_a_sentence() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(
            &mut conn,
            "T",
            "Es kostet 3.14 Euro. Danach gehen wir.",
            150,
        )
        .unwrap();
        let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
        let sentence_of = |word: &str| {
            page.paragraphs
                .iter()
                .flatten()
                .find(|span| span.text == word)
                .unwrap()
                .sentence
                .clone()
        };
        assert_eq!(sentence_of("kostet"), "Es kostet 3.14 Euro.");
        assert_eq!(sentence_of("Danach"), "Danach gehen wir.");
    }

    #[test]
    fn uppercase_text_matches_lowercase_dictionary_key() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        TermRepo::new(&conn)
            .upsert_seed("Haus", "house", "", None, Status::Learning, &[])
            .unwrap();
        import_text(&mut conn, "T", "HAUS", 150).unwrap();
        let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
        let span = page.paragraphs[0][0].clone();
        assert_eq!(span.status_class, "status-learning");
        assert!(span.term_id > 0);
    }

    #[test]
    fn prev_next_and_missing_page() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(
            &mut conn,
            "T",
            "Eins zwei drei. Vier fünf sechs. Sieben acht neun.",
            3,
        )
        .unwrap();
        let first = load_reader_page(&conn, 1, 1).unwrap().unwrap();
        assert_eq!(first.prev_page, None);
        assert!(first.next_page.is_some());
        assert!(load_reader_page(&conn, 1, 999).unwrap().is_none());
    }

    #[test]
    fn mark_page_unknowns_known_inserts_missing_and_leaves_other_pages() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(&mut conn, "T", "Haus Baum. Katze Hund.", 2).unwrap();
        let known = mark_page_unknowns_known(&mut conn, 1, 1).unwrap();
        assert_eq!(known, 2);
        let repo = TermRepo::new(&conn);
        assert_eq!(
            repo.find_by_lc("haus").unwrap().unwrap().status,
            Status::Known
        );
        assert_eq!(
            repo.find_by_lc("baum").unwrap().unwrap().status,
            Status::Known
        );
        assert!(repo.find_by_lc("katze").unwrap().is_none());
        assert!(repo.find_by_lc("hund").unwrap().is_none());
    }

    #[test]
    fn mark_page_read_keeps_learning_and_inserts_only_missing() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        {
            let repo = TermRepo::new(&conn);
            repo.upsert_seed("Haus", "house", "", None, Status::Learning, &[])
                .unwrap();
        }
        import_text(&mut conn, "T", "Haus Baum. Katze Hund.", 2).unwrap();
        let next = mark_page_read(&mut conn, 1, 1, "2026-01-01T00:00:00Z", true)
            .unwrap()
            .unwrap();
        assert_eq!(next, 2);
        let repo = TermRepo::new(&conn);
        assert_eq!(
            repo.find_by_lc("haus").unwrap().unwrap().status,
            Status::Learning
        );
        assert_eq!(
            repo.find_by_lc("baum").unwrap().unwrap().status,
            Status::Known
        );
        let page = crate::repo::TextRepo::new(&conn)
            .get_page(1, 1)
            .unwrap()
            .unwrap();
        assert_eq!(page.read_at.as_deref(), Some("2026-01-01T00:00:00Z"));
    }

    #[test]
    fn formatted_spans_and_block_kinds_reach_the_reader() {
        use crate::text::{BlockKind, StyledBuilder, FMT_BOLD, FMT_ITALIC};

        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let mut builder = StyledBuilder::new();
        builder.add_paragraph(
            BlockKind::Heading(2),
            &[("Titel".to_string(), FMT_BOLD)],
            false,
        );
        builder.add_paragraph(
            BlockKind::Normal,
            &[
                ("Der ".to_string(), 0),
                ("Hund".to_string(), FMT_ITALIC),
                (" schläft.".to_string(), 0),
            ],
            false,
        );
        builder.add_paragraph(
            BlockKind::ListItem {
                ordered: true,
                number: 1,
                depth: 0,
            },
            &[("Punkt".to_string(), 0)],
            false,
        );
        let styled = builder.build();
        let payload = styled.to_payload();
        let text_id = TextRepo::new(&conn)
            .create_with_pages_fmt(
                "T",
                "epub",
                &[(styled.text.clone(), 4, payload)],
            )
            .unwrap();
        let page = load_reader_page(&conn, text_id, 1).unwrap().unwrap();
        assert_eq!(page.paragraphs[0].tag, "h2");
        assert_eq!(page.paragraphs[0][0].format_class, "fmt-bold");
        let hund = page
            .paragraphs
            .iter()
            .flatten()
            .find(|span| span.text == "Hund")
            .unwrap();
        assert_eq!(hund.format_class, "fmt-italic");
        assert_eq!(hund.sentence, "Der Hund schläft.");
        assert_eq!(page.paragraphs[2].marker.as_deref(), Some("1."));
    }

    #[test]
    fn stretch_band_marks_words_up_to_multiplier_times_known_base_words() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        {
            let repo = TermRepo::new(&conn);
            // Two known base words; the default multiplier 2 gives a limit of 4.
            repo.upsert_seed("eins", "", "", Some(100), Status::Known, &[])
                .unwrap();
            repo.upsert_seed("zwei", "", "", Some(200), Status::Known, &[])
                .unwrap();
            repo.upsert_seed("alt", "", "", Some(1), Status::Unknown, &[])
                .unwrap();
            repo.upsert_seed("neu", "", "", Some(4), Status::Unknown, &[])
                .unwrap();
            repo.upsert_seed("fern", "", "", Some(5), Status::Unknown, &[])
                .unwrap();
            repo.upsert_seed("lern", "", "", Some(3), Status::Learning, &[])
                .unwrap();
            repo.upsert_seed("ohne", "", "", None, Status::Unknown, &[])
                .unwrap();
        }
        import_text(&mut conn, "T", "alt neu fern lern ohne", 150).unwrap();
        let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
        let span = |word: &str| {
            page.paragraphs
                .iter()
                .flatten()
                .find(|span| span.text == word)
                .unwrap()
        };
        assert!(span("alt").in_stretch_band);
        assert!(span("neu").in_stretch_band);
        assert!(span("lern").in_stretch_band);
        assert_eq!(span("lern").status_class, "status-learning");
        assert!(!span("fern").in_stretch_band);
        assert!(!span("ohne").in_stretch_band);
    }

    #[test]
    fn stretch_band_uses_base_rank_for_linked_forms() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let (base, form) = {
            let repo = TermRepo::new(&conn);
            repo.upsert_seed("eins", "", "", Some(100), Status::Known, &[])
                .unwrap();
            repo.upsert_seed("zwei", "", "", Some(200), Status::Known, &[])
                .unwrap();
            repo.upsert_seed("Haus", "", "", Some(3), Status::Unknown, &[])
                .unwrap();
            repo.upsert_seed("Häuser", "", "", None, Status::Unknown, &[])
                .unwrap();
            (
                repo.find_by_lc("haus").unwrap().unwrap().id,
                repo.find_by_lc("häuser").unwrap().unwrap().id,
            )
        };
        crate::services::families::link_parent(&conn, form, base, ParentSource::Manual).unwrap();
        import_text(&mut conn, "T", "Die Häuser", 150).unwrap();
        let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
        let span = page
            .paragraphs
            .iter()
            .flatten()
            .find(|span| span.text == "Häuser")
            .unwrap();
        assert!(span.in_stretch_band, "form must inherit the base rank");
    }

    #[test]
    fn stretch_band_is_off_without_known_words_or_with_multiplier_zero() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        {
            let repo = TermRepo::new(&conn);
            repo.upsert_seed("alt", "", "", Some(1), Status::Unknown, &[])
                .unwrap();
        }
        import_text(&mut conn, "T", "alt", 150).unwrap();
        let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
        assert!(!page.paragraphs[0][0].in_stretch_band);

        {
            let repo = TermRepo::new(&conn);
            repo.upsert_seed("eins", "", "", Some(100), Status::Known, &[])
                .unwrap();
        }
        let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
        assert!(page.paragraphs[0][0].in_stretch_band);

        crate::repo::SettingsRepo::new(&conn).set_reader_stretch_multiplier_tenths(0).unwrap();
        let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
        assert!(!page.paragraphs[0][0].in_stretch_band);
    }

    #[test]
    fn stretch_band_supports_one_decimal_digit_multipliers() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        {
            let repo = TermRepo::new(&conn);
            repo.upsert_seed("eins", "", "", Some(100), Status::Known, &[])
                .unwrap();
            repo.upsert_seed("zwei", "", "", Some(200), Status::Known, &[])
                .unwrap();
            repo.upsert_seed("drei", "", "", Some(3), Status::Unknown, &[])
                .unwrap();
            repo.upsert_seed("vier", "", "", Some(4), Status::Unknown, &[])
                .unwrap();
        }
        // 1.5 * 2 known base words = rank limit 3.
        crate::repo::SettingsRepo::new(&conn).set_reader_stretch_multiplier_tenths(15).unwrap();
        import_text(&mut conn, "T", "drei vier", 150).unwrap();
        let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
        let span = |word: &str| {
            page.paragraphs
                .iter()
                .flatten()
                .find(|span| span.text == word)
                .unwrap()
        };
        assert!(span("drei").in_stretch_band);
        assert!(!span("vier").in_stretch_band);
    }
}
