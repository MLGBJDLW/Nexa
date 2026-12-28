CREATE TABLE IF NOT EXISTS control_resume_notes (
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    turn_id TEXT NOT NULL REFERENCES conversation_turns(id) ON DELETE CASCADE,
    sealed_note TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    PRIMARY KEY (conversation_id, turn_id)
);
CREATE INDEX IF NOT EXISTS control_resume_expiry ON control_resume_notes(expires_at);
