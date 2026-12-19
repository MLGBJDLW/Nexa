-- Reuse the existing FTS table and tokenizer, including the Han bigram lane.
DROP TRIGGER IF EXISTS agent_procedural_memories_fts_ai;
DROP TRIGGER IF EXISTS agent_procedural_memories_fts_au;
DELETE FROM fts_agent_procedural_memories;
INSERT INTO fts_agent_procedural_memories(title,content,tags,memory_id)
    SELECT nexa_lexical_v1(title),nexa_lexical_v1(content),nexa_lexical_v1(tags_json),id
    FROM agent_procedural_memories;
CREATE TRIGGER agent_procedural_memories_fts_ai AFTER INSERT ON agent_procedural_memories
BEGIN
    DELETE FROM fts_agent_procedural_memories WHERE memory_id=NEW.id;
    INSERT INTO fts_agent_procedural_memories(title,content,tags,memory_id)
        SELECT nexa_lexical_v1(title),nexa_lexical_v1(content),nexa_lexical_v1(tags_json),id
        FROM agent_procedural_memories WHERE id=NEW.id;
END;
CREATE TRIGGER agent_procedural_memories_fts_au AFTER UPDATE OF title, content, tags_json ON agent_procedural_memories
BEGIN
    DELETE FROM fts_agent_procedural_memories WHERE memory_id=NEW.id;
    INSERT INTO fts_agent_procedural_memories(title,content,tags,memory_id)
        SELECT nexa_lexical_v1(title),nexa_lexical_v1(content),nexa_lexical_v1(tags_json),id
        FROM agent_procedural_memories WHERE id=NEW.id;
END;

-- Keep a durable source for tool-authored notes. An explicitly edited note
-- becomes independent. Never guess the origin of a legacy manual note.
ALTER TABLE agent_procedural_memories ADD COLUMN origin_message_id TEXT REFERENCES messages(id) ON DELETE CASCADE;
ALTER TABLE project_memories ADD COLUMN origin_message_id TEXT REFERENCES messages(id) ON DELETE CASCADE;
CREATE INDEX idx_procedure_origin ON agent_procedural_memories(origin_message_id);
CREATE INDEX idx_project_memory_origin ON project_memories(origin_message_id);
CREATE TRIGGER preserve_reviewed_project_memory AFTER UPDATE OF content,title,kind ON project_memories
WHEN OLD.origin_message_id IS NOT NULL AND
     (NEW.content IS NOT OLD.content OR NEW.title IS NOT OLD.title OR NEW.kind IS NOT OLD.kind)
BEGIN
    UPDATE project_memories SET origin_message_id=NULL WHERE id=NEW.id;
END;
CREATE TRIGGER forget_replaced_memory_source AFTER UPDATE OF content, role, conversation_id ON messages
WHEN NEW.content IS NOT OLD.content OR NEW.role IS NOT OLD.role OR NEW.conversation_id IS NOT OLD.conversation_id
BEGIN
    DELETE FROM agent_procedural_memories WHERE origin_message_id=OLD.id;
    DELETE FROM project_memories WHERE origin_message_id=OLD.id;
END;

UPDATE memory_injection_events SET query='' WHERE query<>'';
DELETE FROM memory_injection_events WHERE conversation_id IS NULL OR turn_id IS NULL
    OR NOT EXISTS (SELECT 1 FROM agent_procedural_memories p WHERE p.id=memory_id);
CREATE TRIGGER forget_procedure_receipts AFTER DELETE ON agent_procedural_memories
BEGIN
    DELETE FROM memory_injection_events WHERE memory_id=OLD.id;
END;
CREATE TRIGGER forget_turn_receipts BEFORE DELETE ON conversation_turns
BEGIN
    DELETE FROM memory_injection_events WHERE turn_id=OLD.id;
    DELETE FROM conversation_episodes WHERE conversation_id=OLD.conversation_id AND turn_id=OLD.id;
    DELETE FROM project_workspace_items WHERE conversation_id=OLD.conversation_id AND turn_id=OLD.id AND review_state<>'accepted';
    DELETE FROM project_events WHERE conversation_id=OLD.conversation_id AND turn_id=OLD.id AND review_state<>'accepted';
END;

-- Invalidate only positive classifications. Negative rows remain negative.
UPDATE messages SET dream_memory_kind=NULL WHERE role='user' AND dream_memory_kind<>'';
CREATE INDEX idx_dream_source_message ON dream_artifacts(json_extract(origin_key,'$[2]'))
    WHERE kind='project_memory_candidate';
CREATE TRIGGER forget_dream_text_after_message_delete AFTER DELETE ON messages
WHEN OLD.role='user'
BEGIN
    DELETE FROM dream_artifacts WHERE kind='project_memory_candidate'
      AND json_extract(origin_key,'$[2]')=OLD.id AND json_extract(origin_key,'$[0]')='conversation';
END;
CREATE TRIGGER forget_dream_review_text BEFORE DELETE ON dream_artifacts
BEGIN
    DELETE FROM dream_run_events WHERE run_id=OLD.run_id AND json_extract(payload_json,'$.artifactId')=OLD.id;
END;
-- Retain legacy decisions, pinned source IDs and undo receipts. Purge the
-- excerpts, including any text embedded in review events for lost sources.
UPDATE dream_artifacts SET pinned_origin_key=origin_key, title=kind, summary='',payload_json='{}',evidence_json='[]',
    status=CASE WHEN status='pending' THEN 'expired' ELSE status END
WHERE kind='project_memory_candidate' AND json_extract(origin_key,'$[0]')='conversation'
    AND NOT EXISTS(SELECT 1 FROM messages WHERE id=json_extract(dream_artifacts.origin_key,'$[2]'));
UPDATE dream_run_events SET summary=NULL
WHERE event_type='artifact' AND json_valid(payload_json)
    AND json_extract(payload_json,'$.artifactId') IN (
        SELECT id FROM dream_artifacts WHERE kind='project_memory_candidate' AND summary=''
    );
UPDATE dream_artifacts SET pinned_origin_key=origin_key, title=kind, summary='',payload_json='{}',evidence_json='[]'
    WHERE status='rejected' AND kind='project_memory_candidate';

CREATE INDEX IF NOT EXISTS idx_project_events_conversation ON project_events(conversation_id);
DELETE FROM agent_scratchpad WHERE NOT EXISTS(SELECT 1 FROM conversations WHERE id=agent_scratchpad.conversation_id);
DELETE FROM agent_traces WHERE NOT EXISTS(SELECT 1 FROM conversations WHERE id=agent_traces.conversation_id);
DELETE FROM project_events WHERE conversation_id IS NULL AND turn_id IS NOT NULL AND review_state='observed';
DELETE FROM project_workspace_items WHERE conversation_id IS NULL AND turn_id IS NOT NULL AND review_state='observed';
-- Late executor callbacks may race deletion. Use an ID-only fence because
-- scratchpads and trace fixtures can also belong to non-chat sessions.
CREATE TABLE forgotten_conversations (id TEXT PRIMARY KEY) WITHOUT ROWID;
CREATE TRIGGER prevent_late_scratchpad BEFORE INSERT ON agent_scratchpad
WHEN EXISTS(SELECT 1 FROM forgotten_conversations WHERE id=NEW.conversation_id)
BEGIN SELECT RAISE(IGNORE); END;
CREATE TRIGGER prevent_late_trace BEFORE INSERT ON agent_traces
WHEN EXISTS(SELECT 1 FROM forgotten_conversations WHERE id=NEW.conversation_id)
BEGIN SELECT RAISE(IGNORE); END;
CREATE TRIGGER forget_conversation_learning BEFORE DELETE ON conversations
BEGIN
    -- An unused duplex allocation has never had a producer. Its rollback
    -- must remain a single-row mutation, with no derived records.
    INSERT OR IGNORE INTO forgotten_conversations
        SELECT OLD.id WHERE EXISTS(SELECT 1 FROM messages WHERE conversation_id=OLD.id)
           OR EXISTS(SELECT 1 FROM agent_traces WHERE conversation_id=OLD.id)
           OR EXISTS(SELECT 1 FROM agent_scratchpad WHERE conversation_id=OLD.id);
    DELETE FROM agent_scratchpad WHERE conversation_id=OLD.id;
    DELETE FROM agent_traces WHERE conversation_id=OLD.id;
    DELETE FROM agent_evolution_events WHERE conversation_id=OLD.id;
    DELETE FROM skill_change_proposals WHERE conversation_id=OLD.id AND status='pending' AND source<>'manual';
    DELETE FROM memory_injection_events WHERE conversation_id=OLD.id;
    DELETE FROM project_workspace_items WHERE conversation_id=OLD.id AND review_state<>'accepted';
    DELETE FROM project_events WHERE conversation_id=OLD.id AND review_state<>'accepted';
END;
CREATE TRIGGER invalidate_moved_learning AFTER UPDATE OF project_id ON conversations
WHEN OLD.project_id IS NOT NEW.project_id
BEGIN
    DELETE FROM agent_scratchpad WHERE conversation_id=OLD.id;
    DELETE FROM project_memories WHERE origin_message_id IN (SELECT id FROM messages WHERE conversation_id=OLD.id);
    DELETE FROM agent_procedural_memories WHERE origin_message_id IN (SELECT id FROM messages WHERE conversation_id=OLD.id);
    DELETE FROM conversation_episodes WHERE conversation_id=OLD.id;
    DELETE FROM project_workspace_items WHERE conversation_id=OLD.id AND review_state<>'accepted';
    DELETE FROM project_events WHERE conversation_id=OLD.id AND review_state<>'accepted';
    DELETE FROM dream_artifacts WHERE kind='project_memory_candidate' AND status='pending'
        AND json_extract(origin_key,'$[0]')='conversation'
        AND json_extract(origin_key,'$[2]') IN (SELECT id FROM messages WHERE conversation_id=OLD.id);
END;
