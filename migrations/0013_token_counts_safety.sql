-- Safety net for databases whose schema_migrations already contain a
-- legacy version 11 that is not this project's token-counts migration
-- (observed in the wild: version 11 stamped, table absent, Analyze
-- returning 500 with "no such table: text_token_counts").
-- IF NOT EXISTS makes this a no-op on databases that migrated cleanly.
CREATE TABLE IF NOT EXISTS text_token_counts (
    text_id INTEGER NOT NULL REFERENCES texts(id) ON DELETE CASCADE,
    key     TEXT NOT NULL,
    display TEXT NOT NULL,
    hits    INTEGER NOT NULL,
    PRIMARY KEY (text_id, key)
);

CREATE INDEX IF NOT EXISTS idx_text_token_counts_text_hits
    ON text_token_counts(text_id, hits DESC);
