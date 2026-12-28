-- Migration 0020: Lab SRS cards and review logs.
-- One card per base word family; context columns cache a sentence from a book
-- (or the shared example sentence) for cloze-style prompt cards.

CREATE TABLE IF NOT EXISTS review_cards (
    id                  INTEGER PRIMARY KEY,
    term_id             INTEGER NOT NULL UNIQUE REFERENCES terms(id) ON DELETE CASCADE,
    stability           REAL,
    stability_fast      REAL,
    difficulty          REAL,
    due_at              TEXT NOT NULL,
    last_review_at      TEXT,
    reps                INTEGER NOT NULL DEFAULT 0,
    lapses              INTEGER NOT NULL DEFAULT 0,
    suspended           INTEGER NOT NULL DEFAULT 0,
    context_surface     TEXT NOT NULL DEFAULT '',
    context_sentence    TEXT NOT NULL DEFAULT '',
    context_text_id     INTEGER REFERENCES texts(id) ON DELETE SET NULL,
    context_page_number INTEGER,
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_review_cards_due
    ON review_cards(suspended, due_at);

CREATE TABLE IF NOT EXISTS review_logs (
    id               INTEGER PRIMARY KEY,
    card_id          INTEGER NOT NULL REFERENCES review_cards(id) ON DELETE CASCADE,
    term_id          INTEGER NOT NULL,
    rating           INTEGER NOT NULL,
    reviewed_at      TEXT NOT NULL,
    elapsed_days     REAL NOT NULL,
    scheduled_days   REAL NOT NULL,
    stability_after  REAL NOT NULL,
    stability_fast_after REAL,
    difficulty_after REAL NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_review_logs_card
    ON review_logs(card_id, reviewed_at);
