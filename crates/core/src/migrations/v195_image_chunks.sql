-- The existing owner graph retains one digest across live messages and
-- checkpoints. A zero-length parent blob denotes the new chunked layout.
-- Original inline JSON and nonempty legacy blobs remain untouched.
CREATE TABLE chat_image_chunks (
    digest TEXT NOT NULL REFERENCES chat_image_blobs(digest) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL CHECK (ordinal >= 0 AND ordinal < parts),
    parts INTEGER NOT NULL CHECK (parts BETWEEN 2 AND 257),
    bytes INTEGER NOT NULL CHECK (bytes BETWEEN 262145 AND 67108864),
    sealed INTEGER NOT NULL CHECK (sealed IN (0,1)),
    data BLOB NOT NULL CHECK (length(data) BETWEEN 1 AND 1048576),
    PRIMARY KEY(digest, ordinal)
) WITHOUT ROWID;

-- A correlated indexed scan visits just the chosen image in ordinal order.
-- Hydration fails on an empty, incomplete, reordered or corrupt sequence.
CREATE VIEW chat_image_payloads AS
SELECT b.digest,
       CASE WHEN length(b.data)>0 THEN nexa_image_base64(b.data)
            ELSE (SELECT nexa_image_chunks_v1(digest,ordinal,parts,bytes,sealed,data)
                  FROM (SELECT * FROM chat_image_chunks
                        WHERE digest=b.digest ORDER BY ordinal)) END AS base64_data
FROM chat_image_blobs AS b;

DROP VIEW chat_image_parts;
CREATE VIEW chat_image_parts AS
SELECT e.message_id, e.ordinal,
    CASE WHEN o.digest IS NULL THEN e.entry ELSE
        json_remove(json_set(e.entry,'$.base64Data',b.base64_data),'$._nexaImageSha256')
    END AS entry
FROM chat_image_manifest_entries e
LEFT JOIN chat_image_owners o ON o.message_id=e.message_id AND o.digest=e.digest
LEFT JOIN chat_image_payloads b ON b.digest=o.digest;

DROP VIEW archived_message_images;
CREATE VIEW archived_message_images AS
SELECT m.id AS message_id,
    CASE WHEN EXISTS (SELECT 1 FROM archived_image_owners WHERE message_id=m.id)
    THEN (SELECT json_group_array(json(CASE WHEN b.digest IS NULL THEN e.entry
            ELSE json_remove(json_set(e.entry,'$.base64Data',b.base64_data),'$._nexaImageSha256') END)
            ORDER BY e.ordinal)
          FROM archived_image_entries e
          LEFT JOIN archived_image_owners o ON o.message_id=e.message_id AND o.digest=e.digest
          LEFT JOIN chat_image_payloads b ON b.digest=o.digest
          WHERE e.message_id=m.id)
    ELSE m.image_attachments_json END AS payload
FROM archived_messages m;
