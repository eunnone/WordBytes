-- Frequency ranks belong to base words only. Forms inherit their base
-- word's rank for display, so clear any rank a form still carries from
-- the time it was imported or created as a standalone entry.
UPDATE terms SET frequency_rank = NULL WHERE parent_id IS NOT NULL;
