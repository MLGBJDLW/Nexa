-- Only the settings UI can promote an owner-authored fact to a standing
-- preference. Keep memory management and removal on the existing records.
ALTER TABLE user_memories ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0 CHECK(pinned IN (0,1));
CREATE VIEW personal_note_files AS
SELECT id,CASE WHEN pinned=1 THEN 'preferences.md' ELSE 'memory.md' END AS path,
       updated_at AS touched FROM user_memories
WHERE source_project_id IS NULL AND valid_until IS NULL AND source='manual';

-- Preserve indexed, owner-scoped seeks. The scalar runs only for rows
-- that need a body, never for counts, cursors or existence checks.
CREATE VIEW readable_context_items AS
SELECT window_id,ordinal,role,has_images,
       nexa_read_history(window_id,CAST(ordinal AS TEXT),'history.content',content) AS content
FROM context_history_items;
