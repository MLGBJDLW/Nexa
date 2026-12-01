CREATE TABLE collection_claims (
    id TEXT PRIMARY KEY,
    collection_id TEXT NOT NULL REFERENCES evidence_collections(id) ON DELETE CASCADE,
    sentence TEXT NOT NULL,
    revision INTEGER NOT NULL DEFAULT 1
);
CREATE INDEX idx_collection_claims_collection ON collection_claims(collection_id);
CREATE TABLE collection_claim_passages (
    claim_id TEXT NOT NULL REFERENCES collection_claims(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    collection_id TEXT NOT NULL,
    block_id TEXT NOT NULL,
    revision TEXT NOT NULL,
    quote_start INTEGER NOT NULL,
    quote_end INTEGER NOT NULL,
    origin INTEGER,
    reason_start INTEGER,
    reason_end INTEGER,
    comparison_block TEXT,
    comparison_revision TEXT,
    PRIMARY KEY (claim_id, position),
    UNIQUE (claim_id, block_id, revision),
    FOREIGN KEY(collection_id, block_id, revision)
        REFERENCES evidence_collection_items(collection_id, block_id, revision) ON DELETE CASCADE
);
-- A withdrawn premise invalidates the complete derived sentence. Never
-- present a partially revoked claim as though its remaining citations suffice.
CREATE TRIGGER revoke_collection_claim BEFORE DELETE ON evidence_collection_items BEGIN
    DELETE FROM collection_claims WHERE id IN (
        SELECT claim_id FROM collection_claim_passages
        WHERE collection_id=OLD.collection_id AND block_id=OLD.block_id AND revision=OLD.revision
    );
END;
CREATE INDEX idx_collection_claim_passage_evidence
    ON collection_claim_passages(block_id, revision, claim_id);
CREATE TRIGGER revoke_claim_from_purged_archive AFTER DELETE ON evidence_snapshots
WHEN NOT EXISTS (
    SELECT 1 FROM chunks c JOIN documents d ON c.document_id=d.id
    WHERE c.id=OLD.chunk_id AND d.source_id=OLD.source_id AND d.index_revision=OLD.revision
      AND c.content_hash=OLD.block_hash AND d.content_hash=OLD.document_hash
)
BEGIN
    DELETE FROM collection_claims WHERE id IN (
        SELECT p.claim_id FROM collection_claim_passages p JOIN evidence_collection_items i
          ON i.collection_id=p.collection_id AND i.block_id=p.block_id AND i.revision=p.revision
        WHERE p.block_id=OLD.chunk_id AND p.revision=OLD.revision AND i.source_id=OLD.source_id
          AND json_extract(i.reference_json,'$.contentHash')=OLD.block_hash
    );
END;
CREATE TABLE collection_reports (
    id TEXT PRIMARY KEY,
    collection_id TEXT NOT NULL REFERENCES evidence_collections(id) ON DELETE CASCADE,
    path TEXT NOT NULL UNIQUE,
    claim_ids TEXT NOT NULL
);
