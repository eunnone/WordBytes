-- Migration 0004: per-text lemma index for incremental scans.

-- Per-book lemma counts. Rebuilding one book only replaces that book's rows.
CREATE TABLE IF NOT EXISTS lemma_text_index (
    text_id       INTEGER NOT NULL REFERENCES texts(id) ON DELETE CASCADE,
    surface_key   TEXT NOT NULL,
    lemma_key     TEXT NOT NULL,
    lemma_display TEXT NOT NULL,
    pos           TEXT,
    hits          INTEGER NOT NULL,
    built_at      TEXT NOT NULL,
    PRIMARY KEY (text_id, surface_key, lemma_key)
);
CREATE INDEX IF NOT EXISTS idx_lemma_text_index_surface
    ON lemma_text_index(surface_key);
CREATE INDEX IF NOT EXISTS idx_lemma_text_index_text
    ON lemma_text_index(text_id);
CREATE INDEX IF NOT EXISTS idx_lemma_text_index_pair
    ON lemma_text_index(surface_key, lemma_key);

-- Which books are already indexed, and with which model/content fingerprint.
CREATE TABLE IF NOT EXISTS lemma_text_scans (
    text_id     INTEGER PRIMARY KEY REFERENCES texts(id) ON DELETE CASCADE,
    fingerprint TEXT NOT NULL,
    model       TEXT NOT NULL,
    scanned_at  TEXT NOT NULL
);
