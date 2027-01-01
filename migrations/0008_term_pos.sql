-- Migration 0008: normalized part of speech on vocabulary rows.
-- The value is filled from the curated CSV `pos` attribute first and from the
-- spaCy lemma index as a fallback. It powers the Vocabulary column and filter.
ALTER TABLE terms ADD COLUMN pos TEXT;
CREATE INDEX IF NOT EXISTS idx_terms_pos ON terms(pos);
