-- Migration 0017: part of speech becomes part of a vocabulary row's identity.
--
-- German homographs such as `Essen` (noun) and `essen` (verb) share the same
-- normalized surface form but are different words with their own meaning,
-- status and frequency rank. Capitalization cannot tell them apart (every
-- sentence starts capitalized), so the part of speech is the discriminator.
--
-- Unknown POS is stored as the empty string, never NULL: SQLite treats NULL
-- values as distinct inside a unique index, which would allow unlimited
-- duplicates of the same unknown-POS word.
UPDATE terms SET pos = '' WHERE pos IS NULL;

CREATE UNIQUE INDEX IF NOT EXISTS idx_terms_text_lc_pos ON terms(text_lc, pos);
DROP INDEX IF EXISTS idx_terms_text_lc;

-- Defense in depth for writers that omit the column (restores, old code):
-- a NULL pos is normalized to '' immediately after the write. The unique
-- index then still rejects a second unknown-POS row for the same word.
CREATE TRIGGER IF NOT EXISTS trg_terms_pos_default_insert
AFTER INSERT ON terms
WHEN NEW.pos IS NULL
BEGIN
    UPDATE terms SET pos = '' WHERE id = NEW.id;
END;

CREATE TRIGGER IF NOT EXISTS trg_terms_pos_default_update
AFTER UPDATE OF pos ON terms
WHEN NEW.pos IS NULL
BEGIN
    UPDATE terms SET pos = '' WHERE id = NEW.id;
END;
