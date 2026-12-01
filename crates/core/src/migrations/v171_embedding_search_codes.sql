CREATE TABLE embedding_search_codes (
    model TEXT NOT NULL,
    chunk_id TEXT NOT NULL,
    code BLOB,
    PRIMARY KEY(chunk_id,model),
    FOREIGN KEY(chunk_id,model) REFERENCES embeddings(chunk_id,model) ON DELETE CASCADE ON UPDATE CASCADE
);
-- An ordinary table keeps typical 1024-D codes on leaf pages. A WITHOUT
-- ROWID index spills such records into individual 4 KiB overflow pages.
CREATE INDEX embedding_search_codes_model ON embedding_search_codes(model);
CREATE INDEX embedding_search_codes_pending ON embedding_search_codes(model,chunk_id) WHERE code IS NULL;

-- Only read the ends of the stable unique key on upgrade. Legacy vectors
-- remain searchable through the original path until the worker finishes.
CREATE TABLE embedding_search_backfill (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    next_chunk TEXT NOT NULL,
    next_model TEXT NOT NULL,
    last_chunk TEXT NOT NULL,
    last_model TEXT NOT NULL
);
INSERT INTO embedding_search_backfill
    SELECT 1,lo.chunk_id,lo.model,hi.chunk_id,hi.model
    FROM (SELECT chunk_id,model FROM embeddings ORDER BY chunk_id,model LIMIT 1) lo
    CROSS JOIN (SELECT chunk_id,model FROM embeddings ORDER BY chunk_id DESC,model DESC LIMIT 1) hi;
CREATE TRIGGER embedding_search_codes_insert AFTER INSERT ON embeddings BEGIN
    INSERT OR REPLACE INTO embedding_search_codes(model,chunk_id) VALUES(NEW.model,NEW.chunk_id);
END;
CREATE TRIGGER embedding_search_codes_update AFTER UPDATE OF vector,model,chunk_id ON embeddings BEGIN
    DELETE FROM embedding_search_codes WHERE model=OLD.model AND chunk_id=OLD.chunk_id;
    INSERT OR REPLACE INTO embedding_search_codes(model,chunk_id) VALUES(NEW.model,NEW.chunk_id);
END;
CREATE TRIGGER embedding_search_codes_delete AFTER DELETE ON embeddings BEGIN
    DELETE FROM embedding_search_codes WHERE model=OLD.model AND chunk_id=OLD.chunk_id;
END;
