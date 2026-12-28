CREATE TABLE IF NOT EXISTS text_token_counts (
    text_id INTEGER NOT NULL REFERENCES texts(id) ON DELETE CASCADE,
    key     TEXT NOT NULL,
    display TEXT NOT NULL,
    hits    INTEGER NOT NULL,
    PRIMARY KEY (text_id, key)
);

CREATE INDEX IF NOT EXISTS idx_text_token_counts_text_hits
    ON text_token_counts(text_id, hits DESC);
