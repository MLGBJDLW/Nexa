CREATE TABLE workflow_material_batches (
    automation_id TEXT NOT NULL REFERENCES workflow_automations(id) ON DELETE CASCADE,
    store TEXT NOT NULL,
    period TEXT NOT NULL,
    occurrence_id TEXT NOT NULL REFERENCES workflow_automation_occurrences(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    manifest_json TEXT NOT NULL,
    PRIMARY KEY (automation_id, store, period)
);
CREATE TABLE workflow_material_observations (
    automation_id TEXT NOT NULL REFERENCES workflow_automations(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    store TEXT NOT NULL, period TEXT NOT NULL, observed_at TEXT NOT NULL,
    state_json TEXT NOT NULL, PRIMARY KEY(automation_id,store,period)
);
