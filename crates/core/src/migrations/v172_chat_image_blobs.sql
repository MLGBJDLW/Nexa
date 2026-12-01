-- Keep chat images in the same backup/restore and deletion transaction as
-- their owners. Older rows continue to carry the original wire JSON.
CREATE TABLE chat_image_blobs (
    digest TEXT PRIMARY KEY,
    data BLOB NOT NULL
) WITHOUT ROWID;
CREATE TABLE chat_image_owners (
    message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    digest TEXT NOT NULL REFERENCES chat_image_blobs(digest),
    PRIMARY KEY(message_id, digest)
) WITHOUT ROWID;
CREATE INDEX chat_image_owners_digest ON chat_image_owners(digest);

CREATE VIEW chat_image_manifest_entries AS
SELECT m.id AS message_id, e.key AS ordinal, e.value AS entry,
       CASE WHEN e.type='object' THEN json_extract(e.value,'$._nexaImageSha256') END AS digest
FROM messages AS m, json_each(CASE WHEN json_valid(m.image_attachments_json)
    THEN m.image_attachments_json ELSE '[]' END) AS e;

CREATE TRIGGER chat_image_owners_insert AFTER INSERT ON messages
WHEN instr(NEW.image_attachments_json, '"_nexaImageSha256"') > 0 BEGIN
    INSERT INTO chat_image_owners(message_id, digest)
    SELECT DISTINCT message_id, digest FROM chat_image_manifest_entries
    WHERE message_id=NEW.id AND digest IS NOT NULL;
END;
CREATE TRIGGER chat_image_owners_update AFTER UPDATE OF image_attachments_json ON messages
WHEN NEW.image_attachments_json IS NOT OLD.image_attachments_json BEGIN
    INSERT OR IGNORE INTO chat_image_owners(message_id, digest)
    SELECT message_id, digest FROM chat_image_manifest_entries
    WHERE message_id=NEW.id AND digest IS NOT NULL;
    DELETE FROM chat_image_owners WHERE message_id=NEW.id AND digest NOT IN
        (SELECT digest FROM chat_image_manifest_entries WHERE message_id=NEW.id AND digest IS NOT NULL);
END;
CREATE TRIGGER chat_image_collect AFTER DELETE ON chat_image_owners BEGIN
    DELETE FROM chat_image_blobs WHERE digest=OLD.digest AND NOT EXISTS
        (SELECT 1 FROM chat_image_owners WHERE digest=OLD.digest);
END;

-- Selected-image consumers can constrain both the owner and the ordinal.
CREATE VIEW chat_image_parts AS
SELECT e.message_id, e.ordinal,
    CASE WHEN o.digest IS NULL THEN e.entry ELSE
        json_remove(json_set(e.entry,'$.base64Data',nexa_image_base64(b.data)),'$._nexaImageSha256')
    END AS entry
FROM chat_image_manifest_entries e
LEFT JOIN chat_image_owners o ON o.message_id=e.message_id AND o.digest=e.digest
LEFT JOIN chat_image_blobs b ON b.digest=o.digest;

CREATE VIEW chat_message_images AS
SELECT m.id AS message_id,
    CASE WHEN EXISTS (SELECT 1 FROM chat_image_owners WHERE message_id=m.id)
    THEN (SELECT json_group_array(json(entry) ORDER BY ordinal) FROM chat_image_parts WHERE message_id=m.id)
    ELSE m.image_attachments_json END AS payload
FROM messages m;
