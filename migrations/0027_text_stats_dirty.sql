-- Migration 0027: dirty generations for automatic library status-bar and
-- difficulty snapshots. A nonzero generation marks a text for recalculation;
-- compare-and-clear updates use the generation to avoid lost updates.

CREATE TABLE IF NOT EXISTS text_stats_dirty (
    text_id              INTEGER PRIMARY KEY REFERENCES texts(id) ON DELETE CASCADE,
    stats_dirty_gen      INTEGER NOT NULL DEFAULT 0 CHECK (stats_dirty_gen >= 0),
    difficulty_dirty_gen INTEGER NOT NULL DEFAULT 0 CHECK (difficulty_dirty_gen >= 0)
) STRICT;

-- Existing texts are refreshed once on the next Library visit after upgrade.
INSERT OR IGNORE INTO text_stats_dirty (text_id, stats_dirty_gen, difficulty_dirty_gen)
SELECT id, 1, 1 FROM texts;
