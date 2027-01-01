-- Migration 0002: cached word-status distribution per text.
-- A row exists only after the user calculates it; statuses are a snapshot
-- and can be refreshed from the library.

CREATE TABLE IF NOT EXISTS text_word_stats (
    text_id        INTEGER PRIMARY KEY REFERENCES texts(id) ON DELETE CASCADE,
    total_words    INTEGER NOT NULL,
    unique_words   INTEGER NOT NULL,
    unknown_count  INTEGER NOT NULL,
    learning_count INTEGER NOT NULL,
    known_count    INTEGER NOT NULL,
    ignored_count  INTEGER NOT NULL,
    calculated_at  TEXT NOT NULL
);
