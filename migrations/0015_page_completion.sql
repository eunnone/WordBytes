-- Evidence for implicit page completion: how long a page stayed visible
-- (accumulated by the reader heartbeat) and whether its bottom was seen.
-- A page counts as read once the dwell passes a word-count-scaled
-- threshold; the manual Page read button remains as an override.
ALTER TABLE pages ADD COLUMN seconds_viewed INTEGER NOT NULL DEFAULT 0;
ALTER TABLE pages ADD COLUMN bottom_reached INTEGER NOT NULL DEFAULT 0;
