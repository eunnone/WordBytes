-- Migration 0009: remember how many likely names were left out of the
-- stored Unknown count. The library status bar uses this for its tooltip.
ALTER TABLE text_word_stats ADD COLUMN likely_names_count INTEGER NOT NULL DEFAULT 0;

-- Existing snapshots were calculated before this change. Refresh them once on
-- the next start so the bars do not keep counting names as Unknown.
INSERT OR REPLACE INTO settings (key, value)
VALUES ('stats_likely_names_backfill', '1');
