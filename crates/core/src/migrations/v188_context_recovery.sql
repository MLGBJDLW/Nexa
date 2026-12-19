-- In-place expansion is one-shot per archive. IDs of surviving messages and
-- their turns never change, even when the user retries the same restore.
ALTER TABLE conversation_checkpoints ADD COLUMN restored_at TEXT;
ALTER TABLE archived_messages ADD COLUMN original_message_id TEXT;

-- Hand-offs archive a prefix of canonical messages. Legacy windows without a
-- verifiable boundary retain the conservative invalidation policy.
ALTER TABLE context_history_windows ADD COLUMN source_boundary_sort_order INTEGER;
ALTER TABLE context_history_windows ADD COLUMN compaction_id TEXT;
UPDATE context_history_windows AS w
SET (source_boundary_sort_order, compaction_id) = (
    SELECT cc.source_boundary_sort_order, cc.id FROM context_compactions cc
    WHERE cc.id = 'history-handoff:' || w.id AND cc.conversation_id = w.conversation_id
);
-- Manual handoffs used an independently generated operation ID. Recover its
-- active window by the exact locator in the generated handoff header. Check
-- only the active row per chat, never a cross product of historical windows.
UPDATE context_history_windows AS w
SET (source_boundary_sort_order, compaction_id) = (
    SELECT cc.source_boundary_sort_order, cc.id FROM conversations c
    JOIN context_compactions cc ON cc.id=c.active_context_compaction_id
    WHERE c.id=w.conversation_id AND cc.conversation_id=c.id AND cc.status='completed'
      AND cc.summary LIKE '## Earlier conversation context (fresh history handoff)%'
      AND (instr(substr(cc.summary,1,384), 'Window ' || w.id || ' contains ')>0
           OR instr(substr(cc.summary,1,384), 'in window ' || w.id || ' before this checkpoint')>0)
) WHERE w.compaction_id IS NULL;
-- Older clients could leave an otherwise valid projection pointing into a
-- window already erased by a tail edit. Fall back to the canonical messages.
UPDATE context_compactions AS cc SET status='invalidated'
WHERE cc.id IN (SELECT active_context_compaction_id FROM conversations WHERE active_context_compaction_id IS NOT NULL)
  AND cc.status='completed' AND cc.summary LIKE '## Earlier conversation context (fresh history handoff)%'
  AND NOT EXISTS (SELECT 1 FROM context_history_windows w
                  WHERE w.conversation_id=cc.conversation_id AND w.compaction_id=cc.id);
UPDATE conversations SET active_context_compaction_id=NULL
WHERE active_context_compaction_id IS NOT NULL AND EXISTS
    (SELECT 1 FROM context_compactions WHERE id=active_context_compaction_id AND status='invalidated');
DROP TRIGGER invalidate_context_history_delete;
DROP TRIGGER invalidate_context_history_edit;
CREATE TRIGGER invalidate_context_history_delete AFTER DELETE ON messages
BEGIN
    DELETE FROM context_history_windows WHERE conversation_id=OLD.conversation_id
        AND (source_boundary_sort_order IS NULL OR source_boundary_sort_order >= OLD.sort_order);
END;
CREATE TRIGGER invalidate_context_history_edit
AFTER UPDATE OF content, role, tool_calls_json, tool_call_id ON messages
WHEN OLD.content IS NOT NEW.content OR OLD.role IS NOT NEW.role
  OR OLD.tool_calls_json IS NOT NEW.tool_calls_json OR OLD.tool_call_id IS NOT NEW.tool_call_id
BEGIN
    DELETE FROM context_history_windows WHERE conversation_id=OLD.conversation_id
        AND (source_boundary_sort_order IS NULL OR source_boundary_sort_order >= OLD.sort_order);
END;
-- Inspect the replay text only when the artifact actually changes.
CREATE TRIGGER invalidate_context_history_artifact AFTER UPDATE OF artifacts_json ON messages
WHEN CASE
    WHEN OLD.artifacts_json IS NEW.artifacts_json THEN 0
    WHEN NOT EXISTS (SELECT 1 FROM context_history_windows WHERE conversation_id=OLD.conversation_id
        AND (source_boundary_sort_order IS NULL OR source_boundary_sort_order >= OLD.sort_order)) THEN 0
    ELSE COALESCE(CASE WHEN json_valid(OLD.artifacts_json) THEN json_extract(OLD.artifacts_json,'$.llmContextContent') END, OLD.content)
      IS NOT COALESCE(CASE WHEN json_valid(NEW.artifacts_json) THEN json_extract(NEW.artifacts_json,'$.llmContextContent') END, NEW.content)
END
BEGIN
    DELETE FROM context_history_windows WHERE conversation_id=OLD.conversation_id
        AND (source_boundary_sort_order IS NULL OR source_boundary_sort_order >= OLD.sort_order);
END;
-- An active projection must never give a model a dead window locator.
CREATE TRIGGER detach_deleted_context_window AFTER DELETE ON context_history_windows
BEGIN
    UPDATE context_compactions SET status='invalidated'
    WHERE conversation_id=OLD.conversation_id AND status='completed'
      AND id=(SELECT active_context_compaction_id FROM conversations WHERE id=OLD.conversation_id)
      AND (id=OLD.compaction_id OR (OLD.compaction_id IS NULL AND instr(summary, OLD.id)>0));
    UPDATE conversations SET active_context_compaction_id=NULL
    WHERE id=OLD.conversation_id AND active_context_compaction_id IN
        (SELECT id FROM context_compactions WHERE id=active_context_compaction_id AND status='invalidated');
END;
