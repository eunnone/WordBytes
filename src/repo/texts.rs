//! Repository for texts and their pre-split pages.

use std::collections::HashMap;

use crate::db::{now_iso, Result};
use rusqlite::{params, OptionalExtension, Row};

const PAGE_COLUMNS: &str =
    "id, text_id, page_number, content, word_count, read_at, seconds_viewed, bottom_reached, formats";

const SUMMARY_SQL: &str = "SELECT t.id, t.title,
         (SELECT COUNT(*) FROM pages p WHERE p.text_id = t.id) AS page_count,
         (SELECT COUNT(*) FROM pages p
           WHERE p.text_id = t.id AND p.read_at IS NOT NULL) AS pages_read,
         t.current_page, t.last_read_at, t.created_at,
         (SELECT COALESCE(SUM(p.word_count), 0) FROM pages p WHERE p.text_id = t.id) AS total_words,
         (SELECT COUNT(*) FROM chapters c WHERE c.text_id = t.id) AS chapter_count
    FROM texts t
   ORDER BY COALESCE(t.last_read_at, t.created_at) DESC, t.id DESC";

/// A stored page of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub id: i64,
    pub text_id: i64,
    pub page_number: i64,
    pub content: String,
    pub word_count: i64,
    pub read_at: Option<String>,
    /// Visible dwell accumulated over all visits (heartbeat reports).
    pub seconds_viewed: i64,
    /// Whether the page bottom/footer was seen at least once.
    pub bottom_reached: bool,
    /// JSON formatting sidecar (see `text::format`); `None` for plain pages.
    pub formats: Option<String>,
}

/// A text with progress information for the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextSummary {
    pub id: i64,
    pub title: String,
    pub page_count: i64,
    pub pages_read: i64,
    pub current_page: i64,
    pub last_read_at: Option<String>,
    pub created_at: String,
    pub total_words: i64,
    pub chapter_count: i64,
}

/// A chapter is a contiguous range of pages in a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chapter {
    pub id: i64,
    pub text_id: i64,
    pub chapter_number: i64,
    pub title: String,
    pub start_page: i64,
    pub end_page: i64,
}

/// One persisted token count of a text: normalized key, first display
/// form, and total hits across all pages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenCountRow {
    pub key: String,
    pub display: String,
    pub hits: i64,
}

/// Stored word status distribution of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextWordStats {
    pub total_words: i64,
    pub unique_words: i64,
    pub unknown: i64,
    pub learning: i64,
    pub known: i64,
    pub ignored: i64,
    /// Likely names that were not counted as Unknown.
    pub likely_names: i64,
    pub calculated_at: String,
}

impl TextWordStats {
    /// Distinct words after excluding likely names from Unknown.
    pub fn counted_words(&self) -> i64 {
        (self.unique_words - self.likely_names).max(0)
    }
}

/// A text's master data for the reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextRecord {
    pub id: i64,
    pub title: String,
    pub current_page: i64,
    pub page_count: i64,
    pub chapter_count: i64,
    pub source: String,
}

/// Repository for texts and pages. All methods operate on a borrowed
/// connection; transactions are started by the calling services.
pub struct TextRepo<'a> {
    conn: &'a rusqlite::Connection,
}

impl<'a> TextRepo<'a> {
    /// Binds the repository to a borrowed connection (or a transaction).
    pub fn new(conn: &'a rusqlite::Connection) -> Self {
        Self { conn }
    }
}

impl TextRepo<'_> {
    /// Creates a text along with its pages. Pages are numbered starting at 1.
    pub fn create_with_pages(
        &self,
        title: &str,
        source: &str,
        pages: &[(String, i64)],
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO texts (title, source, created_at, current_page)
             VALUES (?1, ?2, ?3, 1)",
            params![title, source, now_iso()],
        )?;
        let text_id = self.conn.last_insert_rowid();

        let mut stmt = self.conn.prepare(
            "INSERT INTO pages (text_id, page_number, content, word_count)
             VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (index, (content, word_count)) in pages.iter().enumerate() {
            stmt.execute(params![text_id, index as i64 + 1, content, word_count])?;
        }
        Ok(text_id)
    }

    /// Like [`TextRepo::create_with_pages`], but each page also carries its
    /// optional formatting sidecar payload.
    pub fn create_with_pages_fmt(
        &self,
        title: &str,
        source: &str,
        pages: &[(String, i64, Option<String>)],
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO texts (title, source, created_at, current_page)
             VALUES (?1, ?2, ?3, 1)",
            params![title, source, now_iso()],
        )?;
        let text_id = self.conn.last_insert_rowid();

        let mut stmt = self.conn.prepare(
            "INSERT INTO pages (text_id, page_number, content, word_count, formats)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for (index, (content, word_count, formats)) in pages.iter().enumerate() {
            stmt.execute(params![
                text_id,
                index as i64 + 1,
                content,
                word_count,
                formats
            ])?;
        }
        Ok(text_id)
    }

    /// Creates a text with chapters. Pages are numbered globally, but each
    /// chapter records the page range it owns. A page never crosses a chapter
    /// boundary because the caller splits each chapter separately.
    pub fn create_with_chapters(
        &self,
        title: &str,
        source: &str,
        chapters: &[(String, Vec<(String, i64)>)],
    ) -> Result<i64> {
        let converted: Vec<(String, Vec<(String, i64, Option<String>)>)> = chapters
            .iter()
            .map(|(chapter_title, pages)| {
                (
                    chapter_title.clone(),
                    pages
                        .iter()
                        .map(|(content, word_count)| (content.clone(), *word_count, None))
                        .collect(),
                )
            })
            .collect();
        self.create_with_chapters_fmt(title, source, &converted)
    }

    /// Like [`TextRepo::create_with_chapters`], but each page also carries
    /// its optional formatting sidecar payload.
    pub fn create_with_chapters_fmt(
        &self,
        title: &str,
        source: &str,
        chapters: &[(String, Vec<(String, i64, Option<String>)>)],
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO texts (title, source, created_at, current_page)
             VALUES (?1, ?2, ?3, 1)",
            params![title, source, now_iso()],
        )?;
        let text_id = self.conn.last_insert_rowid();

        let mut page_stmt = self.conn.prepare(
            "INSERT INTO pages (text_id, page_number, content, word_count, formats)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        let mut chapter_stmt = self.conn.prepare(
            "INSERT INTO chapters
                 (text_id, chapter_number, title, start_page, end_page)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;

        let mut page_number = 1i64;
        let mut chapter_number = 1i64;
        for (chapter_title, pages) in chapters {
            if pages.is_empty() {
                continue;
            }
            let start_page = page_number;
            for (content, word_count, formats) in pages {
                page_stmt.execute(params![
                    text_id,
                    page_number,
                    content,
                    word_count,
                    formats
                ])?;
                page_number += 1;
            }
            let end_page = page_number - 1;
            chapter_stmt.execute(params![
                text_id,
                chapter_number,
                chapter_title,
                start_page,
                end_page
            ])?;
            chapter_number += 1;
        }
        Ok(text_id)
    }

    /// Lists all texts with page counts and reading progress, most recently
    /// read or created first.
    pub fn list(&self) -> Result<Vec<TextSummary>> {
        let mut stmt = self.conn.prepare(SUMMARY_SQL)?;
        let rows = stmt.query_map([], map_summary)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Loads a text's master data.
    pub fn get(&self, id: i64) -> Result<Option<TextRecord>> {
        let sql = "SELECT t.id, t.title, t.current_page,
                          (SELECT COUNT(*) FROM pages p WHERE p.text_id = t.id),
                          (SELECT COUNT(*) FROM chapters c WHERE c.text_id = t.id), t.source
                     FROM texts t
                    WHERE t.id = ?1";
        let record = self
            .conn
            .query_row(sql, [id], |row| {
                Ok(TextRecord {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    current_page: row.get(2)?,
                    page_count: row.get(3)?,
                    chapter_count: row.get(4)?,
                    source: row.get(5)?,
                })
            })
            .optional()?;
        Ok(record)
    }

    /// Loads a single page of a text.
    pub fn get_page(&self, text_id: i64, page_number: i64) -> Result<Option<Page>> {
        let sql =
            format!("SELECT {PAGE_COLUMNS} FROM pages WHERE text_id = ?1 AND page_number = ?2");
        let mut stmt = self.conn.prepare(&sql)?;
        let page = stmt
            .query_row(params![text_id, page_number], map_page)
            .optional()?;
        Ok(page)
    }

    /// Counts the pages of a text.
    pub fn page_count(&self, text_id: i64) -> Result<i64> {
        let count = self.conn.query_row(
            "SELECT COUNT(*) FROM pages WHERE text_id = ?1",
            [text_id],
            |row| row.get(0),
        )?;
        Ok(count)
    }

    /// Lists a text's chapters in reading order.
    pub fn chapters(&self, text_id: i64) -> Result<Vec<Chapter>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, text_id, chapter_number, title, start_page, end_page
               FROM chapters
              WHERE text_id = ?1
              ORDER BY chapter_number",
        )?;
        let rows = stmt.query_map([text_id], map_chapter)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Returns the chapter that contains a page.
    pub fn chapter_for_page(&self, text_id: i64, page_number: i64) -> Result<Option<Chapter>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, text_id, chapter_number, title, start_page, end_page
               FROM chapters
              WHERE text_id = ?1 AND start_page <= ?2 AND end_page >= ?2
              ORDER BY chapter_number
              LIMIT 1",
        )?;
        Ok(stmt
            .query_row(params![text_id, page_number], map_chapter)
            .optional()?)
    }

    /// Counts a text's chapters.
    pub fn chapter_count(&self, text_id: i64) -> Result<i64> {
        let count = self.conn.query_row(
            "SELECT COUNT(*) FROM chapters WHERE text_id = ?1",
            [text_id],
            |row| row.get(0),
        )?;
        Ok(count)
    }

    /// Returns the contents of all pages of a text in order.
    pub fn page_contents(&self, text_id: i64) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT content FROM pages WHERE text_id = ?1 ORDER BY page_number")?;
        let rows = stmt.query_map([text_id], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<String>>>()?)
    }

    /// Returns `(page_number, content)` pairs in reading order, used for
    /// content-based scan fingerprints.
    pub fn page_entries(&self, text_id: i64) -> Result<Vec<(i64, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT page_number, content FROM pages WHERE text_id = ?1 ORDER BY page_number",
        )?;
        let rows = stmt.query_map([text_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Sum of the words of all pages.
    pub fn total_words(&self, text_id: i64) -> Result<i64> {
        let total = self.conn.query_row(
            "SELECT COALESCE(SUM(word_count), 0) FROM pages WHERE text_id = ?1",
            [text_id],
            |row| row.get(0),
        )?;
        Ok(total)
    }

    /// Loads a text's stored status distribution.
    pub fn word_stats(&self, text_id: i64) -> Result<Option<TextWordStats>> {
        let sql = "SELECT total_words, unique_words, unknown_count, learning_count,
                          known_count, ignored_count, likely_names_count, calculated_at
                     FROM text_word_stats WHERE text_id = ?1";
        Ok(self
            .conn
            .query_row(sql, [text_id], map_word_stats)
            .optional()?)
    }

    /// Loads the status distributions of all texts as a map.
    pub fn all_word_stats(&self) -> Result<HashMap<i64, TextWordStats>> {
        let mut stmt = self.conn.prepare(
            "SELECT text_id, total_words, unique_words, unknown_count, learning_count,
                    known_count, ignored_count, likely_names_count, calculated_at
               FROM text_word_stats",
        )?;
        let rows = stmt.query_map([], |row| {
            let text_id: i64 = row.get(0)?;
            let stats = TextWordStats {
                total_words: row.get(1)?,
                unique_words: row.get(2)?,
                unknown: row.get(3)?,
                learning: row.get(4)?,
                known: row.get(5)?,
                ignored: row.get(6)?,
                likely_names: row.get(7)?,
                calculated_at: row.get(8)?,
            };
            Ok((text_id, stats))
        })?;
        let mut stats = HashMap::new();
        for row in rows {
            let (text_id, value) = row?;
            stats.insert(text_id, value);
        }
        Ok(stats)
    }

    /// IDs of texts that already have a stored status distribution.
    pub fn stored_stat_text_ids(&self) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare("SELECT text_id FROM text_word_stats")?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Total number of stored texts.
    pub fn text_count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM texts", [], |row| row.get(0))?)
    }

    /// Replaces the persisted per-text token counts (key, display, hits).
    pub fn replace_token_counts(
        &self,
        text_id: i64,
        counts: &[(String, String, i64)],
    ) -> Result<()> {
        self.conn.execute(
            "DELETE FROM text_token_counts WHERE text_id = ?1",
            [text_id],
        )?;
        let mut stmt = self.conn.prepare(
            "INSERT INTO text_token_counts (text_id, key, display, hits) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (key, display, hits) in counts {
            stmt.execute(rusqlite::params![text_id, key, display, hits])?;
        }
        Ok(())
    }

    /// Persisted token counts of a text (empty when never populated).
    pub fn token_counts(&self, text_id: i64) -> Result<Vec<TokenCountRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT key, display, hits FROM text_token_counts WHERE text_id = ?1 ORDER BY hits DESC, key",
        )?;
        let rows = stmt.query_map([text_id], |row| {
            Ok(TokenCountRow {
                key: row.get(0)?,
                display: row.get(1)?,
                hits: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Whether token counts were already persisted for a text.
    pub fn has_token_counts(&self, text_id: i64) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM text_token_counts WHERE text_id = ?1)",
            [text_id],
            |row| row.get(0),
        )?)
    }

    /// Stores or replaces a text's status distribution.
    pub fn save_word_stats(&self, text_id: i64, stats: &TextWordStats) -> Result<()> {
        self.conn.execute(
            "INSERT INTO text_word_stats
                (text_id, total_words, unique_words, unknown_count, learning_count,
                 known_count, ignored_count, likely_names_count, calculated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(text_id) DO UPDATE SET
                total_words = excluded.total_words,
                unique_words = excluded.unique_words,
                unknown_count = excluded.unknown_count,
                learning_count = excluded.learning_count,
                known_count = excluded.known_count,
                ignored_count = excluded.ignored_count,
                likely_names_count = excluded.likely_names_count,
                calculated_at = excluded.calculated_at",
            params![
                text_id,
                stats.total_words,
                stats.unique_words,
                stats.unknown,
                stats.learning,
                stats.known,
                stats.ignored,
                stats.likely_names,
                stats.calculated_at,
            ],
        )?;
        Ok(())
    }

    /// Renames a text.
    pub fn rename(&self, id: i64, title: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE texts SET title = ?2 WHERE id = ?1",
            params![id, title],
        )?;
        Ok(())
    }

    /// Deletes a text. The pages are removed via `ON DELETE CASCADE`.
    pub fn delete(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM texts WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Sets the current page and clamps it to the available range.
    pub fn set_current_page(&self, text_id: i64, page_number: i64) -> Result<()> {
        let max_page = self.page_count(text_id)?.max(1);
        let page_number = page_number.clamp(1, max_page);
        self.conn.execute(
            "UPDATE texts SET current_page = ?2 WHERE id = ?1",
            params![text_id, page_number],
        )?;
        Ok(())
    }

    /// Records that a page was opened: updates the
    /// reading timestamp and the current page without marking the page as
    /// read.
    pub fn touch_read(&self, text_id: i64, page_number: i64, now: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE texts
                SET last_read_at = ?3,
                    current_page = MIN(?2, MAX(1, (SELECT COUNT(*) FROM pages WHERE text_id = ?1)))
              WHERE id = ?1",
            params![text_id, page_number, now],
        )?;
        Ok(())
    }

    /// Marks a page as read. The first read timestamp is
    /// preserved; `texts.last_read_at` is updated and
    /// `texts.current_page` jumps to the next page (the last page
    /// stays the last).
    pub fn mark_page_read(&self, text_id: i64, page_number: i64, now: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE pages SET read_at = COALESCE(read_at, ?3)
              WHERE text_id = ?1 AND page_number = ?2",
            params![text_id, page_number, now],
        )?;
        self.conn.execute(
            "UPDATE texts
                SET last_read_at = ?3,
                    current_page = MIN(?2 + 1,
                        MAX(1, (SELECT COUNT(*) FROM pages WHERE text_id = ?1)))
              WHERE id = ?1",
            params![text_id, page_number, now],
        )?;
        Ok(())
    }
    /// Accumulates one heartbeat chunk of visible dwell on a page.
    /// `bottom_reached` is sticky: once the bottom was seen it stays seen.
    pub fn add_page_view(
        &self,
        text_id: i64,
        page_number: i64,
        seconds: i64,
        bottom_reached: bool,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE pages
                SET seconds_viewed = seconds_viewed + ?3,
                    bottom_reached = MAX(bottom_reached, ?4)
              WHERE text_id = ?1 AND page_number = ?2",
            params![text_id, page_number, seconds.max(0), bottom_reached as i64],
        )?;
        Ok(())
    }

    /// Marks a page completed without moving the text's current page
    /// (unlike `mark_page_read`, which jumps ahead for the manual button).
    /// The first completion timestamp is preserved.
    pub fn mark_completed(&self, text_id: i64, page_number: i64, now: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE pages SET read_at = COALESCE(read_at, ?3)
              WHERE text_id = ?1 AND page_number = ?2",
            params![text_id, page_number, now],
        )?;
        self.conn.execute(
            "UPDATE texts SET last_read_at = ?2 WHERE id = ?1",
            params![text_id, now],
        )?;
        Ok(())
    }
    /// Replaces one page's content (manual editing of paste/txt texts).
    /// Returns false when the page does not exist.
    pub fn update_page_content(
        &self,
        text_id: i64,
        page_number: i64,
        content: &str,
        word_count: i64,
    ) -> Result<bool> {
        let updated = self.conn.execute(
            "UPDATE pages SET content = ?3, word_count = ?4, formats = NULL
              WHERE text_id = ?1 AND page_number = ?2",
            params![text_id, page_number, content, word_count],
        )?;
        Ok(updated > 0)
    }
}

fn map_page(row: &Row<'_>) -> rusqlite::Result<Page> {
    Ok(Page {
        id: row.get(0)?,
        text_id: row.get(1)?,
        page_number: row.get(2)?,
        content: row.get(3)?,
        word_count: row.get(4)?,
        read_at: row.get(5)?,
        seconds_viewed: row.get(6)?,
        bottom_reached: row.get::<_, i64>(7)? != 0,
        formats: row.get(8)?,
    })
}

fn map_summary(row: &Row<'_>) -> rusqlite::Result<TextSummary> {
    Ok(TextSummary {
        id: row.get(0)?,
        title: row.get(1)?,
        page_count: row.get(2)?,
        pages_read: row.get(3)?,
        current_page: row.get(4)?,
        last_read_at: row.get(5)?,
        created_at: row.get(6)?,
        total_words: row.get(7)?,
        chapter_count: row.get(8)?,
    })
}

fn map_chapter(row: &Row<'_>) -> rusqlite::Result<Chapter> {
    Ok(Chapter {
        id: row.get(0)?,
        text_id: row.get(1)?,
        chapter_number: row.get(2)?,
        title: row.get(3)?,
        start_page: row.get(4)?,
        end_page: row.get(5)?,
    })
}

fn map_word_stats(row: &Row<'_>) -> rusqlite::Result<TextWordStats> {
    Ok(TextWordStats {
        total_words: row.get(0)?,
        unique_words: row.get(1)?,
        unknown: row.get(2)?,
        learning: row.get(3)?,
        known: row.get(4)?,
        ignored: row.get(5)?,
        likely_names: row.get(6)?,
        calculated_at: row.get(7)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::setup;


    #[test]
    fn mark_page_read_is_idempotent() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let id = TextRepo::new(&conn)
            .create_with_pages("T", "paste", &[("Hallo Welt.".into(), 2)])
            .unwrap();
        let repo = TextRepo::new(&conn);
        repo.mark_page_read(id, 1, "2026-01-01T00:00:00Z").unwrap();
        repo.mark_page_read(id, 1, "2026-02-02T00:00:00Z").unwrap();
        let p = repo.get_page(id, 1).unwrap().unwrap();
        assert_eq!(p.read_at.as_deref(), Some("2026-01-01T00:00:00Z"));
    }

    #[test]
    fn page_views_accumulate_and_completion_keeps_current_page() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let id = TextRepo::new(&conn)
            .create_with_pages("T", "paste", &[("Eins.".into(), 1), ("Zwei.".into(), 1)])
            .unwrap();
        let repo = TextRepo::new(&conn);
        repo.add_page_view(id, 1, 30, false).unwrap();
        repo.add_page_view(id, 1, 15, true).unwrap();
        let p = repo.get_page(id, 1).unwrap().unwrap();
        assert_eq!(p.seconds_viewed, 45);
        assert!(p.bottom_reached);

        repo.mark_completed(id, 1, "2026-01-01T00:00:00Z").unwrap();
        repo.mark_completed(id, 1, "2026-02-02T00:00:00Z").unwrap();
        let p = repo.get_page(id, 1).unwrap().unwrap();
        assert_eq!(p.read_at.as_deref(), Some("2026-01-01T00:00:00Z"));
        // Implicit completion must not jump the current page ahead.
        let text = repo.get(id).unwrap().unwrap();
        assert_eq!(text.current_page, 1);
    }

    #[test]
    fn touch_read_sets_last_read_and_page_without_marking_the_page() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let id = TextRepo::new(&conn)
            .create_with_pages(
                "T",
                "paste",
                &[("Eins zwei.".into(), 2), ("Drei vier.".into(), 2)],
            )
            .unwrap();
        let repo = TextRepo::new(&conn);

        repo.touch_read(id, 2, "2026-01-01T00:00:00Z").unwrap();
        let summary = repo.list().unwrap().into_iter().next().unwrap();
        assert_eq!(summary.current_page, 2);
        assert_eq!(
            summary.last_read_at.as_deref(),
            Some("2026-01-01T00:00:00Z")
        );
        assert_eq!(repo.get_page(id, 2).unwrap().unwrap().read_at, None);
    }

    #[test]
    fn create_list_get_rename_and_delete_roundtrip() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TextRepo::new(&conn);
        let id = repo
            .create_with_pages(
                "Titel",
                "paste",
                &[("Eins zwei drei.".into(), 3), ("Vier fünf.".into(), 2)],
            )
            .unwrap();

        let listed = repo.list().unwrap();
        assert_eq!(listed.len(), 1);
        let summary = &listed[0];
        assert_eq!(summary.id, id);
        assert_eq!(summary.title, "Titel");
        assert_eq!(summary.page_count, 2);
        assert_eq!(summary.pages_read, 0);
        assert_eq!(summary.current_page, 1);
        assert!(summary.last_read_at.is_none());

        let record = repo.get(id).unwrap().unwrap();
        assert_eq!(record.id, id);
        assert_eq!(record.title, "Titel");
        assert_eq!(record.current_page, 1);
        assert_eq!(record.page_count, 2);

        repo.rename(id, "Neu").unwrap();
        assert_eq!(repo.get(id).unwrap().unwrap().title, "Neu");

        repo.delete(id).unwrap();
        assert!(repo.get(id).unwrap().is_none());
        assert_eq!(repo.page_count(id).unwrap(), 0);
        let pages: i64 = conn
            .query_row("SELECT COUNT(*) FROM pages WHERE text_id = ?1", [id], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(pages, 0);
    }

    #[test]
    fn mark_page_read_updates_text_progress_and_list_counts() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let id = TextRepo::new(&conn)
            .create_with_pages(
                "T",
                "paste",
                &[("Eins zwei.".into(), 2), ("Drei vier.".into(), 2)],
            )
            .unwrap();
        let repo = TextRepo::new(&conn);

        repo.mark_page_read(id, 1, "2026-01-01T00:00:00Z").unwrap();
        let summary = repo.list().unwrap().into_iter().next().unwrap();
        assert_eq!(summary.pages_read, 1);
        assert_eq!(summary.current_page, 2);
        assert_eq!(
            summary.last_read_at.as_deref(),
            Some("2026-01-01T00:00:00Z")
        );

        repo.mark_page_read(id, 2, "2026-01-02T00:00:00Z").unwrap();
        let summary = repo.list().unwrap().into_iter().next().unwrap();
        assert_eq!(summary.pages_read, 2);
        assert_eq!(summary.current_page, 2);
        assert_eq!(
            summary.last_read_at.as_deref(),
            Some("2026-01-02T00:00:00Z")
        );
    }

    #[test]
    fn set_current_page_clamps_to_existing_pages() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let id = TextRepo::new(&conn)
            .create_with_pages(
                "T",
                "paste",
                &[("Eins zwei.".into(), 2), ("Drei vier.".into(), 2)],
            )
            .unwrap();
        let repo = TextRepo::new(&conn);

        repo.set_current_page(id, 5).unwrap();
        assert_eq!(repo.get(id).unwrap().unwrap().current_page, 2);
        repo.set_current_page(id, 0).unwrap();
        assert_eq!(repo.get(id).unwrap().unwrap().current_page, 1);
    }

    #[test]
    fn create_with_chapters_records_page_ranges_and_lookup() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TextRepo::new(&conn);
        let chapters = vec![
            (
                "Eins".to_string(),
                vec![("Eins eins.".to_string(), 2), ("Zwei zwei.".to_string(), 2)],
            ),
            ("Zwei".to_string(), vec![("Drei drei.".to_string(), 2)]),
        ];
        let id = repo
            .create_with_chapters("Buch", "epub", &chapters)
            .unwrap();

        assert_eq!(repo.page_count(id).unwrap(), 3);
        assert_eq!(repo.chapter_count(id).unwrap(), 2);
        let stored = repo.chapters(id).unwrap();
        assert_eq!(stored.len(), 2);
        assert_eq!(stored[0].chapter_number, 1);
        assert_eq!(stored[0].title, "Eins");
        assert_eq!((stored[0].start_page, stored[0].end_page), (1, 2));
        assert_eq!(stored[1].chapter_number, 2);
        assert_eq!((stored[1].start_page, stored[1].end_page), (3, 3));

        assert_eq!(repo.chapter_for_page(id, 1).unwrap().unwrap().title, "Eins");
        assert_eq!(repo.chapter_for_page(id, 2).unwrap().unwrap().title, "Eins");
        assert_eq!(repo.chapter_for_page(id, 3).unwrap().unwrap().title, "Zwei");
        assert!(repo.chapter_for_page(id, 4).unwrap().is_none());

        assert_eq!(repo.get(id).unwrap().unwrap().chapter_count, 2);
        assert_eq!(repo.list().unwrap()[0].chapter_count, 2);

        repo.delete(id).unwrap();
        assert!(repo.chapters(id).unwrap().is_empty());
    }
}
