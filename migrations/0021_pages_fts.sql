-- Migration 0021: full-text index over page content.
-- Used to find candidate pages quickly for the Review "Show sentences" tool
-- and future library-wide content search. FTS5 is compiled into the bundled
-- SQLite build.

CREATE VIRTUAL TABLE IF NOT EXISTS pages_fts USING fts5(
    content,
    content='pages',
    content_rowid='id',
    tokenize='unicode61 remove_diacritics 2'
);

-- Backfill existing pages once during this migration.
INSERT INTO pages_fts(rowid, content)
SELECT id, content FROM pages;

CREATE TRIGGER IF NOT EXISTS pages_fts_ai AFTER INSERT ON pages BEGIN
    INSERT INTO pages_fts(rowid, content) VALUES (new.id, new.content);
END;

CREATE TRIGGER IF NOT EXISTS pages_fts_ad AFTER DELETE ON pages BEGIN
    INSERT INTO pages_fts(pages_fts, rowid, content)
    VALUES ('delete', old.id, old.content);
END;

CREATE TRIGGER IF NOT EXISTS pages_fts_au AFTER UPDATE ON pages BEGIN
    INSERT INTO pages_fts(pages_fts, rowid, content)
    VALUES ('delete', old.id, old.content);
    INSERT INTO pages_fts(rowid, content) VALUES (new.id, new.content);
END;
