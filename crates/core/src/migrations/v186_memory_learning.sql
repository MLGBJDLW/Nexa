-- Keep identifiers, not copies of transcripts, in the extraction queue.
-- Old chats are never enqueued retroactively. Successful desktop turns opt in.
CREATE TABLE memory_extraction_turns (
    turn_id TEXT PRIMARY KEY REFERENCES conversation_turns(id) ON DELETE CASCADE,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    message_id TEXT NOT NULL UNIQUE REFERENCES messages(id) ON DELETE CASCADE,
    outcome TEXT NOT NULL DEFAULT 'pending',
    claim_id TEXT,
    claim_until INTEGER,
    attempts INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_extraction_pending ON memory_extraction_turns(conversation_id) WHERE outcome='pending';

ALTER TABLE user_memories ADD COLUMN origin_message_id TEXT REFERENCES messages(id) ON DELETE CASCADE;
ALTER TABLE user_memories ADD COLUMN source_project_id TEXT REFERENCES projects(id) ON DELETE CASCADE;
ALTER TABLE user_memories ADD COLUMN fact_key TEXT;
ALTER TABLE user_memories ADD COLUMN superseded_by TEXT REFERENCES user_memories(id) ON DELETE SET NULL;
ALTER TABLE user_memories ADD COLUMN valid_until TEXT;
CREATE INDEX idx_user_memory_origin ON user_memories(origin_message_id);
CREATE INDEX idx_user_memory_successor ON user_memories(superseded_by);
CREATE INDEX idx_user_memory_active ON user_memories(source_project_id, fact_key) WHERE valid_until IS NULL;

-- A pre-upgrade vector has neither a trustworthy model identity nor an
-- authoritative turn root. Retain the feedback itself, never relabel a vector.
DELETE FROM learned_successes;
ALTER TABLE learned_successes ADD COLUMN root_message_id TEXT REFERENCES messages(id) ON DELETE CASCADE;
ALTER TABLE learned_successes ADD COLUMN source_project_id TEXT REFERENCES projects(id) ON DELETE CASCADE;
ALTER TABLE learned_successes ADD COLUMN embedding_space TEXT;
ALTER TABLE learned_successes ADD COLUMN retry_after INTEGER;
CREATE UNIQUE INDEX idx_success_source ON learned_successes(source_message_id);
CREATE INDEX idx_success_root ON learned_successes(root_message_id);
CREATE INDEX idx_success_search ON learned_successes(source_project_id, embedding_space, created_at DESC)
    WHERE query_embedding IS NOT NULL;
CREATE INDEX idx_success_retry ON learned_successes(source_project_id, embedding_space, retry_after)
    WHERE query_embedding IS NULL;
CREATE INDEX idx_turn_answer ON conversation_turns(assistant_message_id) WHERE assistant_message_id IS NOT NULL;

CREATE TRIGGER forget_withdrawn_success AFTER UPDATE OF rating ON message_feedback WHEN NEW.rating <> 1
BEGIN
    DELETE FROM learned_successes WHERE source_message_id = OLD.message_id;
END;
CREATE TRIGGER forget_deleted_success AFTER DELETE ON message_feedback
BEGIN
    DELETE FROM learned_successes WHERE source_message_id = OLD.message_id;
END;
CREATE TRIGGER invalidate_learning_source AFTER UPDATE OF content, role, conversation_id, display_artifact_kind ON messages
WHEN OLD.content IS NOT NEW.content OR OLD.role IS NOT NEW.role
     OR OLD.conversation_id IS NOT NEW.conversation_id OR OLD.display_artifact_kind IS NOT NEW.display_artifact_kind
BEGIN
    DELETE FROM learned_successes WHERE source_message_id = OLD.id OR root_message_id = OLD.id;
    DELETE FROM user_memories WHERE origin_message_id = OLD.id;
    UPDATE memory_extraction_turns SET outcome='withdrawn', claim_id=NULL, claim_until=NULL
    WHERE message_id=OLD.id;
END;
CREATE TRIGGER invalidate_learning_scope AFTER UPDATE OF project_id, archived_at, agent_config_id ON conversations
WHEN OLD.project_id IS NOT NEW.project_id OR NEW.archived_at IS NOT NULL OR OLD.agent_config_id IS NOT NEW.agent_config_id
BEGIN
    UPDATE memory_extraction_turns SET outcome='withdrawn', claim_id=NULL, claim_until=NULL
    WHERE conversation_id=OLD.id AND outcome='pending';
    DELETE FROM learned_successes WHERE OLD.project_id IS NOT NEW.project_id
      AND source_message_id IN (SELECT id FROM messages WHERE conversation_id=OLD.id);
    DELETE FROM user_memories WHERE OLD.project_id IS NOT NEW.project_id
      AND origin_message_id IN (SELECT id FROM messages WHERE conversation_id=OLD.id);
END;
CREATE TRIGGER invalidate_learning_policy AFTER UPDATE OF revision ON privacy_chat_state
WHEN OLD.revision IS NOT NEW.revision
BEGIN
    DELETE FROM learned_successes;
    UPDATE memory_extraction_turns SET outcome='withdrawn', claim_id=NULL, claim_until=NULL WHERE outcome='pending';
END;

-- This table is also lazily created by app_settings on older profiles.
CREATE TABLE IF NOT EXISTS app_config (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE TRIGGER stop_learning_insert AFTER INSERT ON app_config WHEN NEW.key='app_config'
    AND json_valid(NEW.value) AND (json_extract(NEW.value,'$.autoMemoryExtraction')=0 OR json_extract(NEW.value,'$.feedbackLearning')=0)
BEGIN
    UPDATE memory_extraction_turns SET outcome='withdrawn', claim_id=NULL, claim_until=NULL
    WHERE outcome='pending' AND json_extract(NEW.value,'$.autoMemoryExtraction')=0;
    DELETE FROM learned_successes WHERE json_extract(NEW.value,'$.feedbackLearning')=0;
END;
CREATE TRIGGER stop_learning_update AFTER UPDATE OF value ON app_config WHEN NEW.key='app_config'
    AND json_valid(NEW.value) AND ((json_extract(NEW.value,'$.autoMemoryExtraction')=0 AND COALESCE(CASE WHEN json_valid(OLD.value) THEN json_extract(OLD.value,'$.autoMemoryExtraction') END,1)=1)
      OR (json_extract(NEW.value,'$.feedbackLearning')=0 AND COALESCE(CASE WHEN json_valid(OLD.value) THEN json_extract(OLD.value,'$.feedbackLearning') END,1)=1))
BEGIN
    UPDATE memory_extraction_turns SET outcome='withdrawn', claim_id=NULL, claim_until=NULL
    WHERE outcome='pending' AND json_extract(NEW.value,'$.autoMemoryExtraction')=0;
    DELETE FROM learned_successes WHERE json_extract(NEW.value,'$.feedbackLearning')=0;
END;
