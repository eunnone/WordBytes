-- Migration 0022: covering index for cross-book token aggregation.
-- The Lab Study List groups text_token_counts by key and needs the total
-- hits, book count, and a display form; this index lets SQLite answer the
-- grouped query with one index scan instead of sorting all rows.

CREATE INDEX IF NOT EXISTS idx_text_token_counts_key_hits
    ON text_token_counts(key, hits DESC, display);
