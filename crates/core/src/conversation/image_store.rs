use crate::error::CoreError;
use base64::{engine::general_purpose::STANDARD, Engine};
use rusqlite::Connection;
use serde_json::Value;
use sha2::{Digest, Sha256};

// A small inline thumbnail is cheaper than a separate lookup. Larger images
// keep a compact manifest on the message and one binary copy per database.
const MIN_ENCODED_BYTES: usize = 16 * 1024;

pub(crate) struct PreparedImages {
    original: Option<String>,
    manifest: Option<String>,
    blobs: Vec<(String, Vec<u8>)>,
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
        for image in &mut images {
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
            let Ok(bytes) = STANDARD.decode(data) else {
                continue;
            };
            let digest = format!("{:x}", Sha256::digest(&bytes));
            object.insert("base64Data".into(), Value::String(String::new()));
            object.insert("_nexaImageSha256".into(), Value::String(digest.clone()));
            packed.blobs.push((digest, bytes));
        }
        if !packed.blobs.is_empty() {
            packed.manifest = Some(serde_json::to_string(&images)?);
        }
        Ok(packed)
    }

    // Reserve bytes only once the caller has admitted the operation. The
    // message and the reference-counting triggers commit in this transaction.
    pub(crate) fn store(&self, tx: &Connection) -> Result<Option<&str>, CoreError> {
        for (digest, bytes) in &self.blobs {
            tx.execute(
                "INSERT INTO chat_image_blobs(digest,data) VALUES(?1,?2) ON CONFLICT(digest) DO NOTHING",
                rusqlite::params![digest, bytes],
            )?;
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
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chat.sqlite");
        let db = Database::new(&path).unwrap();
        db.conn().execute_batch(
            "INSERT INTO conversations(id,provider,model) VALUES('a','test','m'),('b','test','m')"
        ).unwrap();
        let bytes = vec![37; 96 * 1024];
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
            STANDARD.encode(vec![80; 96 * 1024]);
        assert!(db.add_message(&message).is_err());
        let layout: (i64,i64,i64) = db.conn().query_row(
            "SELECT (SELECT count(*) FROM chat_image_blobs), (SELECT sum(length(data)) FROM chat_image_blobs),
              (SELECT max(length(image_attachments_json)) FROM messages)", [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))
        ).unwrap();
        assert_eq!((layout.0, layout.1), (1, bytes.len() as i64));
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
    }
}
