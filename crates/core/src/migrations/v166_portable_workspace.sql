CREATE TABLE IF NOT EXISTS conversation_pins (
    conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS workspace_handoffs (
    transfer_id TEXT PRIMARY KEY, digest TEXT NOT NULL,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS pocket_evidence (
    id INTEGER PRIMARY KEY, host TEXT NOT NULL, block_id TEXT NOT NULL, revision TEXT NOT NULL,
    reference TEXT NOT NULL, title TEXT NOT NULL, content TEXT NOT NULL, original TEXT NOT NULL,
    UNIQUE(host, block_id, revision)
);
CREATE VIEW IF NOT EXISTS pocket_fts_content AS SELECT id,nexa_lexical_v1(title) AS title,nexa_lexical_v1(content) AS content FROM pocket_evidence;
CREATE VIRTUAL TABLE IF NOT EXISTS pocket_evidence_fts USING fts5(title, content, content='pocket_fts_content', content_rowid='id');
CREATE TRIGGER IF NOT EXISTS pocket_evidence_insert AFTER INSERT ON pocket_evidence BEGIN
    INSERT INTO pocket_evidence_fts(rowid,title,content) VALUES (new.id,nexa_lexical_v1(new.title),nexa_lexical_v1(new.content));
END;
CREATE TRIGGER IF NOT EXISTS pocket_evidence_delete AFTER DELETE ON pocket_evidence BEGIN
    INSERT INTO pocket_evidence_fts(pocket_evidence_fts,rowid,title,content) VALUES('delete',old.id,nexa_lexical_v1(old.title),nexa_lexical_v1(old.content));
END;
CREATE TABLE IF NOT EXISTS workspace_offers (
    id TEXT PRIMARY KEY, device_id TEXT NOT NULL, kind TEXT NOT NULL, source_id TEXT NOT NULL, title TEXT NOT NULL,
    UNIQUE(device_id,kind,source_id)
);
CREATE TABLE IF NOT EXISTS workspace_offer_items (
    offer TEXT NOT NULL REFERENCES workspace_offers(id) ON DELETE CASCADE,
    block_id TEXT NOT NULL, revision TEXT NOT NULL, document_hash TEXT NOT NULL, block_hash TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS workspace_offer_page ON workspace_offer_items(offer);
CREATE TABLE IF NOT EXISTS workspace_asset_inbox (
    id TEXT PRIMARY KEY, sender TEXT NOT NULL, payload TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS pocket_pack_members (
    host TEXT NOT NULL, collection_id TEXT NOT NULL, title TEXT NOT NULL,
    evidence_id INTEGER NOT NULL REFERENCES pocket_evidence(id) ON DELETE CASCADE,
    PRIMARY KEY(host,collection_id,evidence_id)
);
