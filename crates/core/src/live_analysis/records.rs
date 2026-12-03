use super::{LiveSessionManager, LiveSnapshot};
use crate::{db::Database, error::CoreError};
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveRecord {
    pub snapshot: LiveSnapshot,
    pub summary: Option<String>,
}

impl LiveSessionManager {
    /// A terminal event may arrive before the asynchronous archive writer. Keep summaries
    /// available from the same owner-checked retained snapshot during that interval.
    pub fn record_for_summary(
        &self,
        db: &Database,
        owner: &str,
        id: &str,
    ) -> Result<LiveRecord, CoreError> {
        let record = match db.load_live_record(owner, id) {
            Ok(record) => record,
            Err(CoreError::Database(rusqlite::Error::QueryReturnedNoRows)) => LiveRecord {
                snapshot: self.snapshot(owner, id).map_err(CoreError::InvalidInput)?,
                summary: None,
            },
            Err(error) => return Err(error),
        };
        if !record.snapshot.phase.is_terminal() {
            return Err(CoreError::InvalidInput(
                "Stop Live before summarizing".into(),
            ));
        }
        if record.snapshot.conversation_id.is_some() {
            return Err(CoreError::InvalidInput(
                "This call is saved in its chat".into(),
            ));
        }
        Ok(record)
    }
}

impl Database {
    pub fn live_delegation_route(
        &self,
        id: &str,
    ) -> Result<(String, crate::conversation::TurnModelSelection), CoreError> {
        let chat = self.get_conversation(id)?;
        let resolved = self.resolve_conversation_agent_config(&chat, None)?;
        let selection = chat.model_selection.unwrap_or_else(|| (&resolved).into());
        selection.apply(&resolved)?;
        Ok((resolved.id, selection))
    }

    pub fn save_live_record(&self, owner: &str, record: &LiveRecord) -> Result<(), CoreError> {
        if !record.snapshot.phase.is_terminal() {
            return Err(CoreError::InvalidInput("Stop Live before saving".into()));
        }
        if record.snapshot.conversation_id.is_some() {
            return self.save_duplex_transcript(owner, &record.snapshot);
        }
        let json = serde_json::to_string(record).map_err(|e| CoreError::Internal(e.to_string()))?;
        if json.len() > 6_000_000 {
            return Err(CoreError::InvalidInput("Live record is too large".into()));
        }
        let conn = self.conn();
        let saved = conn.execute(
            "INSERT INTO live_records (id, owner, started_at, record_json) VALUES (?1,?2,?3,?4)
             ON CONFLICT(id) DO UPDATE SET record_json=json_set(excluded.record_json,'$.summary',
                 COALESCE(json_extract(excluded.record_json,'$.summary'),json_extract(live_records.record_json,'$.summary')))
             WHERE live_records.record_json <> 'null' AND (owner=excluded.owner OR excluded.owner='desktop')",
            params![record.snapshot.id, owner, record.snapshot.started_at, json],
        )?;
        if saved == 0 {
            return Err(CoreError::NotFound("Live record".into()));
        }
        Ok(())
    }

    pub fn delete_live_record(&self, owner: &str, id: &str) -> Result<(), CoreError> {
        // A late terminal event or summary can still hold a snapshot. Keeping the
        // ID prevents its upsert from restoring the deleted transcript.
        self.conn().execute(
            "UPDATE live_records SET record_json='null', started_at='' WHERE id=?1 AND (owner=?2 OR ?2='desktop')",
            params![id, owner],
        )?;
        Ok(())
    }

    /// Repeated checkpoints and a concurrent stop write the same message IDs.
    /// Checkpoint while talking so long calls can outlive the rolling Live snapshot.
    pub fn save_duplex_transcript(
        &self,
        owner: &str,
        snapshot: &LiveSnapshot,
    ) -> Result<(), CoreError> {
        let conversation = snapshot
            .conversation_id
            .as_ref()
            .filter(|_| snapshot.voice_conversation)
            .ok_or_else(|| {
                CoreError::InvalidInput("Duplex transcript requires a bound chat".into())
            })?;
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let visible: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM conversations WHERE id=?1 AND (?2='desktop' OR parent_conversation_id IS NULL))",
            params![conversation, owner], |row| row.get(0),
        )?;
        if !visible {
            return Err(CoreError::NotFound("Voice conversation not found".into()));
        }
        let mut order: i64 = tx.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM messages WHERE conversation_id=?1",
            [conversation],
            |row| row.get(0),
        )?;
        let mut writes = 0;
        {
            let mut save = tx.prepare_cached(
                "INSERT INTO messages(id,conversation_id,role,content,sort_order,created_at)
                 VALUES(?1,?2,?3,?4,?5,datetime(?6,printf('+%f seconds',?7 / 1000.0)))
                 ON CONFLICT(id) DO UPDATE SET content=excluded.content
                 WHERE messages.conversation_id=excluded.conversation_id AND messages.role=excluded.role
                   AND messages.content<>excluded.content AND ?8",
            )?;
            for entry in &snapshot.entries {
                if !matches!(entry.role.as_str(), "user" | "assistant")
                    || entry.text.trim().is_empty()
                {
                    continue;
                }
                let changed = save.execute(params![
                    format!("duplex:{}:{}", snapshot.id, entry.id),
                    conversation,
                    entry.role,
                    entry.text,
                    order,
                    snapshot.started_at,
                    entry.at_ms,
                    entry.complete || snapshot.phase.is_terminal(),
                ])?;
                writes += changed;
                order += changed as i64;
            }
        }
        if writes > 0 {
            tx.execute(
                "UPDATE conversations SET updated_at=datetime('now') WHERE id=?1",
                [conversation],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn load_live_record(&self, owner: &str, id: &str) -> Result<LiveRecord, CoreError> {
        let json: String = self.conn().query_row(
            "SELECT record_json FROM live_records WHERE id=?1 AND (owner=?2 OR ?2='desktop')",
            params![id, owner],
            |row| row.get(0),
        )?;
        if json == "null" {
            return Err(CoreError::NotFound("Live record".into()));
        }
        serde_json::from_str(&json).map_err(|e| CoreError::Internal(e.to_string()))
    }
    pub fn list_live_records(
        &self,
        owner: &str,
        before: Option<(String, String)>,
    ) -> Result<Vec<serde_json::Value>, CoreError> {
        let conn = self.conn();
        let scope = if owner == "desktop" {
            "?1='desktop'"
        } else {
            "owner=?1"
        };
        let cursor = if before.is_some() {
            "AND (started_at,id)<(?2,?3)"
        } else {
            ""
        };
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT id,started_at,json_extract(record_json,'$.snapshot.model') FROM live_records
             WHERE started_at<>'' AND {scope} {cursor} ORDER BY started_at DESC,id DESC LIMIT 50"
        ))?;
        let mut rows = match before {
            Some((date, id)) => stmt.query(params![owner, date, id])?,
            None => stmt.query([owner])?,
        };
        let mut records = Vec::new();
        while let Some(row) = rows.next()? {
            records.push(serde_json::json!({
                "id": row.get::<_, String>(0)?, "startedAt": row.get::<_, String>(1)?,
                "model": row.get::<_, String>(2)?
            }));
        }
        Ok(records)
    }
}
