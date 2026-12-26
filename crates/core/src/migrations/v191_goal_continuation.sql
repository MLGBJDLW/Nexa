-- The original status constraint cannot be widened with ADD COLUMN.
CREATE TABLE conversation_goals_next (
    conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
    id TEXT NOT NULL,
    objective TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('active', 'blocked', 'complete', 'paused')),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    completed_at TEXT,
    source_message_id TEXT,
    continuations INTEGER NOT NULL DEFAULT 0 CHECK(continuations >= 0),
    continuation_limit INTEGER CHECK(continuation_limit > 0),
    note TEXT,
    generation INTEGER NOT NULL DEFAULT 0
);
INSERT INTO conversation_goals_next
    (conversation_id, id, objective, status, created_at, updated_at, completed_at)
    SELECT conversation_id, id, objective, status, created_at, updated_at, completed_at
    FROM conversation_goals;
DROP TABLE conversation_goals;
ALTER TABLE conversation_goals_next RENAME TO conversation_goals;
CREATE INDEX idx_conversation_goals_status ON conversation_goals(status, updated_at);
