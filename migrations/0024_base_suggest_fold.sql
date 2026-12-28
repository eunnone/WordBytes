-- Migration 0024: umlaut-tolerant base-word suggestion index.
-- Folds ä/ö/ü/ß and common typed variants (ae/oe/ue, ss for ß) so
-- autocomplete matches "uber" / "ueber" to "über" and "hauser" to "Häuser".
-- The expression must stay identical to SUGGEST_FOLD_EXPR in
-- src/repo/terms/lookup.rs so SQLite can use this expression index.

CREATE INDEX IF NOT EXISTS idx_terms_base_suggest_fold
ON terms (
    replace(replace(replace(replace(replace(replace(replace(lower(text_lc),
        'ä', 'a'), 'ö', 'o'), 'ü', 'u'), 'ß', 'ss'), 'ae', 'a'), 'oe', 'o'), 'ue', 'u')
)
WHERE parent_id IS NULL;
