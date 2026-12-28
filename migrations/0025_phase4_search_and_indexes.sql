-- Migration 0025: phase 4 query performance.
--
-- 1. Drop indexes that duplicate UNIQUE constraints/primary-key prefixes or
--    are covered by another index.
-- 2. Add an FTS5 trigram index for vocabulary substring search. Short search
--    terms (under three characters) still use the LIKE fallback.
-- 3. Cache the "untouched unknown" cleanup count in vocabulary_stats. Triggers
--    mark it dirty on any term/attribute write; the count is recomputed lazily.

DROP INDEX IF EXISTS idx_pages_text;
DROP INDEX IF EXISTS idx_chapters_text;
DROP INDEX IF EXISTS idx_lemma_text_index_text;
DROP INDEX IF EXISTS idx_lemma_text_entities_text;
DROP INDEX IF EXISTS idx_terms_status;

CREATE VIRTUAL TABLE IF NOT EXISTS terms_fts USING fts5(
    text_lc,
    meaning,
    example_sentence,
    content='terms',
    content_rowid='id',
    tokenize='trigram'
);

CREATE TRIGGER IF NOT EXISTS terms_fts_ai AFTER INSERT ON terms BEGIN
    INSERT INTO terms_fts(rowid, text_lc, meaning, example_sentence)
    VALUES (new.id, new.text_lc, new.meaning, new.example_sentence);
END;

CREATE TRIGGER IF NOT EXISTS terms_fts_ad AFTER DELETE ON terms BEGIN
    INSERT INTO terms_fts(terms_fts, rowid, text_lc, meaning, example_sentence)
    VALUES ('delete', old.id, old.text_lc, old.meaning, old.example_sentence);
END;

CREATE TRIGGER IF NOT EXISTS terms_fts_au AFTER UPDATE OF text_lc, meaning, example_sentence ON terms BEGIN
    INSERT INTO terms_fts(terms_fts, rowid, text_lc, meaning, example_sentence)
    VALUES ('delete', old.id, old.text_lc, old.meaning, old.example_sentence);
    INSERT INTO terms_fts(rowid, text_lc, meaning, example_sentence)
    VALUES (new.id, new.text_lc, new.meaning, new.example_sentence);
END;

INSERT INTO terms_fts(terms_fts) VALUES('rebuild');

CREATE TABLE IF NOT EXISTS vocabulary_stats (
    id                 INTEGER PRIMARY KEY CHECK (id = 1),
    untouched_unknowns INTEGER NOT NULL DEFAULT 0,
    dirty              INTEGER NOT NULL DEFAULT 1
);

INSERT OR IGNORE INTO vocabulary_stats (id, untouched_unknowns, dirty)
VALUES (1, 0, 1);

CREATE TRIGGER IF NOT EXISTS vocabulary_stats_terms_ai AFTER INSERT ON terms
WHEN (SELECT dirty FROM vocabulary_stats WHERE id = 1) = 0 BEGIN
    UPDATE vocabulary_stats SET dirty = 1 WHERE id = 1;
END;

CREATE TRIGGER IF NOT EXISTS vocabulary_stats_terms_ad AFTER DELETE ON terms
WHEN (SELECT dirty FROM vocabulary_stats WHERE id = 1) = 0 BEGIN
    UPDATE vocabulary_stats SET dirty = 1 WHERE id = 1;
END;

CREATE TRIGGER IF NOT EXISTS vocabulary_stats_terms_au AFTER UPDATE ON terms
WHEN (SELECT dirty FROM vocabulary_stats WHERE id = 1) = 0 BEGIN
    UPDATE vocabulary_stats SET dirty = 1 WHERE id = 1;
END;

CREATE TRIGGER IF NOT EXISTS vocabulary_stats_attr_ai AFTER INSERT ON term_attributes
WHEN (SELECT dirty FROM vocabulary_stats WHERE id = 1) = 0 BEGIN
    UPDATE vocabulary_stats SET dirty = 1 WHERE id = 1;
END;

CREATE TRIGGER IF NOT EXISTS vocabulary_stats_attr_ad AFTER DELETE ON term_attributes
WHEN (SELECT dirty FROM vocabulary_stats WHERE id = 1) = 0 BEGIN
    UPDATE vocabulary_stats SET dirty = 1 WHERE id = 1;
END;

CREATE TRIGGER IF NOT EXISTS vocabulary_stats_attr_au AFTER UPDATE ON term_attributes
WHEN (SELECT dirty FROM vocabulary_stats WHERE id = 1) = 0 BEGIN
    UPDATE vocabulary_stats SET dirty = 1 WHERE id = 1;
END;
