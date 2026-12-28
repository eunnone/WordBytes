-- Migration 0001: initial schema.
-- The migration runner creates and maintains schema_migrations itself.
-- Every statement is idempotent so a partially applied schema is recoverable.

-- Vocabulary.
CREATE TABLE IF NOT EXISTS terms (
    id               INTEGER PRIMARY KEY,
    text             TEXT NOT NULL,               -- display form as entered
    text_lc          TEXT NOT NULL,               -- NFC + Unicode lowercase; lookup key
    meaning          TEXT NOT NULL DEFAULT '',
    example_sentence TEXT NOT NULL DEFAULT '',
    frequency_rank   INTEGER,                     -- nullable; ties allowed
    status           INTEGER NOT NULL DEFAULT 0,  -- 0 unknown, 1 learning, 2 known, 3 ignored
    parent_id        INTEGER REFERENCES terms(id) ON DELETE SET NULL, -- reserved for lemma links
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_terms_text_lc ON terms(text_lc);
CREATE INDEX IF NOT EXISTS idx_terms_status ON terms(status);
CREATE INDEX IF NOT EXISTS idx_terms_frequency ON terms(frequency_rank)
    WHERE frequency_rank IS NOT NULL;

-- Open-ended extra fields (gender, plural, tags, notes, ...).
CREATE TABLE IF NOT EXISTS term_attributes (
    term_id  INTEGER NOT NULL REFERENCES terms(id) ON DELETE CASCADE,
    key      TEXT NOT NULL,
    value    TEXT NOT NULL,
    PRIMARY KEY (term_id, key)
);

-- Texts and their pre-split pages.
CREATE TABLE IF NOT EXISTS texts (
    id           INTEGER PRIMARY KEY,
    title        TEXT NOT NULL,
    source       TEXT NOT NULL DEFAULT 'paste',   -- paste | file
    created_at   TEXT NOT NULL,
    last_read_at TEXT,
    current_page INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS pages (
    id          INTEGER PRIMARY KEY,
    text_id     INTEGER NOT NULL REFERENCES texts(id) ON DELETE CASCADE,
    page_number INTEGER NOT NULL,
    content     TEXT NOT NULL,                    -- paragraphs separated by blank lines
    word_count  INTEGER NOT NULL,                 -- word-like tokens on the page
    read_at     TEXT,                             -- set when the page is marked read
    UNIQUE (text_id, page_number)
);
CREATE INDEX IF NOT EXISTS idx_pages_text ON pages(text_id, page_number);

-- App settings (default page size, etc.).
CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
