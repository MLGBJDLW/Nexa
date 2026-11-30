CREATE TABLE pocket_originals(hash TEXT PRIMARY KEY);
CREATE TABLE pocket_original_parts(
    hash TEXT NOT NULL REFERENCES pocket_originals ON DELETE CASCADE,
    part INTEGER NOT NULL, data BLOB NOT NULL, PRIMARY KEY(hash,part)
) WITHOUT ROWID;
CREATE TABLE pocket_files(
    evidence_id INTEGER PRIMARY KEY REFERENCES pocket_evidence ON DELETE CASCADE,
    token TEXT NOT NULL UNIQUE, leaf TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('available','protected','unavailable')),
    hash TEXT REFERENCES pocket_originals, legacy_path TEXT
);
CREATE INDEX pocket_files_hash ON pocket_files(hash);
CREATE INDEX pocket_files_legacy ON pocket_files(legacy_path) WHERE legacy_path IS NOT NULL;
CREATE INDEX pocket_members_by_evidence ON pocket_pack_members(evidence_id);
INSERT INTO pocket_evidence_fts(pocket_evidence_fts,rank) VALUES('secure-delete',1);
