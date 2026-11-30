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
CREATE VIRTUAL TABLE IF NOT EXISTS pocket_evidence_fts USING fts5(title, content, content='pocket_evidence', content_rowid='id');
CREATE TRIGGER IF NOT EXISTS pocket_evidence_insert AFTER INSERT ON pocket_evidence BEGIN
    INSERT INTO pocket_evidence_fts(rowid,title,content) VALUES (new.id,new.title,new.content);
END;
CREATE TRIGGER IF NOT EXISTS pocket_evidence_delete AFTER DELETE ON pocket_evidence BEGIN
    INSERT INTO pocket_evidence_fts(pocket_evidence_fts,rowid,title,content) VALUES('delete',old.id,old.title,old.content);
END;
