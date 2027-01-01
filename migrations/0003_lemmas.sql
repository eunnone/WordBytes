-- Migration 0003: one-level base-word/form families and a lazy lemma index.

ALTER TABLE terms ADD COLUMN parent_source TEXT; -- NULL | manual | auto
CREATE INDEX IF NOT EXISTS idx_terms_parent ON terms(parent_id);

CREATE TABLE IF NOT EXISTS lemma_index (
    surface_key   TEXT NOT NULL,
    lemma_key     TEXT NOT NULL,
    lemma_display TEXT NOT NULL,
    pos           TEXT,
    hits          INTEGER NOT NULL,
    built_at      TEXT NOT NULL,
    PRIMARY KEY (surface_key, lemma_key)
);
CREATE INDEX IF NOT EXISTS idx_lemma_index_lemma ON lemma_index(lemma_key);
