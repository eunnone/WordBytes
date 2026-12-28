-- Migration 0007: entity labels from the per-text spaCy scan.
-- The lemma index already stores the dominant part of speech; this table
-- stores the dominant named-entity label (PER, LOC, ORG, MISC) per surface.
CREATE TABLE IF NOT EXISTS lemma_text_entities (
    text_id     INTEGER NOT NULL REFERENCES texts(id) ON DELETE CASCADE,
    surface_key TEXT NOT NULL,
    ent_type    TEXT NOT NULL,
    hits        INTEGER NOT NULL,
    PRIMARY KEY (text_id, surface_key, ent_type)
);
CREATE INDEX IF NOT EXISTS idx_lemma_text_entities_text
    ON lemma_text_entities(text_id);
CREATE INDEX IF NOT EXISTS idx_lemma_text_entities_surface
    ON lemma_text_entities(surface_key);
