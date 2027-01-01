-- Migration 0026: schema integrity, constraints, and cleanup.
--
-- Rebuilds application tables with STRICT typing and concrete CHECK
-- constraints, removes unused review context columns, adds the missing
-- review_terms foreign key, splits internal metadata from user settings,
-- fixes FTS update triggers to ignore heartbeat-only page updates, and
-- normalizes parent_source/pos data.
--
-- The migration runner disables foreign keys around all migrations and runs
-- PRAGMA foreign_key_check before committing, so the table rebuilds below
-- cannot trigger accidental cascades while preserving IDs and references.

-- Clean legacy data before table rebuilds.
UPDATE terms SET pos = '' WHERE pos IS NULL;
UPDATE terms SET parent_source = NULL WHERE parent_id IS NULL;
UPDATE reading_time_daily SET seconds = 0 WHERE seconds < 0;
DELETE FROM review_logs
 WHERE term_id NOT IN (SELECT id FROM terms)
    OR card_id NOT IN (SELECT id FROM review_cards);
DELETE FROM review_cards WHERE term_id NOT IN (SELECT id FROM terms);
DELETE FROM review_exclusions WHERE term_id NOT IN (SELECT id FROM terms);
DELETE FROM term_attributes WHERE term_id NOT IN (SELECT id FROM terms);

-- Drop FTS triggers and virtual tables before rebuilding their content tables.
DROP TRIGGER IF EXISTS pages_fts_ai;
DROP TRIGGER IF EXISTS pages_fts_ad;
DROP TRIGGER IF EXISTS pages_fts_au;
DROP TRIGGER IF EXISTS terms_fts_ai;
DROP TRIGGER IF EXISTS terms_fts_ad;
DROP TRIGGER IF EXISTS terms_fts_au;
DROP TABLE IF EXISTS pages_fts;
DROP TABLE IF EXISTS terms_fts;

-- Drop triggers attached to tables that are rebuilt or replaced.
DROP TRIGGER IF EXISTS vocabulary_stats_terms_ai;
DROP TRIGGER IF EXISTS vocabulary_stats_terms_ad;
DROP TRIGGER IF EXISTS vocabulary_stats_terms_au;
DROP TRIGGER IF EXISTS vocabulary_stats_attr_ai;
DROP TRIGGER IF EXISTS vocabulary_stats_attr_ad;
DROP TRIGGER IF EXISTS vocabulary_stats_attr_au;
DROP TRIGGER IF EXISTS trg_terms_pos_default_insert;
DROP TRIGGER IF EXISTS trg_terms_pos_default_update;
DROP TRIGGER IF EXISTS trg_terms_parent_one_level_insert;
DROP TRIGGER IF EXISTS trg_terms_parent_one_level_update;

-- 1. Vocabulary terms -------------------------------------------------------
CREATE TABLE terms_new (
    id               INTEGER PRIMARY KEY,
    text             TEXT NOT NULL,
    text_lc          TEXT NOT NULL,
    meaning          TEXT NOT NULL DEFAULT '',
    example_sentence TEXT NOT NULL DEFAULT '',
    frequency_rank   INTEGER CHECK (frequency_rank IS NULL OR frequency_rank > 0),
    status           INTEGER NOT NULL DEFAULT 0 CHECK (status IN (0, 1, 2, 3)),
    parent_id        INTEGER REFERENCES terms(id) ON DELETE SET NULL,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL,
    -- 'csv' is preserved for links created by legacy CSV imports.
    parent_source    TEXT CHECK (
                         parent_source IS NULL
                         OR parent_source IN ('manual', 'auto', 'csv')
                     ),
    pos              TEXT NOT NULL DEFAULT '' CHECK (pos = lower(pos))
) STRICT;

INSERT INTO terms_new
    (id, text, text_lc, meaning, example_sentence, frequency_rank, status,
     parent_id, created_at, updated_at, parent_source, pos)
SELECT id, text, text_lc, meaning, example_sentence, frequency_rank, status,
       parent_id, created_at, updated_at,
       CASE WHEN parent_id IS NULL THEN NULL ELSE parent_source END,
       COALESCE(pos, '')
  FROM terms;
DROP TABLE terms;
ALTER TABLE terms_new RENAME TO terms;

CREATE UNIQUE INDEX idx_terms_text_lc_pos ON terms(text_lc, pos);
CREATE INDEX idx_terms_frequency ON terms(frequency_rank)
    WHERE frequency_rank IS NOT NULL;
CREATE INDEX idx_terms_parent ON terms(parent_id);
CREATE INDEX idx_terms_status_updated ON terms(status, updated_at);
CREATE INDEX idx_terms_known_base_rank ON terms(frequency_rank)
    WHERE status = 2 AND parent_id IS NULL;
CREATE INDEX idx_terms_pos ON terms(pos);
CREATE INDEX idx_terms_updated_at ON terms(updated_at DESC, id DESC);
CREATE INDEX idx_terms_phrases ON terms(length(text_lc) DESC)
    WHERE instr(text_lc, ' ') > 0;
CREATE INDEX idx_terms_base_suggest_fold
ON terms (
    replace(replace(replace(replace(replace(replace(replace(lower(text_lc),
        'ä', 'a'), 'ö', 'o'), 'ü', 'u'), 'ß', 'ss'), 'ae', 'a'), 'oe', 'o'), 'ue', 'u')
)
WHERE parent_id IS NULL;

-- 2. Term attributes --------------------------------------------------------
CREATE TABLE term_attributes_new (
    term_id INTEGER NOT NULL REFERENCES terms(id) ON DELETE CASCADE,
    key     TEXT NOT NULL CHECK (length(trim(key)) > 0),
    value   TEXT NOT NULL,
    PRIMARY KEY (term_id, key)
) STRICT;

INSERT INTO term_attributes_new (term_id, key, value)
SELECT term_id, key, value FROM term_attributes;
DROP TABLE term_attributes;
ALTER TABLE term_attributes_new RENAME TO term_attributes;
CREATE INDEX idx_term_attributes_key ON term_attributes(key, term_id);

-- 3. Texts, pages, chapters --------------------------------------------------
CREATE TABLE texts_new (
    id           INTEGER PRIMARY KEY,
    title        TEXT NOT NULL,
    source       TEXT NOT NULL DEFAULT 'paste' CHECK (source IN ('paste', 'epub')),
    created_at   TEXT NOT NULL,
    last_read_at TEXT,
    current_page INTEGER NOT NULL DEFAULT 1 CHECK (current_page >= 1)
) STRICT;

INSERT INTO texts_new (id, title, source, created_at, last_read_at, current_page)
SELECT id, title, source, created_at, last_read_at, current_page FROM texts;
DROP TABLE texts;
ALTER TABLE texts_new RENAME TO texts;

CREATE TABLE pages_new (
    id             INTEGER PRIMARY KEY,
    text_id        INTEGER NOT NULL REFERENCES texts(id) ON DELETE CASCADE,
    page_number    INTEGER NOT NULL CHECK (page_number >= 1),
    content        TEXT NOT NULL,
    word_count     INTEGER NOT NULL CHECK (word_count >= 0),
    read_at        TEXT,
    seconds_viewed INTEGER NOT NULL DEFAULT 0 CHECK (seconds_viewed >= 0),
    bottom_reached INTEGER NOT NULL DEFAULT 0 CHECK (bottom_reached IN (0, 1)),
    UNIQUE (text_id, page_number)
) STRICT;

INSERT INTO pages_new
    (id, text_id, page_number, content, word_count, read_at,
     seconds_viewed, bottom_reached)
SELECT id, text_id, page_number, content, word_count, read_at,
       seconds_viewed, bottom_reached
  FROM pages;
DROP TABLE pages;
ALTER TABLE pages_new RENAME TO pages;
CREATE INDEX idx_pages_read_at ON pages(read_at)
    WHERE read_at IS NOT NULL;

CREATE TABLE chapters_new (
    id             INTEGER PRIMARY KEY,
    text_id        INTEGER NOT NULL REFERENCES texts(id) ON DELETE CASCADE,
    chapter_number INTEGER NOT NULL CHECK (chapter_number >= 1),
    title          TEXT NOT NULL,
    start_page     INTEGER NOT NULL CHECK (start_page >= 1),
    end_page       INTEGER NOT NULL CHECK (end_page >= start_page),
    UNIQUE (text_id, chapter_number)
) STRICT;

INSERT INTO chapters_new
    (id, text_id, chapter_number, title, start_page, end_page)
SELECT id, text_id, chapter_number, title, start_page, end_page FROM chapters;
DROP TABLE chapters;
ALTER TABLE chapters_new RENAME TO chapters;
CREATE INDEX idx_chapters_page ON chapters(text_id, start_page, end_page);

-- 4. Settings and internal metadata -----------------------------------------
CREATE TABLE app_meta_new (
    key   TEXT PRIMARY KEY CHECK (length(key) > 0),
    value TEXT NOT NULL
) STRICT;

INSERT INTO app_meta_new (key, value)
SELECT key, value
  FROM settings
 WHERE key IN ('pos_sync_stamp', 'stats_likely_names_backfill');

CREATE TABLE settings_new (
    key   TEXT PRIMARY KEY CHECK (length(key) > 0),
    value TEXT NOT NULL
) STRICT;

INSERT INTO settings_new (key, value)
SELECT key, value
  FROM settings
 WHERE key NOT IN ('pos_sync_stamp', 'stats_likely_names_backfill');
DROP TABLE settings;
ALTER TABLE settings_new RENAME TO settings;
DROP TABLE IF EXISTS app_meta;
ALTER TABLE app_meta_new RENAME TO app_meta;

-- 5. Cached text statistics and token counts --------------------------------
CREATE TABLE text_word_stats_new (
    text_id             INTEGER PRIMARY KEY REFERENCES texts(id) ON DELETE CASCADE,
    total_words         INTEGER NOT NULL CHECK (total_words >= 0),
    unique_words        INTEGER NOT NULL CHECK (unique_words >= 0),
    unknown_count       INTEGER NOT NULL CHECK (unknown_count >= 0),
    learning_count      INTEGER NOT NULL CHECK (learning_count >= 0),
    known_count         INTEGER NOT NULL CHECK (known_count >= 0),
    ignored_count       INTEGER NOT NULL CHECK (ignored_count >= 0),
    likely_names_count  INTEGER NOT NULL DEFAULT 0 CHECK (likely_names_count >= 0),
    calculated_at       TEXT NOT NULL
) STRICT;

INSERT INTO text_word_stats_new
    (text_id, total_words, unique_words, unknown_count, learning_count,
     known_count, ignored_count, likely_names_count, calculated_at)
SELECT text_id, total_words, unique_words, unknown_count, learning_count,
       known_count, ignored_count, likely_names_count, calculated_at
  FROM text_word_stats;
DROP TABLE text_word_stats;
ALTER TABLE text_word_stats_new RENAME TO text_word_stats;

CREATE TABLE text_difficulty_new (
    text_id               INTEGER PRIMARY KEY REFERENCES texts(id) ON DELETE CASCADE,
    p90_rank              INTEGER CHECK (p90_rank IS NULL OR p90_rank >= 0),
    p95_rank              INTEGER CHECK (p95_rank IS NULL OR p95_rank >= 0),
    total_hits            INTEGER NOT NULL CHECK (total_hits >= 0),
    ranked_hits           INTEGER NOT NULL CHECK (ranked_hits >= 0),
    unlisted_hits         INTEGER NOT NULL CHECK (unlisted_hits >= 0),
    outside_top_5000_hits INTEGER NOT NULL CHECK (outside_top_5000_hits >= 0),
    calculated_at         TEXT NOT NULL
) STRICT;

INSERT INTO text_difficulty_new
    (text_id, p90_rank, p95_rank, total_hits, ranked_hits, unlisted_hits,
     outside_top_5000_hits, calculated_at)
SELECT text_id, p90_rank, p95_rank, total_hits, ranked_hits, unlisted_hits,
       outside_top_5000_hits, calculated_at
  FROM text_difficulty;
DROP TABLE text_difficulty;
ALTER TABLE text_difficulty_new RENAME TO text_difficulty;

CREATE TABLE text_token_counts_new (
    text_id INTEGER NOT NULL REFERENCES texts(id) ON DELETE CASCADE,
    key     TEXT NOT NULL,
    display TEXT NOT NULL,
    hits    INTEGER NOT NULL CHECK (hits > 0),
    PRIMARY KEY (text_id, key)
) STRICT;

INSERT INTO text_token_counts_new (text_id, key, display, hits)
SELECT text_id, key, display, hits FROM text_token_counts;
DROP TABLE text_token_counts;
ALTER TABLE text_token_counts_new RENAME TO text_token_counts;
CREATE INDEX idx_text_token_counts_text_hits
    ON text_token_counts(text_id, hits DESC);
CREATE INDEX idx_text_token_counts_key_hits
    ON text_token_counts(key, hits DESC, display);

-- 6. Lemma index tables ------------------------------------------------------
CREATE TABLE lemma_index_new (
    surface_key   TEXT NOT NULL,
    lemma_key     TEXT NOT NULL,
    lemma_display TEXT NOT NULL,
    pos           TEXT NOT NULL DEFAULT '',
    hits          INTEGER NOT NULL CHECK (hits > 0),
    built_at      TEXT NOT NULL,
    PRIMARY KEY (surface_key, lemma_key, pos)
) STRICT;

INSERT INTO lemma_index_new
    (surface_key, lemma_key, lemma_display, pos, hits, built_at)
SELECT surface_key, lemma_key, lemma_display, COALESCE(pos, ''), hits, built_at
  FROM lemma_index;
DROP TABLE lemma_index;
ALTER TABLE lemma_index_new RENAME TO lemma_index;
CREATE INDEX idx_lemma_index_lemma ON lemma_index(lemma_key);

CREATE TABLE lemma_text_index_new (
    text_id       INTEGER NOT NULL REFERENCES texts(id) ON DELETE CASCADE,
    surface_key   TEXT NOT NULL,
    lemma_key     TEXT NOT NULL,
    lemma_display TEXT NOT NULL,
    pos           TEXT NOT NULL DEFAULT '',
    hits          INTEGER NOT NULL CHECK (hits > 0),
    built_at      TEXT NOT NULL,
    PRIMARY KEY (text_id, surface_key, lemma_key, pos)
) STRICT;

INSERT INTO lemma_text_index_new
    (text_id, surface_key, lemma_key, lemma_display, pos, hits, built_at)
SELECT text_id, surface_key, lemma_key, lemma_display, COALESCE(pos, ''), hits, built_at
  FROM lemma_text_index;
DROP TABLE lemma_text_index;
ALTER TABLE lemma_text_index_new RENAME TO lemma_text_index;
CREATE INDEX idx_lemma_text_index_pair
    ON lemma_text_index(surface_key, lemma_key);

CREATE TABLE lemma_text_entities_new (
    text_id     INTEGER NOT NULL REFERENCES texts(id) ON DELETE CASCADE,
    surface_key TEXT NOT NULL,
    ent_type    TEXT NOT NULL,
    hits        INTEGER NOT NULL CHECK (hits > 0),
    PRIMARY KEY (text_id, surface_key, ent_type)
) STRICT;

INSERT INTO lemma_text_entities_new (text_id, surface_key, ent_type, hits)
SELECT text_id, surface_key, ent_type, hits FROM lemma_text_entities;
DROP TABLE lemma_text_entities;
ALTER TABLE lemma_text_entities_new RENAME TO lemma_text_entities;
CREATE INDEX idx_lemma_text_entities_surface
    ON lemma_text_entities(surface_key);

CREATE TABLE lemma_text_scans_new (
    text_id     INTEGER PRIMARY KEY REFERENCES texts(id) ON DELETE CASCADE,
    fingerprint TEXT NOT NULL,
    model       TEXT NOT NULL,
    scanned_at  TEXT NOT NULL
) STRICT;

INSERT INTO lemma_text_scans_new (text_id, fingerprint, model, scanned_at)
SELECT text_id, fingerprint, model, scanned_at FROM lemma_text_scans;
DROP TABLE lemma_text_scans;
ALTER TABLE lemma_text_scans_new RENAME TO lemma_text_scans;

-- 7. Reading, history, and review tables ------------------------------------
CREATE TABLE reading_time_daily_new (
    day        TEXT PRIMARY KEY CHECK (
                   length(day) = 10
                   AND day GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'
               ),
    seconds    INTEGER NOT NULL DEFAULT 0 CHECK (seconds >= 0),
    updated_at TEXT NOT NULL
) STRICT;

INSERT INTO reading_time_daily_new (day, seconds, updated_at)
SELECT day, seconds, updated_at FROM reading_time_daily;
DROP TABLE reading_time_daily;
ALTER TABLE reading_time_daily_new RENAME TO reading_time_daily;

CREATE TABLE status_history_new (
    id         INTEGER PRIMARY KEY,
    action     TEXT NOT NULL,
    created_at TEXT NOT NULL,
    payload    TEXT NOT NULL
) STRICT;

INSERT INTO status_history_new (id, action, created_at, payload)
SELECT id, action, created_at, payload FROM status_history;
DROP TABLE status_history;
ALTER TABLE status_history_new RENAME TO status_history;

CREATE TABLE review_cards_new (
    id              INTEGER PRIMARY KEY,
    term_id         INTEGER NOT NULL UNIQUE REFERENCES terms(id) ON DELETE CASCADE,
    stability       REAL CHECK (stability IS NULL OR stability >= 0),
    stability_fast  REAL CHECK (stability_fast IS NULL OR stability_fast >= 0),
    difficulty      REAL CHECK (difficulty IS NULL OR difficulty >= 0),
    due_at          TEXT NOT NULL,
    last_review_at  TEXT,
    reps            INTEGER NOT NULL DEFAULT 0 CHECK (reps >= 0),
    lapses          INTEGER NOT NULL DEFAULT 0 CHECK (lapses >= 0),
    suspended       INTEGER NOT NULL DEFAULT 0 CHECK (suspended IN (0, 1)),
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
) STRICT;

INSERT INTO review_cards_new
    (id, term_id, stability, stability_fast, difficulty, due_at,
     last_review_at, reps, lapses, suspended, created_at, updated_at)
SELECT id, term_id, stability, stability_fast, difficulty, due_at,
       last_review_at, reps, lapses, suspended, created_at, updated_at
  FROM review_cards;
DROP TABLE review_cards;
ALTER TABLE review_cards_new RENAME TO review_cards;
CREATE INDEX idx_review_cards_due ON review_cards(suspended, due_at);

CREATE TABLE review_logs_new (
    id                   INTEGER PRIMARY KEY,
    card_id              INTEGER NOT NULL REFERENCES review_cards(id) ON DELETE CASCADE,
    term_id              INTEGER NOT NULL REFERENCES terms(id) ON DELETE CASCADE,
    rating               INTEGER NOT NULL CHECK (rating IN (1, 2, 3, 4)),
    reviewed_at          TEXT NOT NULL,
    elapsed_days         REAL NOT NULL CHECK (elapsed_days >= 0),
    scheduled_days       REAL NOT NULL CHECK (scheduled_days >= 0),
    stability_after      REAL NOT NULL CHECK (stability_after >= 0),
    stability_fast_after REAL CHECK (stability_fast_after IS NULL OR stability_fast_after >= 0),
    difficulty_after     REAL NOT NULL CHECK (difficulty_after >= 0)
) STRICT;

INSERT INTO review_logs_new
    (id, card_id, term_id, rating, reviewed_at, elapsed_days, scheduled_days,
     stability_after, stability_fast_after, difficulty_after)
SELECT id, card_id, term_id, rating, reviewed_at, elapsed_days, scheduled_days,
       stability_after, stability_fast_after, difficulty_after
  FROM review_logs;
DROP TABLE review_logs;
ALTER TABLE review_logs_new RENAME TO review_logs;
CREATE INDEX idx_review_logs_card ON review_logs(card_id, reviewed_at);

CREATE TABLE review_exclusions_new (
    term_id     INTEGER PRIMARY KEY REFERENCES terms(id) ON DELETE CASCADE,
    excluded_at TEXT NOT NULL
) STRICT;

INSERT INTO review_exclusions_new (term_id, excluded_at)
SELECT term_id, excluded_at FROM review_exclusions;
DROP TABLE review_exclusions;
ALTER TABLE review_exclusions_new RENAME TO review_exclusions;

CREATE TABLE vocabulary_stats_new (
    id                 INTEGER PRIMARY KEY CHECK (id = 1),
    untouched_unknowns INTEGER NOT NULL DEFAULT 0 CHECK (untouched_unknowns >= 0),
    dirty              INTEGER NOT NULL DEFAULT 1 CHECK (dirty IN (0, 1))
) STRICT;

INSERT INTO vocabulary_stats_new (id, untouched_unknowns, dirty)
SELECT id, untouched_unknowns, dirty FROM vocabulary_stats;
DROP TABLE vocabulary_stats;
ALTER TABLE vocabulary_stats_new RENAME TO vocabulary_stats;

-- 8. Recreate triggers -------------------------------------------------------
CREATE TRIGGER trg_terms_parent_one_level_insert
BEFORE INSERT ON terms
WHEN NEW.parent_id IS NOT NULL AND (
    NEW.parent_id = NEW.id
    OR EXISTS (
        SELECT 1 FROM terms p
         WHERE p.id = NEW.parent_id
           AND p.parent_id IS NOT NULL
    )
)
BEGIN
    SELECT RAISE(ABORT, 'parent term is itself a form');
END;

CREATE TRIGGER trg_terms_parent_one_level_update
BEFORE UPDATE OF parent_id ON terms
WHEN NEW.parent_id IS NOT OLD.parent_id
 AND NEW.parent_id IS NOT NULL
 AND (
    NEW.parent_id = NEW.id
    OR EXISTS (
        SELECT 1 FROM terms p
         WHERE p.id = NEW.parent_id
           AND p.parent_id IS NOT NULL
    )
    OR EXISTS (
        SELECT 1 FROM terms c
         WHERE c.parent_id = OLD.id
    )
)
BEGIN
    SELECT RAISE(ABORT, 'word families are one level deep');
END;

CREATE TRIGGER trg_terms_parent_source_insert
AFTER INSERT ON terms
WHEN NEW.parent_id IS NULL AND NEW.parent_source IS NOT NULL
BEGIN
    UPDATE terms SET parent_source = NULL WHERE id = NEW.id;
END;

CREATE TRIGGER trg_terms_parent_source_update
AFTER UPDATE OF parent_id ON terms
WHEN NEW.parent_id IS NULL AND NEW.parent_source IS NOT NULL
BEGIN
    UPDATE terms SET parent_source = NULL WHERE id = NEW.id;
END;

CREATE TRIGGER vocabulary_stats_terms_ai AFTER INSERT ON terms
WHEN (SELECT dirty FROM vocabulary_stats WHERE id = 1) = 0 BEGIN
    UPDATE vocabulary_stats SET dirty = 1 WHERE id = 1;
END;

CREATE TRIGGER vocabulary_stats_terms_ad AFTER DELETE ON terms
WHEN (SELECT dirty FROM vocabulary_stats WHERE id = 1) = 0 BEGIN
    UPDATE vocabulary_stats SET dirty = 1 WHERE id = 1;
END;

CREATE TRIGGER vocabulary_stats_terms_au AFTER UPDATE ON terms
WHEN (SELECT dirty FROM vocabulary_stats WHERE id = 1) = 0 BEGIN
    UPDATE vocabulary_stats SET dirty = 1 WHERE id = 1;
END;

CREATE TRIGGER vocabulary_stats_attr_ai AFTER INSERT ON term_attributes
WHEN (SELECT dirty FROM vocabulary_stats WHERE id = 1) = 0 BEGIN
    UPDATE vocabulary_stats SET dirty = 1 WHERE id = 1;
END;

CREATE TRIGGER vocabulary_stats_attr_ad AFTER DELETE ON term_attributes
WHEN (SELECT dirty FROM vocabulary_stats WHERE id = 1) = 0 BEGIN
    UPDATE vocabulary_stats SET dirty = 1 WHERE id = 1;
END;

CREATE TRIGGER vocabulary_stats_attr_au AFTER UPDATE ON term_attributes
WHEN (SELECT dirty FROM vocabulary_stats WHERE id = 1) = 0 BEGIN
    UPDATE vocabulary_stats SET dirty = 1 WHERE id = 1;
END;

-- 9. Rebuild FTS tables and triggers ---------------------------------------
CREATE VIRTUAL TABLE terms_fts USING fts5(
    text_lc,
    meaning,
    example_sentence,
    content='terms',
    content_rowid='id',
    tokenize='trigram'
);
INSERT INTO terms_fts(terms_fts) VALUES('rebuild');

CREATE TRIGGER terms_fts_ai AFTER INSERT ON terms BEGIN
    INSERT INTO terms_fts(rowid, text_lc, meaning, example_sentence)
    VALUES (new.id, new.text_lc, new.meaning, new.example_sentence);
END;

CREATE TRIGGER terms_fts_ad AFTER DELETE ON terms BEGIN
    INSERT INTO terms_fts(terms_fts, rowid, text_lc, meaning, example_sentence)
    VALUES ('delete', old.id, old.text_lc, old.meaning, old.example_sentence);
END;

CREATE TRIGGER terms_fts_au
AFTER UPDATE OF text_lc, meaning, example_sentence ON terms
WHEN OLD.text_lc IS NOT NEW.text_lc
  OR OLD.meaning IS NOT NEW.meaning
  OR OLD.example_sentence IS NOT NEW.example_sentence
BEGIN
    INSERT INTO terms_fts(terms_fts, rowid, text_lc, meaning, example_sentence)
    VALUES ('delete', old.id, old.text_lc, old.meaning, old.example_sentence);
    INSERT INTO terms_fts(rowid, text_lc, meaning, example_sentence)
    VALUES (new.id, new.text_lc, new.meaning, new.example_sentence);
END;

CREATE VIRTUAL TABLE pages_fts USING fts5(
    content,
    content='pages',
    content_rowid='id',
    tokenize='unicode61 remove_diacritics 2'
);
INSERT INTO pages_fts(pages_fts) VALUES('rebuild');

CREATE TRIGGER pages_fts_ai AFTER INSERT ON pages BEGIN
    INSERT INTO pages_fts(rowid, content) VALUES (new.id, new.content);
END;

CREATE TRIGGER pages_fts_ad AFTER DELETE ON pages BEGIN
    INSERT INTO pages_fts(pages_fts, rowid, content)
    VALUES ('delete', old.id, old.content);
END;

CREATE TRIGGER pages_fts_au
AFTER UPDATE OF content ON pages
WHEN OLD.content IS NOT NEW.content
BEGIN
    INSERT INTO pages_fts(pages_fts, rowid, content)
    VALUES ('delete', old.id, old.content);
    INSERT INTO pages_fts(rowid, content) VALUES (new.id, new.content);
END;

UPDATE vocabulary_stats SET dirty = 1 WHERE id = 1;
