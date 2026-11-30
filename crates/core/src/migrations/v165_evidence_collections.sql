CREATE TABLE evidence_collections (
    id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL
);
CREATE TABLE evidence_collection_items (
    collection_id TEXT NOT NULL REFERENCES evidence_collections(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    block_id TEXT NOT NULL,
    revision TEXT NOT NULL,
    reference_json TEXT NOT NULL,
    assessment TEXT NOT NULL DEFAULT 'unreviewed'
        CHECK (assessment IN ('unreviewed','supports','uncertain','conflicts')),
    PRIMARY KEY (collection_id, block_id, revision)
);
CREATE INDEX evidence_collection_source ON evidence_collection_items(source_id);
