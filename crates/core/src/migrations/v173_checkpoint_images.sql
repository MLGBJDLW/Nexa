-- A checkpoint retains its own reference even after compaction deletes the live row.
-- Existing archives have no recorded image bytes to restore.
ALTER TABLE archived_messages ADD COLUMN image_attachments_json TEXT;
CREATE INDEX archived_messages_checkpoint_order ON archived_messages(checkpoint_id,original_sort_order);
CREATE TABLE archived_image_owners (
    message_id TEXT NOT NULL REFERENCES archived_messages(id) ON DELETE CASCADE,
    digest TEXT NOT NULL REFERENCES chat_image_blobs(digest),
    PRIMARY KEY(message_id, digest)
) WITHOUT ROWID;
CREATE INDEX archived_image_owners_digest ON archived_image_owners(digest);
CREATE VIEW retained_chat_image_digests AS
SELECT digest FROM chat_image_owners UNION ALL SELECT digest FROM archived_image_owners;

DROP TRIGGER chat_image_collect;
CREATE TRIGGER chat_image_collect AFTER DELETE ON chat_image_owners BEGIN
    DELETE FROM chat_image_blobs WHERE digest=OLD.digest AND NOT EXISTS
        (SELECT 1 FROM retained_chat_image_digests WHERE digest=OLD.digest);
END;
CREATE TRIGGER archived_image_collect AFTER DELETE ON archived_image_owners BEGIN
    DELETE FROM chat_image_blobs WHERE digest=OLD.digest AND NOT EXISTS
        (SELECT 1 FROM retained_chat_image_digests WHERE digest=OLD.digest);
END;
CREATE VIEW archived_image_entries AS
SELECT m.id AS message_id, e.key AS ordinal, e.value AS entry,
       json_extract(e.value,'$._nexaImageSha256') AS digest
FROM archived_messages AS m, json_each(m.image_attachments_json) AS e;
CREATE TRIGGER archived_images_insert AFTER INSERT ON archived_messages
WHEN instr(NEW.image_attachments_json, '"_nexaImageSha256"') > 0 BEGIN
    INSERT INTO archived_image_owners(message_id,digest)
    SELECT DISTINCT message_id,digest FROM archived_image_entries
    WHERE message_id=NEW.id AND digest IS NOT NULL;
END;
CREATE TRIGGER archived_images_update AFTER UPDATE OF image_attachments_json ON archived_messages
WHEN NEW.image_attachments_json IS NOT OLD.image_attachments_json BEGIN
    INSERT OR IGNORE INTO archived_image_owners(message_id,digest)
    SELECT message_id,digest FROM archived_image_entries WHERE message_id=NEW.id AND digest IS NOT NULL;
    DELETE FROM archived_image_owners WHERE message_id=NEW.id AND digest NOT IN
        (SELECT digest FROM archived_image_entries WHERE message_id=NEW.id AND digest IS NOT NULL);
END;
CREATE VIEW archived_message_images AS
SELECT m.id AS message_id,
    CASE WHEN EXISTS (SELECT 1 FROM archived_image_owners WHERE message_id=m.id)
    THEN (SELECT json_group_array(json(CASE WHEN b.digest IS NULL THEN e.entry
            ELSE json_remove(json_set(e.entry,'$.base64Data',nexa_image_base64(b.data)),'$._nexaImageSha256') END)
            ORDER BY e.ordinal)
          FROM archived_image_entries e
          LEFT JOIN archived_image_owners o ON o.message_id=e.message_id AND o.digest=e.digest
          LEFT JOIN chat_image_blobs b ON b.digest=o.digest
          WHERE e.message_id=m.id)
    ELSE m.image_attachments_json END AS payload
FROM archived_messages m;
