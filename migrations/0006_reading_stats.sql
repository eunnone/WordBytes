-- Migration 0006: daily reading time and statistics indexes.
-- Active reading time is accumulated in small client heartbeats while the
-- reader page is visible. One row per UTC day keeps the stats page cheap.

CREATE TABLE IF NOT EXISTS reading_time_daily (
    day        TEXT PRIMARY KEY,          -- YYYY-MM-DD (UTC)
    seconds    INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);

-- Activity, streak, and growth queries filter on these columns.
CREATE INDEX IF NOT EXISTS idx_pages_read_at ON pages(read_at)
    WHERE read_at IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_terms_status_updated ON terms(status, updated_at);
CREATE INDEX IF NOT EXISTS idx_terms_known_base_rank ON terms(frequency_rank)
    WHERE status = 2 AND parent_id IS NULL;
