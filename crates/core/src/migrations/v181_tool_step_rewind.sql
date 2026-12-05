-- The watermark precedes dispatch of every tool in one provider response.
CREATE TABLE tool_step_boundaries (
    message_id TEXT PRIMARY KEY NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    last_file_event INTEGER NOT NULL
);
ALTER TABLE turn_file_change_events ADD COLUMN rewind_before BLOB;
CREATE TABLE tool_step_branches (
    branch_id TEXT PRIMARY KEY NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL,
    turn_id TEXT NOT NULL,
    call_id TEXT NOT NULL,
    revision TEXT NOT NULL,
    restore_files INTEGER NOT NULL,
    worktree_owner TEXT,
    worktree_id TEXT
);
