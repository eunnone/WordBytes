-- Semantic formatting sidecar for imported pages, plus the 'md' text source.
--
-- pages.formats holds a JSON payload ({runs, blocks}) of byte ranges and
-- block kinds (see src/text/format.rs); NULL means the page is plain text,
-- which keeps every pre-existing row valid and unchanged. The texts table is
-- rebuilt only to widen the source CHECK constraint with 'md' (the migration
-- runner disables foreign keys while rebuilding, as in 0026).

ALTER TABLE pages ADD COLUMN formats TEXT;

CREATE TABLE texts_new (
    id           INTEGER PRIMARY KEY,
    title        TEXT NOT NULL,
    source       TEXT NOT NULL DEFAULT 'paste' CHECK (source IN ('paste', 'epub', 'md')),
    created_at   TEXT NOT NULL,
    last_read_at TEXT,
    current_page INTEGER NOT NULL DEFAULT 1 CHECK (current_page >= 1)
) STRICT;

INSERT INTO texts_new (id, title, source, created_at, last_read_at, current_page)
SELECT id, title, source, created_at, last_read_at, current_page FROM texts;
DROP TABLE texts;
ALTER TABLE texts_new RENAME TO texts;
