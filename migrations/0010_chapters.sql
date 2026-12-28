-- Migration 0010: chapter metadata for imported books.
-- Pages remain the source of truth for reading; a chapter is a page range.

CREATE TABLE IF NOT EXISTS chapters (
    id             INTEGER PRIMARY KEY,
    text_id        INTEGER NOT NULL REFERENCES texts(id) ON DELETE CASCADE,
    chapter_number INTEGER NOT NULL,
    title          TEXT NOT NULL,
    start_page     INTEGER NOT NULL,
    end_page       INTEGER NOT NULL,
    UNIQUE (text_id, chapter_number)
);

CREATE INDEX IF NOT EXISTS idx_chapters_text
    ON chapters(text_id, chapter_number);
CREATE INDEX IF NOT EXISTS idx_chapters_page
    ON chapters(text_id, start_page, end_page);
