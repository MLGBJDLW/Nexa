-- A workspace has one interactive workflow owner. Only the expiry is
-- indexed. The route, receiver, budget, step and ticket are sealed together.
CREATE TABLE control_workflows (
    workspace TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
    workflow_id TEXT NOT NULL UNIQUE,
    sealed TEXT NOT NULL,
    expires_at INTEGER NOT NULL
);
CREATE INDEX control_workflows_expiry ON control_workflows(expires_at);
