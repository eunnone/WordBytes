-- Migration 0005: cached objective vocabulary difficulty per text.
-- Metrics are raw counts/ranks; the CEFR-style label is derived in Rust so
-- the cutoffs can change without recalculating every book.

CREATE TABLE IF NOT EXISTS text_difficulty (
    text_id                 INTEGER PRIMARY KEY REFERENCES texts(id) ON DELETE CASCADE,
    p90_rank                INTEGER,
    p95_rank                INTEGER,
    total_hits              INTEGER NOT NULL,
    ranked_hits             INTEGER NOT NULL,
    unlisted_hits           INTEGER NOT NULL,
    outside_top_5000_hits   INTEGER NOT NULL,
    calculated_at           TEXT NOT NULL
);
