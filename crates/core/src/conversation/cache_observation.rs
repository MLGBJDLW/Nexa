//! Bounded recovery of cache telemetry without hydrating conversation contents.

use crate::{db::Database, error::CoreError};

impl Database {
    /// Stop at the first usable seed. Sorting a materialized set of traces
    /// used to decompress up to eight long tool histories for every send.
    pub(crate) fn find_prompt_cache_observation<T>(
        &self,
        conversation_id: &str,
        exclude_turn_id: Option<&str>,
        mut decode: impl FnMut(&serde_json::Value) -> Option<T>,
    ) -> Result<Option<(String, T)>, CoreError> {
        let conn = self.conn();
        // Keep the index cursor open for a consistent snapshot. The inner
        // query projects only cache observations from one turn at a time.
        let mut turns = conn.prepare_cached(
            "SELECT rowid, id FROM conversation_turns
             WHERE conversation_id = ?1 AND (?2 IS NULL OR id <> ?2)
                AND finished_at IS NOT NULL AND trace_json IS NOT NULL
             ORDER BY created_at DESC, rowid DESC LIMIT 8",
        )?;
        let mut select = conn.prepare_cached(
            "WITH recent AS MATERIALIZED (
                SELECT nexa_snapshot_json_v1(trace_json) AS trace_json
                FROM conversation_turns WHERE rowid = ?1
             )
             SELECT json_extract(item.value, '$.observation')
             FROM recent, json_each(
                CASE WHEN json_valid(recent.trace_json)
                    THEN json_extract(recent.trace_json, '$.items') ELSE '[]' END
             ) AS item
             WHERE CASE WHEN item.type = 'object'
                THEN json_extract(item.value, '$.kind') END = 'promptCache'
             ORDER BY CAST(item.key AS INTEGER) DESC LIMIT 16",
        )?;
        let mut recent = turns.query(rusqlite::params![conversation_id, exclude_turn_id])?;
        while let Some(turn) = recent.next()? {
            let mut observations = select.query([turn.get::<_, i64>(0)?])?;
            while let Some(row) = observations.next()? {
                if let Ok(raw) = row.get_ref(0)?.as_str() {
                    if let Ok(value) = serde_json::from_str(raw) {
                        if let Some(seed) = decode(&value) {
                            return Ok(Some((turn.get(1)?, seed)));
                        }
                    }
                }
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::{ConversationMessage, CreateConversationInput};
    use crate::llm::Role;

    #[test]
    fn cache_seed_query_preserves_unsigned_hashes_and_excludes_incomplete_turns() {
        let db = Database::open_memory().unwrap();
        let chat = db
            .create_conversation(&CreateConversationInput {
                provider: "custom".into(),
                model: "fixture".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        let mut ids = Vec::new();
        for index in 0..12 {
            let message = ConversationMessage {
                id: format!("user-{index}"),
                conversation_id: chat.id.clone(),
                role: Role::User,
                content: "fixture".into(),
                tool_call_id: None,
                tool_calls: vec![],
                artifacts: None,
                token_count: 1,
                created_at: String::new(),
                sort_order: index,
                thinking: None,
                image_attachments: None,
            };
            db.add_message(&message).unwrap();
            let turn = db
                .create_conversation_turn(&chat.id, &message.id, None)
                .unwrap();
            let trace = serde_json::json!({ "items": ["non-object legacy entry", { "kind": "promptCache", "observation": { "index": index, "hash": u64::MAX } }], "unrelated": "x".repeat(64_000) });
            db.conn()
                .execute(
                    "UPDATE conversation_turns SET trace_json=?1, finished_at=?2 WHERE id=?3",
                    rusqlite::params![
                        trace.to_string(),
                        if index < 11 { Some("2026-09-10") } else { None },
                        turn.id
                    ],
                )
                .unwrap();
            ids.push(turn.id);
        }
        let mut visited = 0;
        let (turn, seed) = db
            .find_prompt_cache_observation(&chat.id, Some(&ids[10]), |value| {
                visited += 1;
                Some(value.clone())
            })
            .unwrap()
            .unwrap();
        assert_eq!(visited, 1);
        assert_eq!(turn, ids[9]);
        assert_eq!(seed["hash"].as_u64(), Some(u64::MAX));
        assert_eq!(seed["index"], 9);
        assert!(!seed.to_string().contains("unrelated"));
        let fallback = db
            .find_prompt_cache_observation(&chat.id, Some(&ids[10]), |value| {
                (value["index"] == 2).then_some(())
            })
            .unwrap()
            .unwrap();
        assert_eq!(fallback.0, ids[2]);
    }
}
