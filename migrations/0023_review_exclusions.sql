-- Migration 0023: explicit SRS opt-outs.
-- "Delete from SRS" removes a card without changing the vocabulary status.
-- The exclusion prevents auto-enrollment from recreating it until the user
-- explicitly adds the word to Review again.

CREATE TABLE IF NOT EXISTS review_exclusions (
    term_id    INTEGER PRIMARY KEY REFERENCES terms(id) ON DELETE CASCADE,
    excluded_at TEXT NOT NULL
);
