-- Migration 0018: keep the part of speech in the lemma index keys.
--
-- The old primary keys collapsed everything that shared a lemma. Both
-- `Essen` (NOUN) and `essen` (VERB) lemmatize to `essen`, so only the
-- dominant tag and the combined hit count survived. With `pos` in the key
-- the index keeps one row per (surface, lemma, POS), and the reader can use
-- per-book hit counts as evidence for which sense a token is.

CREATE TABLE lemma_index_new (
    surface_key   TEXT NOT NULL,
    lemma_key     TEXT NOT NULL,
    lemma_display TEXT NOT NULL,
    pos           TEXT NOT NULL DEFAULT '',
    hits          INTEGER NOT NULL,
    built_at      TEXT NOT NULL,
    PRIMARY KEY (surface_key, lemma_key, pos)
);
INSERT INTO lemma_index_new (surface_key, lemma_key, lemma_display, pos, hits, built_at)
SELECT surface_key, lemma_key, lemma_display, COALESCE(pos, ''), hits, built_at
  FROM lemma_index;
DROP TABLE lemma_index;
ALTER TABLE lemma_index_new RENAME TO lemma_index;
CREATE INDEX IF NOT EXISTS idx_lemma_index_lemma ON lemma_index(lemma_key);

CREATE TABLE lemma_text_index_new (
    text_id       INTEGER NOT NULL REFERENCES texts(id) ON DELETE CASCADE,
    surface_key   TEXT NOT NULL,
    lemma_key     TEXT NOT NULL,
    lemma_display TEXT NOT NULL,
    pos           TEXT NOT NULL DEFAULT '',
    hits          INTEGER NOT NULL,
    built_at      TEXT NOT NULL,
    PRIMARY KEY (text_id, surface_key, lemma_key, pos)
);
INSERT INTO lemma_text_index_new
    (text_id, surface_key, lemma_key, lemma_display, pos, hits, built_at)
SELECT text_id, surface_key, lemma_key, lemma_display, COALESCE(pos, ''), hits, built_at
  FROM lemma_text_index;
DROP TABLE lemma_text_index;
ALTER TABLE lemma_text_index_new RENAME TO lemma_text_index;
CREATE INDEX IF NOT EXISTS idx_lemma_text_index_surface
    ON lemma_text_index(surface_key);
CREATE INDEX IF NOT EXISTS idx_lemma_text_index_text
    ON lemma_text_index(text_id);
CREATE INDEX IF NOT EXISTS idx_lemma_text_index_pair
    ON lemma_text_index(surface_key, lemma_key);
