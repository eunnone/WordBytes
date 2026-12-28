-- Migration 0019: repair word-family chains and enforce the one-level invariant.
--
-- Older code and imports could create chains (a form whose parent was itself
-- a form), which broke family_root/family_ids and status propagation. Flatten
-- every chain leaf to its top-level root, detach cycles/self-links, then
-- enforce the invariant in SQLite so direct writers cannot reintroduce chains.

WITH RECURSIVE
    roots(id, root_id) AS (
        SELECT id, id FROM terms WHERE parent_id IS NULL
        UNION
        SELECT c.id, r.root_id
          FROM terms c
          JOIN roots r ON c.parent_id = r.id
         WHERE c.id <> r.root_id
    )
UPDATE terms
   SET parent_id = (SELECT root_id FROM roots WHERE roots.id = terms.id)
 WHERE parent_id IS NOT NULL
   AND EXISTS (
       SELECT 1 FROM terms p
        WHERE p.id = terms.parent_id
          AND p.parent_id IS NOT NULL
   )
   AND EXISTS (SELECT 1 FROM roots WHERE roots.id = terms.id);

-- Rows still pointing to a form are self-links or cycles unreachable from a
-- root: detach them rather than keeping an invalid family.
UPDATE terms
   SET parent_id = NULL,
       parent_source = NULL
 WHERE parent_id IS NOT NULL
   AND EXISTS (
       SELECT 1 FROM terms p
        WHERE p.id = terms.parent_id
          AND p.parent_id IS NOT NULL
   );

CREATE INDEX IF NOT EXISTS idx_terms_parent ON terms(parent_id);

CREATE TRIGGER IF NOT EXISTS trg_terms_parent_one_level_insert
BEFORE INSERT ON terms
WHEN NEW.parent_id IS NOT NULL AND (
    NEW.parent_id = NEW.id
    OR EXISTS (
        SELECT 1 FROM terms p
         WHERE p.id = NEW.parent_id
           AND p.parent_id IS NOT NULL
    )
)
BEGIN
    SELECT RAISE(ABORT, 'parent term is itself a form');
END;

CREATE TRIGGER IF NOT EXISTS trg_terms_parent_one_level_update
BEFORE UPDATE OF parent_id ON terms
WHEN NEW.parent_id IS NOT OLD.parent_id
 AND NEW.parent_id IS NOT NULL
 AND (
    NEW.parent_id = NEW.id
    OR EXISTS (
        SELECT 1 FROM terms p
         WHERE p.id = NEW.parent_id
           AND p.parent_id IS NOT NULL
    )
    OR EXISTS (
        SELECT 1 FROM terms c
         WHERE c.parent_id = OLD.id
    )
)
BEGIN
    SELECT RAISE(ABORT, 'word families are one level deep');
END;
