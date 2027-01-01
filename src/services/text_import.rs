//! Splitting texts into pages and atomic text import.

use std::collections::HashMap;

use anyhow::Context;

use crate::repo::TextRepo;
use crate::services::epub::EpubBook;
use crate::text::{split_sentence_ranges, split_sentences, word_tokens, BlockKind, StyledText};

/// A fully split page before it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageDraft {
    pub content: String,
    pub word_count: i64,
    /// Formatting sidecar payload for `content`; `None` for plain pages.
    pub formats: Option<String>,
}

/// Result of a text import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportSummary {
    pub text_id: i64,
    pub pages: i64,
    pub words: i64,
    pub chapters: i64,
}

/// Splits a text into sentence-aligned pages.
///
/// Paragraphs are separated at blank lines. Within a paragraph, a
/// sentence ends after `.`, `!`, `?` or `…` (optionally followed by closing
/// quotation marks) when the next non-whitespace character is an uppercase
/// letter or the text ends. The heuristic is deliberately simple: abbreviations
/// like “z. B.” can cause a premature sentence break. A sentence is
/// never split across page boundaries.
pub fn split_into_pages(text: &str, target_words: usize) -> Vec<PageDraft> {
    let mut sentences: Vec<(usize, String)> = Vec::new();
    for (paragraph_index, paragraph) in split_paragraphs(text).iter().enumerate() {
        for sentence in split_sentences(paragraph) {
            sentences.push((paragraph_index, sentence));
        }
    }

    let mut pages = Vec::new();
    let mut current: Vec<(usize, String)> = Vec::new();
    let mut current_words = 0usize;

    for (paragraph_index, sentence) in sentences {
        let sentence_words = word_tokens(&sentence).len();
        if !current.is_empty() && current_words + sentence_words > target_words {
            pages.push(render_page(&current));
            current.clear();
            current_words = 0;
        }
        current.push((paragraph_index, sentence));
        current_words += sentence_words;
    }
    if !current.is_empty() {
        pages.push(render_page(&current));
    }

    pages
}

/// Splits styled text into sentence-aligned pages, carrying formatting runs
/// and block kinds along. Paragraphs are the blank-line-separated blocks the
/// producer already normalized, so no line heuristics run here. The plain
/// text of the result matches what the reader tokenizes; runs are rebased
/// per page and clamped at sentence/page boundaries.
pub fn split_into_pages_styled(styled: &StyledText, target_words: usize) -> Vec<PageDraft> {
    struct Sentence {
        paragraph: usize,
        kind: BlockKind,
        range: std::ops::Range<usize>,
    }

    let mut sentences: Vec<Sentence> = Vec::new();
    for (paragraph_index, paragraph_range) in styled.paragraph_ranges().into_iter().enumerate() {
        let kind = styled.kind_for_paragraph(paragraph_index);
        let text = &styled.text[paragraph_range.start..paragraph_range.end];
        for range in split_sentence_ranges(text) {
            sentences.push(Sentence {
                paragraph: paragraph_index,
                kind,
                range: paragraph_range.start + range.start
                    ..paragraph_range.start + range.end,
            });
        }
    }

    fn render_page(styled: &StyledText, page: &[Sentence]) -> PageDraft {
        let mut out = StyledText::plain("");
        let mut last_paragraph: Option<usize> = None;
        let mut local_paragraph = 0usize;
        for sentence in page {
            let piece = styled.slice(sentence.range.clone());
            let new_paragraph = last_paragraph != Some(sentence.paragraph);
            if new_paragraph {
                if !out.text.is_empty() {
                    out.text.push_str("\n\n");
                    local_paragraph += 1;
                }
                if sentence.kind != BlockKind::Normal {
                    out.blocks.push(crate::text::BlockMark {
                        paragraph: local_paragraph,
                        kind: sentence.kind,
                    });
                }
            } else if !out.text.is_empty() {
                out.text.push(if sentence.kind == BlockKind::CodeBlock {
                    '\n'
                } else {
                    ' '
                });
            }
            let base = out.text.len();
            out.text.push_str(&piece.text);
            for run in piece.runs {
                out.runs.push(crate::text::FormatRun {
                    start: base + run.start,
                    end: base + run.end,
                    flags: run.flags,
                });
            }
            last_paragraph = Some(sentence.paragraph);
        }
        out.normalize_runs();
        let word_count = word_tokens(&out.text).len() as i64;
        PageDraft {
            formats: out.to_payload(),
            content: out.text,
            word_count,
        }
    }

    let mut pages = Vec::new();
    let mut current: Vec<Sentence> = Vec::new();
    let mut current_words = 0usize;
    for sentence in sentences {
        // Scene breaks carry no words but must land on a page.
        let sentence_words = word_tokens(&styled.text[sentence.range.clone()]).len();
        if !current.is_empty() && current_words + sentence_words > target_words {
            pages.push(render_page(styled, &current));
            current.clear();
            current_words = 0;
        }
        current_words += sentence_words;
        current.push(sentence);
    }
    if !current.is_empty() {
        pages.push(render_page(styled, &current));
    }
    pages
}

/// Counts learnable tokens per key over page drafts: (key, first display
/// form, hits). This is the persisted index that Analyze, status bars,
/// and difficulty read instead of re-segmenting whole books.
pub(crate) fn token_counts_for_drafts(drafts: &[PageDraft]) -> Vec<(String, String, i64)> {
    let mut counts: HashMap<String, (String, i64)> = HashMap::new();
    for draft in drafts {
        for segment in crate::text::segment(&draft.content) {
            if let Some(key) = segment.key {
                let entry = counts
                    .entry(key)
                    .or_insert_with(|| (segment.text.clone(), 0));
                entry.1 += 1;
            }
        }
    }
    counts
        .into_iter()
        .map(|(key, (display, hits))| (key, display, hits))
        .collect()
}

/// Backfills the persisted token counts for a text imported before the
/// token-count table existed. Returns whether a backfill happened.
pub fn ensure_token_counts(
    conn: &mut rusqlite::Connection,
    text_id: i64,
) -> crate::services::ServiceResult<bool> {
    let texts = TextRepo::new(&*conn);
    if texts.get(text_id)?.is_none() || texts.has_token_counts(text_id)? {
        return Ok(false);
    }
    let contents = texts.page_contents(text_id)?;
    let drafts: Vec<PageDraft> = contents
        .into_iter()
        .map(|content| PageDraft {
            content,
            word_count: 0,
            formats: None,
        })
        .collect();
    let counts = token_counts_for_drafts(&drafts);
    let tx = conn.transaction().map_err(crate::db::DbError::from)?;
    TextRepo::new(&tx).replace_token_counts(text_id, &counts)?;
    tx.commit()?;
    Ok(true)
}

/// Replaces the content of one page of a paste/txt text and rebuilds
/// the book's token counts so Analyze sees the edited words. Returns
/// the new word count, or None when the page does not exist. Callers
/// must reject empty content and EPUB texts before calling.
pub fn update_page_text(
    conn: &mut rusqlite::Connection,
    text_id: i64,
    page_number: i64,
    content: &str,
) -> crate::services::ServiceResult<Option<i64>> {
    let content = content.trim();
    let word_count = word_tokens(content).len() as i64;
    let tx = conn.transaction().map_err(crate::db::DbError::from)?;
    let texts = TextRepo::new(&tx);
    if texts.get_page(text_id, page_number)?.is_none() {
        return Ok(None);
    }
    texts.update_page_content(text_id, page_number, content, word_count)?;
    // The page content hash changed; drop the scan marker so the next
    // lemmatizer run rescans this text even if word count stayed identical.
    tx.execute("DELETE FROM lemma_text_scans WHERE text_id = ?1", [text_id])?;
    let drafts: Vec<PageDraft> = texts
        .page_contents(text_id)?
        .into_iter()
        .map(|page_content| PageDraft {
            content: page_content,
            word_count: 0,
            formats: None,
        })
        .collect();
    let counts = token_counts_for_drafts(&drafts);
    texts.replace_token_counts(text_id, &counts)?;
    crate::services::library_stats::mark_text_dirty(&tx, text_id, true, true)?;
    tx.commit().map_err(crate::db::DbError::from)?;
    Ok(Some(word_count))
}

/// Imports a text atomically: text row and pages are created
/// together or discarded together. Deliberately no vocabulary is
/// created; words enter the vocabulary only through a deliberate
/// action. Empty or whitespace-only content is
/// rejected.
pub fn import_text(
    conn: &mut rusqlite::Connection,
    title: &str,
    content: &str,
    target_words: usize,
) -> crate::services::ServiceResult<ImportSummary> {
    let content = content.trim();
    if content.is_empty() {
        return Err(anyhow::anyhow!("Der Text ist leer.").into());
    }

    let drafts = split_into_pages(content, target_words);
    let pages: Vec<(String, i64)> = drafts
        .iter()
        .map(|draft| (draft.content.clone(), draft.word_count))
        .collect();

    let token_counts = token_counts_for_drafts(&drafts);
    let tx = conn.transaction().map_err(crate::db::DbError::from)?;
    let text_id = TextRepo::new(&tx).create_with_pages(title, "paste", &pages)?;
    TextRepo::new(&tx).replace_token_counts(text_id, &token_counts)?;
    crate::services::library_stats::mark_text_dirty(&tx, text_id, true, true)?;
    tx.commit()?;

    Ok(ImportSummary {
        text_id,
        pages: drafts.len() as i64,
        words: drafts.iter().map(|draft| draft.word_count).sum(),
        chapters: 0,
    })
}

/// Imports a parsed EPUB as chapters of sentence-aligned pages.
pub fn import_epub(
    conn: &mut rusqlite::Connection,
    title: &str,
    book: &EpubBook,
    target_words: usize,
) -> crate::services::ServiceResult<ImportSummary> {
    let mut chapters: Vec<(String, Vec<(String, i64, Option<String>)>)> = Vec::new();
    let mut page_total = 0i64;
    let mut word_total = 0i64;
    let mut merged_counts: HashMap<String, (String, i64)> = HashMap::new();

    for chapter in &book.chapters {
        let styled = chapter
            .formats
            .as_deref()
            .map(|payload| StyledText::from_payload(chapter.content.clone(), payload));
        let drafts = match &styled {
            Some(styled) if !styled.is_plain() => {
                split_into_pages_styled(styled, target_words)
            }
            _ => split_into_pages(&chapter.content, target_words),
        };
        if drafts.is_empty() {
            continue;
        }
        page_total += drafts.len() as i64;
        word_total += drafts.iter().map(|draft| draft.word_count).sum::<i64>();
        for (key, display, hits) in token_counts_for_drafts(&drafts) {
            let entry = merged_counts.entry(key).or_insert_with(|| (display, 0));
            entry.1 += hits;
        }
        let pages = drafts
            .into_iter()
            .map(|draft| (draft.content, draft.word_count, draft.formats))
            .collect();
        chapters.push((chapter.title.clone(), pages));
    }

    if chapters.is_empty() {
        return Err(anyhow::anyhow!("Die EPUB-Datei enthält keinen lesbaren Text.").into());
    }

    let tx = conn.transaction().map_err(crate::db::DbError::from)?;
    let text_id = TextRepo::new(&tx)
        .create_with_chapters_fmt(title, "epub", &chapters)
        .context("Das EPUB konnte nicht gespeichert werden.")?;
    let token_counts: Vec<(String, String, i64)> = merged_counts
        .into_iter()
        .map(|(key, (display, hits))| (key, display, hits))
        .collect();
    TextRepo::new(&tx).replace_token_counts(text_id, &token_counts)?;
    crate::services::library_stats::mark_text_dirty(&tx, text_id, true, true)?;
    tx.commit()?;

    Ok(ImportSummary {
        text_id,
        pages: page_total,
        words: word_total,
        chapters: chapters.len() as i64,
    })
}

/// Imports any `ParsedText` (see `text_formats`): EPUB-shaped input with
/// chapters is stored per chapter; everything else is stored as plain
/// pages from the joined chapter contents.
pub fn import_parsed(
    conn: &mut rusqlite::Connection,
    title: &str,
    parsed: &EpubBook,
    source_kind: &str,
    target_words: usize,
) -> crate::services::ServiceResult<ImportSummary> {
    if source_kind == "epub" {
        return import_epub(conn, title, parsed, target_words);
    }
    if source_kind == "md" {
        return import_styled(conn, title, parsed, target_words);
    }
    let content = parsed
        .chapters
        .iter()
        .map(|chapter| chapter.content.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    import_text(conn, title, &content, target_words)
}

/// Imports Markdown as a single styled stream (no chapter rows): chapter
/// payloads are concatenated paragraph-wise, then paginated with formatting.
fn import_styled(
    conn: &mut rusqlite::Connection,
    title: &str,
    parsed: &EpubBook,
    target_words: usize,
) -> crate::services::ServiceResult<ImportSummary> {
    let pieces: Vec<StyledText> = parsed
        .chapters
        .iter()
        .map(|chapter| match &chapter.formats {
            Some(payload) => StyledText::from_payload(chapter.content.clone(), payload),
            None => StyledText::plain(chapter.content.clone()),
        })
        .collect();
    let styled = StyledText::concat(&pieces);
    if styled.text.trim().is_empty() {
        return Err(anyhow::anyhow!("Der Text ist leer.").into());
    }
    let drafts = split_into_pages_styled(&styled, target_words);
    let pages: Vec<(String, i64, Option<String>)> = drafts
        .iter()
        .map(|draft| {
            (
                draft.content.clone(),
                draft.word_count,
                draft.formats.clone(),
            )
        })
        .collect();
    let token_counts = token_counts_for_drafts(&drafts);
    let words: i64 = drafts.iter().map(|draft| draft.word_count).sum();
    let page_count = drafts.len() as i64;
    let tx = conn.transaction().map_err(crate::db::DbError::from)?;
    let text_id = TextRepo::new(&tx).create_with_pages_fmt(title, "md", &pages)?;
    TextRepo::new(&tx).replace_token_counts(text_id, &token_counts)?;
    crate::services::library_stats::mark_text_dirty(&tx, text_id, true, true)?;
    tx.commit()?;
    Ok(ImportSummary {
        text_id,
        pages: page_count,
        words,
        chapters: 0,
    })
}

/// Separates paragraphs and resolves soft line breaks.
///
/// A blank line is always a paragraph boundary. Within a block,
/// the shape of the lines decides:
///
/// * If the block looks like hard-wrapped body text (uniform lines
///   around 60–95 characters that mostly end mid-sentence), the
///   lines are joined with a space.
/// * Otherwise a line break separates a paragraph when the previous line ends
///   with punctuation or the line is short and the next one begins with
///   an uppercase letter, digit, quotation mark or bullet
///   character. This preserves tables of contents, headings and
///   single-line paragraphs without cutting up normal prose.
fn split_paragraphs(text: &str) -> Vec<String> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut paragraphs = Vec::new();
    let mut block: Vec<&str> = Vec::new();

    for line in normalized.lines() {
        let line = line.trim();
        if line.is_empty() {
            push_block(&mut block, &mut paragraphs);
        } else {
            block.push(line);
        }
    }
    push_block(&mut block, &mut paragraphs);
    paragraphs
}

/// Joins wrapped lines with a space, except at a hyphenated line break:
/// `Häu-` + `ser` becomes `Häuser` (the syllable hyphen is dropped). True
/// compound hyphens at a line break fuse the same way; the compound
/// splitter can still recover the parts.
fn join_lines(lines: &[&str]) -> String {
    let mut joined = String::new();
    for line in lines {
        if joined.is_empty() {
            joined.push_str(line);
            continue;
        }
        let hyphenated_break = joined.ends_with('-')
            && joined[..joined.len() - 1]
                .chars()
                .last()
                .is_some_and(|c| c.is_alphabetic())
            && line.chars().next().is_some_and(|c| c.is_lowercase());
        if hyphenated_break {
            joined.pop();
            joined.push_str(line);
        } else {
            joined.push(' ');
            joined.push_str(line);
        }
    }
    joined
}

/// Converts a block of lines into one or more paragraphs.
fn push_block(block: &mut Vec<&str>, paragraphs: &mut Vec<String>) {
    if block.is_empty() {
        return;
    }
    if block.len() == 1 || looks_hard_wrapped(block) {
        paragraphs.push(join_lines(block));
        block.clear();
        return;
    }

    let mut current: Vec<&str> = vec![block[0]];
    for line in &block[1..] {
        let previous = current.last().copied().unwrap_or("");
        if is_paragraph_break(previous, line) {
            paragraphs.push(join_lines(&current));
            current = vec![line];
        } else {
            current.push(line);
        }
    }
    paragraphs.push(join_lines(&current));
    block.clear();
}

/// Recognizes hard-wrapped body text by uniform line lengths and
/// by the fact that most lines end mid-sentence.
fn looks_hard_wrapped(lines: &[&str]) -> bool {
    if lines.len() < 2 {
        return false;
    }
    let mut lengths: Vec<usize> = lines.iter().map(|line| line.chars().count()).collect();
    lengths.sort_unstable();
    let median = lengths[lengths.len() / 2];
    let without_sentence_end = lines.iter().filter(|line| !ends_sentence(line)).count();
    (60..=95).contains(&median) && without_sentence_end * 2 >= lines.len()
}

/// Decides whether a single line break starts a new paragraph.
fn is_paragraph_break(previous: &str, next: &str) -> bool {
    if ends_sentence(previous) {
        return true;
    }
    let starts_block = next.chars().next().is_some_and(|character| {
        character.is_uppercase()
            || character.is_ascii_digit()
            || matches!(character, '„' | '“' | '«' | '"' | '–' | '—' | '-' | '•')
    });
    previous.chars().count() <= 60 && starts_block
}

/// Checks whether a line ends with punctuation; closing
/// quotation marks are skipped.
fn is_closing_quote(character: char) -> bool {
    matches!(
        character,
        '"' | '\'' | '„' | '“' | '”' | '‘' | '’' | '«' | '»'
    )
}

fn ends_sentence(line: &str) -> bool {
    let mut chars = line.trim_end().chars().rev();
    let mut last = chars.next();
    while let Some(character) = last {
        if !is_closing_quote(character) {
            break;
        }
        last = chars.next();
    }
    matches!(last, Some('.' | '!' | '?' | '…' | ':'))
}

/// Joins a page's sentences: same paragraph with a space,
/// a new paragraph with a blank line.
fn render_page(sentences: &[(usize, String)]) -> PageDraft {
    let mut content = String::new();
    let mut previous_paragraph = None;
    for (paragraph_index, sentence) in sentences {
        match previous_paragraph {
            Some(previous) if previous == *paragraph_index => content.push(' '),
            Some(_) => content.push_str("\n\n"),
            None => {}
        }
        content.push_str(sentence);
        previous_paragraph = Some(*paragraph_index);
    }
    let word_count = word_tokens(&content).len() as i64;
    PageDraft {
        content,
        word_count,
        formats: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::setup;
    use crate::models::Status;
    use crate::repo::{TermRepo, TextRepo};


    #[test]
    fn split_preserves_paragraphs_and_respects_target() {
        let p1 = "Der Hund schläft. Die Katze jagt eine Maus. Das Kind lacht laut.";
        let p2 = "Am Morgen regnet es. Am Abend scheint die Sonne.";
        let text = format!("{p1}\n\n{p2}");
        let pages = split_into_pages(&text, 6);
        assert!(pages.len() >= 2);
        assert!(pages.iter().all(|p| p.word_count >= 3));
        let rejoined: Vec<String> = pages.iter().map(|p| p.content.clone()).collect();
        let flat = rejoined.join("\n\n").replace("\n\n\n\n", "\n\n");
        assert!(flat.contains("Der Hund schläft."));
        assert!(flat.contains("Am Abend scheint die Sonne."));
    }

    #[test]
    fn single_newlines_separate_sentences_into_paragraphs() {
        let pages = split_into_pages("Erster Absatz.\nZweiter Absatz.", 150);
        assert_eq!(pages[0].content, "Erster Absatz.\n\nZweiter Absatz.");
    }

    #[test]
    fn blank_lines_with_spaces_still_separate_paragraphs() {
        let pages = split_into_pages("Erster Absatz.\n \nZweiter Absatz.", 150);
        assert_eq!(pages[0].content, "Erster Absatz.\n\nZweiter Absatz.");
    }

    #[test]
    fn hard_wrapped_lines_are_joined_with_spaces() {
        let text = "Dies ist ein langer Satz, der über mehrere Zeilen läuft und am Ende\n\
                    noch weitergeht, weil die Zeile hart umbrochen wurde und der Satz\n\
                    schließlich endet.";
        let content = &split_into_pages(text, 150)[0].content;
        assert!(
            !content.contains('\n'),
            "hard wraps must disappear: {content:?}"
        );
        assert!(
            content.contains("Ende noch weitergeht"),
            "words from wrapped lines must be joined: {content:?}"
        );
    }

    #[test]
    fn table_of_contents_lines_become_paragraphs() {
        let pages = split_into_pages("Inhalt\nKAPITEL 1\nKAPITEL 2", 150);
        assert_eq!(pages[0].content, "Inhalt\n\nKAPITEL 1\n\nKAPITEL 2");
    }

    #[test]
    fn windows_line_endings_are_normalized() {
        let pages = split_into_pages("Erster Absatz.\r\n\r\nZweiter Absatz.", 150);
        assert_eq!(pages[0].content, "Erster Absatz.\n\nZweiter Absatz.");
    }

    #[test]
    fn split_does_not_cut_sentences() {
        let text = "Eins zwei drei. Vier fünf sechs. Sieben acht neun.";
        for p in split_into_pages(text, 2) {
            let t = p.content.trim();
            assert!(
                t.ends_with('.') || t.ends_with('!') || t.ends_with('?') || t.ends_with('…'),
                "page ended mid-sentence: {t}"
            );
        }
    }

    #[test]
    fn import_creates_pages_without_vocabulary_rows() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let s = import_text(
            &mut conn,
            "Test",
            "Das Haus ist groß. Der Baum ist grün.",
            150,
        )
        .unwrap();
        assert_eq!(s.pages, 1);
        assert_eq!(s.words, 8);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM terms", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0, "text import must not create vocabulary rows");
    }

    #[test]
    fn import_keeps_existing_terms_untouched() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        TermRepo::new(&conn)
            .upsert_seed("Haus", "house", "", None, Status::Known, &[])
            .unwrap();
        import_text(&mut conn, "Test", "Das Haus ist groß.", 150).unwrap();
        let repo = TermRepo::new(&conn);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM terms", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
        let t = repo.find_by_lc("haus").unwrap().unwrap();
        assert_eq!(t.status, Status::Known);
        assert_eq!(t.meaning, "house");
    }

    #[test]
    fn import_rejects_empty_or_whitespace_content() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        for content in ["", "  \n\t "] {
            assert!(
                import_text(&mut conn, "Leer", content, 150).is_err(),
                "content {content:?} should be rejected"
            );
        }
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM texts", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn import_reports_words_and_creates_multiple_pages() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let s = import_text(&mut conn, "Test", "Eins zwei drei. Vier fünf sechs.", 2).unwrap();
        assert_eq!(s.pages, 2);
        assert_eq!(s.words, 6);
        let texts = TextRepo::new(&conn);
        assert_eq!(texts.page_count(s.text_id).unwrap(), 2);
        let first = texts.get_page(s.text_id, 1).unwrap().unwrap();
        assert_eq!(first.content, "Eins zwei drei.");
    }

    #[test]
    fn epub_import_creates_chapters_and_global_pages() {
        use crate::services::epub::EpubChapter;

        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let book = EpubBook {
            title: Some("Buch".to_string()),
            chapters: vec![
                EpubChapter {
                    title: "Eins".to_string(),
                    content: "Eins zwei drei. Vier fünf sechs.".to_string(),
                    formats: None,
                },
                EpubChapter {
                    title: "Zwei".to_string(),
                    content: "Sieben acht neun.".to_string(),
                    formats: None,
                },
            ],
        };
        let summary = import_epub(&mut conn, "Buch", &book, 3).unwrap();
        assert_eq!(summary.chapters, 2);
        assert_eq!(summary.pages, 3);
        assert_eq!(summary.words, 9);

        let repo = TextRepo::new(&conn);
        let chapters = repo.chapters(summary.text_id).unwrap();
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].title, "Eins");
        assert_eq!((chapters[0].start_page, chapters[0].end_page), (1, 2));
        assert_eq!((chapters[1].start_page, chapters[1].end_page), (3, 3));
        assert_eq!(repo.page_count(summary.text_id).unwrap(), 3);
    }
}
