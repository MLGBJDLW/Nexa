use crate::error::CoreError;
use base64::{engine::general_purpose::STANDARD, Engine};
use rusqlite::{
    functions::{Aggregate, Context, FunctionFlags},
    params, Connection,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

// A small inline thumbnail is cheaper than a separate lookup. Larger images
// keep a compact manifest on the message and one binary copy per database.
const MIN_ENCODED_BYTES: usize = 16 * 1024;
const CHUNK_THRESHOLD: usize = 256 * 1024;
// Whole base64 triples allow each piece to append directly to the final
// wire string, with no assembly of a second full-size binary image.
const CHUNK_BYTES: usize = CHUNK_THRESHOLD / 3 * 3;
const ENCODED_CHUNK: usize = CHUNK_BYTES / 3 * 4;
const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;
const DEVICE_SEALED: bool = cfg!(any(windows, target_os = "android"));
const CHUNK_OWNER: &str = "nexa-shared-chat-image-v1";

fn chunk_field(index: usize, count: usize, size: usize) -> String {
    format!("image/{index}/{count}/{size}")
}

fn store_blob(
    conn: &Connection,
    digest: &str,
    encoded: &str,
    size: usize,
) -> Result<(), CoreError> {
    let chunked = size > CHUNK_THRESHOLD;
    let stored = if chunked {
        Vec::new()
    } else {
        STANDARD.decode(encoded).map_err(|_| corrupt())?
    };
    let inserted = conn.execute(
        "INSERT INTO chat_image_blobs(digest,data) VALUES(?1,?2) ON CONFLICT(digest) DO NOTHING",
        params![digest, stored],
    )?;
    if !chunked || inserted == 0 {
        // Never rewrite an older blob or re-seal an existing chunk set.
        return Ok(());
    }
    let count = size.div_ceil(CHUNK_BYTES);
    let mut insert = conn.prepare_cached(
        "INSERT INTO chat_image_chunks(digest,ordinal,parts,bytes,sealed,data) VALUES(?1,?2,?3,?4,?5,?6)",
    )?;
    for (index, chunk) in encoded.as_bytes().chunks(ENCODED_CHUNK).enumerate() {
        let data = if DEVICE_SEALED {
            crate::control_history::seal(
                CHUNK_OWNER,
                digest,
                &chunk_field(index, count, size),
                std::str::from_utf8(chunk).map_err(|_| corrupt())?,
            )?
            .into_bytes()
        } else {
            STANDARD.decode(chunk).map_err(|_| corrupt())?
        };
        insert.execute(params![digest, index, count, size, DEVICE_SEALED, data])?;
    }
    Ok(())
}

struct Assemble;

#[derive(Default)]
struct ImageChunks {
    digest: String,
    hash: Sha256,
    bytes: usize,
    count: usize,
    index: usize,
    sealed: bool,
    encoded: String,
}

fn corrupt() -> rusqlite::Error {
    rusqlite::Error::UserFunctionError(Box::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "Stored image is incomplete or unavailable on this device",
    )))
}

impl Aggregate<ImageChunks, String> for Assemble {
    fn init(&self, _: &mut Context<'_>) -> rusqlite::Result<ImageChunks> {
        Ok(ImageChunks::default())
    }

    fn step(&self, ctx: &mut Context<'_>, state: &mut ImageChunks) -> rusqlite::Result<()> {
        let digest = ctx.get_raw(0).as_str()?;
        let index: usize = ctx.get(1)?;
        let count: usize = ctx.get(2)?;
        let bytes: usize = ctx.get(3)?;
        let sealed: bool = ctx.get(4)?;
        let data = ctx.get_raw(5).as_blob()?;
        if digest.len() != 64
            || !digest.bytes().all(|c| c.is_ascii_hexdigit())
            || !(CHUNK_THRESHOLD + 1..=MAX_IMAGE_BYTES).contains(&bytes)
            || count != bytes.div_ceil(CHUNK_BYTES)
            || index != state.index
            || index >= count
            || data.is_empty()
            || data.len() > 1024 * 1024
        {
            return Err(corrupt());
        }
        if index == 0 {
            state.digest = digest.to_owned();
            state.bytes = bytes;
            state.count = count;
            state.sealed = sealed;
        } else if state.digest != digest
            || state.count != count
            || state.bytes != bytes
            || state.sealed != sealed
        {
            return Err(corrupt());
        }
        let raw;
        let chunk = if sealed {
            let encoded = crate::control_history::open(
                CHUNK_OWNER,
                digest,
                &chunk_field(index, count, bytes),
                std::str::from_utf8(data).map_err(|_| corrupt())?,
            )
            .map_err(|_| corrupt())?;
            raw = STANDARD.decode(encoded).map_err(|_| corrupt())?;
            raw.as_slice()
        } else {
            data
        };
        if chunk.len() != (bytes - index * CHUNK_BYTES).min(CHUNK_BYTES) {
            return Err(corrupt());
        }
        state.hash.update(chunk);
        STANDARD.encode_string(chunk, &mut state.encoded);
        state.index += 1;
        Ok(())
    }

    fn finalize(
        &self,
        _: &mut Context<'_>,
        state: Option<ImageChunks>,
    ) -> rusqlite::Result<String> {
        let state = state.ok_or_else(corrupt)?;
        if state.index != state.count || format!("{:x}", state.hash.finalize()) != state.digest {
            return Err(corrupt());
        }
        Ok(state.encoded)
    }
}

pub(crate) fn register(conn: &Connection) -> rusqlite::Result<()> {
    conn.create_aggregate_function(
        "nexa_image_chunks_v1",
        6,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_INNOCUOUS,
        Assemble,
    )
}

pub(crate) struct PreparedImages {
    original: Option<String>,
    manifest: Option<String>,
    blobs: Vec<(String, String, usize)>,
}

impl PreparedImages {
    pub(crate) fn from_attachments(
        images: Option<&[super::ImageAttachment]>,
    ) -> Result<Self, CoreError> {
        Self::new(
            images
                .filter(|items| !items.is_empty())
                .map(serde_json::to_string)
                .transpose()?,
        )
    }

    pub(crate) fn new(original: Option<String>) -> Result<Self, CoreError> {
        let mut packed = Self {
            original,
            manifest: None,
            blobs: Vec::new(),
        };
        let Some(wire) = packed
            .original
            .as_deref()
            .filter(|wire| wire.len() >= MIN_ENCODED_BYTES)
        else {
            return Ok(packed);
        };
        let mut images: Vec<Value> = serde_json::from_str(wire)?;
        'images: for image in &mut images {
            let Some(object) = image.as_object_mut() else {
                continue;
            };
            let Some(data) = object
                .get("base64Data")
                .and_then(Value::as_str)
                .filter(|data| data.len() >= MIN_ENCODED_BYTES)
            else {
                continue;
            };
            if data.len() > MAX_IMAGE_BYTES.div_ceil(3) * 4 {
                return Err(CoreError::InvalidInput(
                    "Image exceeds the 64 MiB storage limit".into(),
                ));
            }
            let mut size = 0;
            let mut hash = Sha256::new();
            for (index, chunk) in data.as_bytes().chunks(ENCODED_CHUNK).enumerate() {
                let Ok(raw) = STANDARD.decode(chunk) else {
                    continue 'images;
                };
                if (index + 1) * ENCODED_CHUNK < data.len() && raw.len() != CHUNK_BYTES {
                    continue 'images;
                }
                size += raw.len();
                hash.update(raw);
            }
            if size > MAX_IMAGE_BYTES {
                return Err(CoreError::InvalidInput(
                    "Image exceeds the 64 MiB storage limit".into(),
                ));
            }
            let digest = format!("{:x}", hash.finalize());
            let Some(Value::String(encoded)) =
                object.insert("base64Data".into(), Value::String(String::new()))
            else {
                unreachable!()
            };
            object.insert("_nexaImageSha256".into(), Value::String(digest.clone()));
            if !packed.blobs.iter().any(|(known, _, _)| *known == digest) {
                packed.blobs.push((digest, encoded, size));
            }
        }
        if !packed.blobs.is_empty() {
            packed.manifest = Some(serde_json::to_string(&images)?);
        }
        Ok(packed)
    }

    // Reserve bytes only once the caller has admitted the operation. The
    // message and the reference-counting triggers commit in this transaction.
    pub(crate) fn store(&self, tx: &Connection) -> Result<Option<&str>, CoreError> {
        for (digest, encoded, size) in &self.blobs {
            store_blob(tx, digest, encoded, *size)?;
        }
        Ok(self.manifest.as_deref().or(self.original.as_deref()))
    }

    pub(super) fn matches(&self, stored: Option<&str>) -> bool {
        self.original.as_deref() == stored
            || self.manifest.as_deref().is_some_and(|m| Some(m) == stored)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::{ConversationMessage, ImageAttachment};
    use crate::{db::Database, llm::Role};

    #[test]
    fn shared_image_survives_restart_rollback_and_owner_deletion() {
        shared_image(CHUNK_THRESHOLD);
    }

    #[test]
    fn chunked_image_survives_restart_rollback_branch_and_owner_deletion() {
        shared_image(CHUNK_BYTES * 2 + 7);
    }

    fn shared_image(size: usize) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chat.sqlite");
        let db = Database::new(&path).unwrap();
        db.conn().execute_batch(
            "INSERT INTO conversations(id,provider,model) VALUES('a','test','m'),('b','test','m')"
        ).unwrap();
        let bytes = vec![37; size];
        let encoded = STANDARD.encode(&bytes);
        let attachment = ImageAttachment {
            base64_data: encoded.clone(),
            media_type: "image/png".into(),
            original_name: "scan.png".into(),
            attachment_id: None,
            attachment_hash: None,
            vision_analysis: None,
        };
        let mut message = ConversationMessage {
            id: "one".into(),
            conversation_id: "a".into(),
            role: Role::User,
            content: "first".into(),
            tool_call_id: None,
            tool_calls: vec![],
            artifacts: None,
            token_count: 0,
            sort_order: 0,
            created_at: String::new(),
            thinking: None,
            image_attachments: Some(vec![attachment]),
        };
        db.add_message(&message).unwrap();
        message.id = "two".into();
        message.conversation_id = "b".into();
        db.add_message(&message).unwrap();
        message.image_attachments.as_mut().unwrap()[0].base64_data =
            STANDARD.encode(vec![80; size]);
        assert!(db.add_message(&message).is_err());
        let layout: (i64,i64,i64) = db.conn().query_row(
            "SELECT (SELECT count(*) FROM chat_image_blobs), (SELECT sum(length(data)) FROM chat_image_blobs),
              (SELECT max(length(image_attachments_json)) FROM messages)", [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))
        ).unwrap();
        let chunked = size > CHUNK_THRESHOLD;
        assert_eq!(
            (layout.0, layout.1),
            (1, if chunked { 0 } else { bytes.len() as i64 })
        );
        let chunk_layout: (usize, usize) = db
            .conn()
            .query_row(
                "SELECT count(*), coalesce(sum(sealed),0) FROM chat_image_chunks",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        let expected = if chunked {
            size.div_ceil(CHUNK_BYTES)
        } else {
            0
        };
        assert_eq!(
            chunk_layout,
            (expected, if DEVICE_SEALED { expected } else { 0 })
        );
        assert!(layout.2 < 512);
        drop(db);
        let db = Database::new(&path).unwrap();
        assert_eq!(
            db.get_messages("b").unwrap()[0]
                .image_attachments
                .as_ref()
                .unwrap()[0]
                .base64_data,
            encoded
        );
        assert!(db.remote_message_attachment("a", "two", 0).is_err());
        assert_eq!(
            db.remote_message_attachment("b", "two", 0).unwrap()["base64Data"],
            encoded
        );
        let old = serde_json::json!([{"mediaType":"image/png","originalName":"legacy.png","base64Data":encoded}]).to_string();
        db.conn()
            .execute(
                "UPDATE messages SET image_attachments_json=?1 WHERE id='one'",
                [&old],
            )
            .unwrap();
        assert_eq!(
            db.remote_message_attachment("a", "one", 0).unwrap()["originalName"],
            "legacy.png"
        );
        db.conn()
            .execute("DELETE FROM conversations WHERE id='b'", [])
            .unwrap();
        assert_eq!(
            db.conn()
                .query_row("SELECT count(*) FROM chat_image_blobs", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            db.get_messages("a").unwrap()[0]
                .image_attachments
                .as_ref()
                .unwrap()[0]
                .base64_data,
            encoded
        );
        let messages = db.get_messages("a").unwrap();
        let checkpoint = db
            .create_checkpoint_with_messages("a", "snapshot", 1, &messages)
            .unwrap();
        let second = db.create_checkpoint("a", "manual", 1, 1).unwrap();
        assert!(db.archive_messages(&second, "b", &messages).is_err());
        db.archive_messages(&second, "a", &messages).unwrap();
        let digest_count = || {
            db.conn()
                .query_row("SELECT COUNT(*) FROM chat_image_blobs", [], |row| {
                    row.get::<_, i64>(0)
                })
                .unwrap()
        };
        db.conn()
            .execute_batch(
                "CREATE TEMP TRIGGER fail_checkpoint_restore BEFORE UPDATE OF restored_at ON conversation_checkpoints
             BEGIN SELECT RAISE(ABORT,'simulated restore failure'); END;",
            )
            .unwrap();
        assert!(db.restore_checkpoint_into_conversation(&second).is_err());
        assert!(db.get_checkpoint(&second).unwrap().restored_at.is_none());
        assert_eq!(db.get_messages("a").unwrap()[0].id, "one");
        db.conn()
            .execute_batch("DROP TRIGGER fail_checkpoint_restore")
            .unwrap();
        db.delete_messages("a").unwrap();
        db.delete_checkpoint(&checkpoint).unwrap();
        assert_eq!(digest_count(), 1);
        let decoded = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observer = decoded.clone();
        db.conn()
            .create_scalar_function(
                "nexa_image_base64",
                1,
                rusqlite::functions::FunctionFlags::SQLITE_UTF8
                    | rusqlite::functions::FunctionFlags::SQLITE_INNOCUOUS,
                move |ctx| {
                    observer.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    Ok(STANDARD.encode(ctx.get_raw(0).as_blob()?))
                },
            )
            .unwrap();
        let branch = db.branch_checkpoint(&second).unwrap().conversation;
        assert_eq!(
            decoded.load(std::sync::atomic::Ordering::Relaxed),
            0,
            "branching should copy stored image references"
        );
        let restored = db.restore_checkpoint_into_conversation(&second).unwrap();
        assert_eq!(
            restored[0].image_attachments.as_ref().unwrap()[0].base64_data,
            encoded
        );
        db.delete_checkpoint(&second).unwrap();
        db.delete_messages("a").unwrap();
        assert_eq!(
            db.get_messages(&branch.id).unwrap()[0]
                .image_attachments
                .as_ref()
                .unwrap()[0]
                .base64_data,
            encoded
        );
        db.delete_messages(&branch.id).unwrap();
        assert_eq!(digest_count(), 0);
        assert_eq!(
            db.conn()
                .query_row("SELECT count(*) FROM chat_image_chunks", [], |r| r
                    .get::<_, u32>(0))
                .unwrap(),
            0
        );
    }

    #[test]
    fn chunked_image_rejects_missing_swapped_and_mismatched_parts() {
        let db = Database::open_memory().unwrap();
        let conn = db.conn();
        let bytes: Vec<u8> = (0..CHUNK_BYTES * 2 + 3).map(|i| (i % 251) as u8).collect();
        let digest = format!("{:x}", Sha256::digest(&bytes));
        let second = vec![0; bytes.len()];
        let other = format!("{:x}", Sha256::digest(&second));
        store_blob(&conn, &digest, &STANDARD.encode(&bytes), bytes.len()).unwrap();
        store_blob(&conn, &other, &STANDARD.encode(&second), second.len()).unwrap();
        let load = |key: &str| {
            conn.query_row(
                "SELECT base64_data FROM chat_image_payloads WHERE digest=?1",
                [key],
                |r| r.get::<_, String>(0),
            )
        };
        assert_eq!(load(&digest).unwrap(), STANDARD.encode(&bytes));
        if DEVICE_SEALED {
            let data: Vec<u8> = conn
                .query_row(
                    "SELECT data FROM chat_image_chunks WHERE digest=?1 AND ordinal=0",
                    [&digest],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(data.starts_with(b"nexa-bar:v1:"));
            let value = std::str::from_utf8(&data).unwrap();
            for (key, index, count) in [(&other, 0, 3), (&digest, 1, 3), (&digest, 0, 2)] {
                assert!(crate::control_history::open(
                    CHUNK_OWNER,
                    key,
                    &chunk_field(index, count, bytes.len()),
                    value
                )
                .is_err());
            }
        }
        for sql in [
            "DELETE FROM chat_image_chunks WHERE digest=?1 AND ordinal=1",
            "DELETE FROM chat_image_chunks WHERE digest=?1",
            "UPDATE chat_image_chunks SET data=(SELECT data FROM chat_image_chunks WHERE digest=?1 AND ordinal=1) WHERE digest=?1 AND ordinal=0",
            "UPDATE chat_image_chunks SET data=(SELECT data FROM chat_image_chunks WHERE digest<>?1 AND ordinal=0 LIMIT 1) WHERE digest=?1 AND ordinal=0",
            "UPDATE chat_image_chunks SET bytes=bytes+1 WHERE digest=?1 AND ordinal=0",
        ] {
            conn.execute_batch("SAVEPOINT tamper").unwrap();
            conn.execute(sql,[&digest]).unwrap();
            assert!(load(&digest).is_err(),"{sql}");
            assert_eq!(load(&other).unwrap(),STANDARD.encode(&second));
            conn.execute_batch("ROLLBACK TO tamper; RELEASE tamper").unwrap();
        }
    }
}
