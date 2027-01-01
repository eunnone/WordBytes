-- Migration 0016: index for multi-word vocabulary lookup used by the reader.
-- Phrase entries are rows whose normalized key contains a space; the partial
-- expression index lets find_phrases avoid a full scan and sort.
CREATE INDEX IF NOT EXISTS idx_terms_phrases
    ON terms(length(text_lc) DESC)
    WHERE instr(text_lc, ' ') > 0;
