-- Named scratchpad pages. The key is a scoped lookup token. Neither labels
-- nor bodies are plaintext. A goal keeps the same ID across explicit resumes.
CREATE TABLE IF NOT EXISTS agent_task_notes (
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    scope TEXT NOT NULL CHECK(scope IN ('goal','turn')),
    owner_id TEXT NOT NULL,
    path_key TEXT NOT NULL,
    sealed_path TEXT NOT NULL,
    sealed_body TEXT NOT NULL,
    touched INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY (conversation_id, scope, owner_id, path_key)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS agent_task_notes_recent
    ON agent_task_notes(conversation_id, scope, owner_id, touched DESC, path_key);
CREATE INDEX IF NOT EXISTS agent_task_notes_expiry ON agent_task_notes(touched);

CREATE TRIGGER IF NOT EXISTS agent_task_notes_delete_turn AFTER DELETE ON conversation_turns BEGIN
    DELETE FROM agent_task_notes WHERE conversation_id = OLD.conversation_id
        AND scope = 'turn' AND owner_id = OLD.id;
END;
CREATE TRIGGER IF NOT EXISTS agent_task_notes_delete_goal AFTER DELETE ON conversation_goals BEGIN
    DELETE FROM agent_task_notes WHERE conversation_id = OLD.conversation_id
        AND scope = 'goal' AND owner_id = OLD.id;
END;
CREATE TRIGGER IF NOT EXISTS agent_task_notes_replace_goal AFTER UPDATE OF id ON conversation_goals
    WHEN OLD.id <> NEW.id BEGIN
    DELETE FROM agent_task_notes WHERE conversation_id = OLD.conversation_id
        AND scope = 'goal' AND owner_id = OLD.id;
END;
