use super::{archive::Batch, LiveSessionManager, LiveSnapshot};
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
    /// Never generate a meeting summary from the rolling UI window while its final
    /// archive is pending. Hosts without a journal retain the original fallback.
    pub fn record_for_summary(
        &self,
        db: &Database,
        owner: &str,
        id: &str,
    ) -> Result<LiveRecord, CoreError> {
        let record = match db.load_live_record(owner, id) {
            Ok(record) => record,
            Err(CoreError::Database(rusqlite::Error::QueryReturnedNoRows)) => {
                let session = self.session(owner, id).map_err(CoreError::InvalidInput)?;
                if session.archive.is_some() {
                    return Err(CoreError::InvalidInput(
                        "The Live transcript has not finished saving.".into(),
                    ));
                }
                LiveRecord {
                    snapshot: session.snapshot(),
                    summary: None,
                }
            }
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
        // A model can finish after an edit or deletion. Commit only the summary,
        // never a stale copy of the transcript, settings, or speaker corrections.
        if let Some(summary) = &record.summary {
            let mut conn = self.conn();
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let meeting = serde_json::to_string(&record.snapshot.meeting)
                .map_err(|e| CoreError::Internal(e.to_string()))?;
            let updated = tx.execute(
                "UPDATE live_records SET record_json=json_set(record_json,'$.summary',?1)
                 WHERE id=?2 AND (owner=?3 OR ?3='desktop') AND started_at<>'' AND record_json<>'null'
                 AND COALESCE(json_extract(record_json,'$.snapshot.meeting.notes.revision'),0)
                    =COALESCE(json_extract(?4,'$.notes.revision'),0)",
                params![summary, record.snapshot.id, owner, meeting],
            )?;
            if updated != 0 {
                tx.commit()?;
                return Ok(());
            }
            if tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM live_records WHERE id=?1)",
                [&record.snapshot.id],
                |row| row.get::<_, bool>(0),
            )? {
                return Err(CoreError::InvalidInput(
                    "The Live record changed or is no longer available. Reload before summarizing."
                        .into(),
                ));
            }
        }
        let mut snapshot = record.snapshot.clone();
        let start = snapshot.metrics.omitted_entries;
        snapshot.metrics.omitted_entries += snapshot.entries.len() as u64;
        let entries = std::mem::take(&mut snapshot.entries)
            .into_iter()
            .enumerate()
            .map(|(index, entry)| (entry.id.clone(), (start + index as u64, entry)))
            .collect();
        self.write_live_batch(owner, &snapshot, &entries, record.summary.as_deref())
    }

    pub(super) fn save_live_batch(
        &self,
        owner: &str,
        snapshot: &LiveSnapshot,
        entries: &Batch,
    ) -> Result<(), CoreError> {
        self.write_live_batch(owner, snapshot, entries, None)
    }

    fn write_live_batch(
        &self,
        owner: &str,
        snapshot: &LiveSnapshot,
        entries: &Batch,
        summary: Option<&str>,
    ) -> Result<(), CoreError> {
        // The small header and this batch are committed atomically. An empty
        // started_at hides active sessions from history until stop or recovery.
        debug_assert!(snapshot.entries.is_empty());
        let json =
            serde_json::to_string(&serde_json::json!({"snapshot": snapshot, "summary": summary}))
                .map_err(|e| CoreError::Internal(e.to_string()))?;
        let started_at = if snapshot.phase.is_terminal() {
            snapshot.started_at.as_str()
        } else {
            ""
        };
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let saved = tx.execute(
            "INSERT INTO live_records (id, owner, started_at, record_json) VALUES (?1,?2,?3,?4)
             ON CONFLICT(id) DO UPDATE SET started_at=excluded.started_at, record_json=CASE
               WHEN COALESCE(json_extract(live_records.record_json,'$.snapshot.meeting.notes.revision'),0)
                  > COALESCE(json_extract(excluded.record_json,'$.snapshot.meeting.notes.revision'),0)
               THEN json_set(excluded.record_json,'$.snapshot.meeting',json_extract(live_records.record_json,'$.snapshot.meeting'),
                  '$.summary',json_extract(live_records.record_json,'$.summary'))
               WHEN COALESCE(json_extract(live_records.record_json,'$.snapshot.meeting.notes.revision'),0)
                  < COALESCE(json_extract(excluded.record_json,'$.snapshot.meeting.notes.revision'),0)
               THEN excluded.record_json
               ELSE json_set(excluded.record_json,'$.summary',
                  COALESCE(json_extract(excluded.record_json,'$.summary'),json_extract(live_records.record_json,'$.summary'))) END
             WHERE live_records.record_json<>'null' AND (owner=excluded.owner OR excluded.owner='desktop')
               AND (live_records.started_at='' OR excluded.started_at<>'')",
            params![snapshot.id, owner, started_at, json],
        )?;
        if saved == 0 {
            return Err(CoreError::NotFound("Live record".into()));
        }
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO live_record_entries(record_id,entry_id,ordinal,entry_json) VALUES (?1,?2,?3,?4)
                 ON CONFLICT(record_id,entry_id) DO UPDATE SET entry_json=excluded.entry_json
                 WHERE live_record_entries.entry_json<>excluded.entry_json")?;
            for (ordinal, entry) in entries.values() {
                let json =
                    serde_json::to_string(entry).map_err(|e| CoreError::Internal(e.to_string()))?;
                stmt.execute(params![snapshot.id, entry.id, ordinal, json])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_live_record(&self, owner: &str, id: &str) -> Result<(), CoreError> {
        // A late terminal event or summary can still hold a snapshot. Keeping the
        // ID prevents its upsert from restoring the deleted transcript.
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let deleted = tx.execute(
            "UPDATE live_records SET record_json='null', started_at='' WHERE id=?1 AND (owner=?2 OR ?2='desktop') AND started_at<>''",
            params![id, owner],
        )?;
        if deleted != 0 {
            tx.execute("DELETE FROM live_record_entries WHERE record_id=?1", [id])?;
        }
        tx.commit()?;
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
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        let json: String = tx.query_row(
            "SELECT record_json FROM live_records WHERE id=?1 AND (owner=?2 OR ?2='desktop')",
            params![id, owner],
            |row| row.get(0),
        )?;
        if json == "null" {
            return Err(CoreError::NotFound("Live record".into()));
        }
        let mut record: LiveRecord =
            serde_json::from_str(&json).map_err(|e| CoreError::Internal(e.to_string()))?;
        // Older versions stored the entries directly in the JSON record.
        if record.snapshot.entries.is_empty() {
            let mut stmt = tx.prepare_cached(
                "SELECT entry_json FROM live_record_entries WHERE record_id=?1 ORDER BY ordinal",
            )?;
            let mut rows = stmt.query([id])?;
            while let Some(row) = rows.next()? {
                let entry = serde_json::from_str(
                    row.get_ref(0)?
                        .as_str()
                        .map_err(|e| CoreError::Internal(e.to_string()))?,
                )
                .map_err(|e| CoreError::Internal(e.to_string()))?;
                record.snapshot.entries.push(entry);
            }
            record.snapshot.metrics.omitted_entries = record
                .snapshot
                .metrics
                .omitted_entries
                .saturating_sub(record.snapshot.entries.len() as u64);
        }
        tx.commit()?;
        Ok(record)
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
