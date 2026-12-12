use std::collections::{HashMap, HashSet};

use rusqlite::params;

use super::event_log::{ActivityEntry, DEFAULT_MAX_EVENTS_PER_ACTIVITY};
use super::{ActivityEvent, ActivityRecord};
use crate::db::Database;
use crate::error::CoreError;

/// The materialized state and its causal event are one durability boundary.
pub(crate) fn persist_transition(
    db: &Database,
    record: &ActivityRecord,
    event: &ActivityEvent,
) -> Result<(), CoreError> {
    let record_json = serde_json::to_string(record)?;
    let event_json = serde_json::to_string(event)?;
    let mut connection = db.conn();
    let transaction = connection.transaction()?;
    if record.owner_tool == "spawn_subagent" {
        if let Some(conversation_id) = record.conversation_id.as_deref() {
            let exists: bool = transaction.query_row(
                "SELECT EXISTS(SELECT 1 FROM conversations WHERE id=?1)",
                [conversation_id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(CoreError::Cancelled(
                    "The parent conversation was deleted".into(),
                ));
            }
        }
    }
    transaction.execute(
        "INSERT INTO activity_records (
            activity_id, state, conversation_id, task_run_id, updated_at, record_json
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(activity_id) DO UPDATE SET
            state = excluded.state,
            conversation_id = excluded.conversation_id,
            task_run_id = excluded.task_run_id,
            updated_at = excluded.updated_at,
            record_json = excluded.record_json",
        params![
            record.activity_id,
            format!("{:?}", record.state).to_ascii_lowercase(),
            record.conversation_id,
            record.task_run_id,
            record.updated_at.to_rfc3339(),
            record_json,
        ],
    )?;
    transaction.execute(
        "INSERT INTO activity_events (
            activity_id, seq, kind, timestamp, event_json
         ) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            event.activity_id,
            event.seq as i64,
            format!("{:?}", event.kind).to_ascii_lowercase(),
            event.timestamp.to_rfc3339(),
            event_json,
        ],
    )?;
    let oldest_retained_seq = event
        .seq
        .saturating_sub(DEFAULT_MAX_EVENTS_PER_ACTIVITY as u64);
    // A delegated conversation is durable history, not just a progress ring.
    // Keep its complete journal on disk; the runtime and each read stay bounded.
    if oldest_retained_seq > 0 && record.owner_tool != "spawn_subagent" {
        transaction.execute(
            "DELETE FROM activity_events WHERE activity_id = ?1 AND seq <= ?2",
            params![event.activity_id, oldest_retained_seq as i64],
        )?;
    }
    transaction.commit()?;
    Ok(())
}

pub(crate) struct LoadedActivityEntries {
    pub entries: HashMap<String, ActivityEntry>,
    pub quarantined: HashSet<String>,
}

/// Isolate malformed historical journals by storage key, without rewriting
/// their evidence or switching new operations to an ephemeral runtime.
pub(crate) fn load_entries(db: &Database) -> Result<LoadedActivityEntries, CoreError> {
    let conn = db.conn();
    // Check the event table even when there is nothing to recover. Database
    // errors must prevent startup, not silently disable durable journaling.
    let mut events = conn.prepare_cached(REPLAY_SQL)?;
    let mut records_stmt = conn.prepare("SELECT activity_id, record_json FROM activity_records")?;
    let records = records_stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut entries = HashMap::new();
    let mut quarantined = HashSet::new();
    for row in records {
        let (id, record_json) = row?;
        let Some(record) = serde_json::from_str::<ActivityRecord>(&record_json)
            .ok()
            .filter(|record| {
                record.activity_id == id
                    && record.last_event_seq > 0
                    && record.last_event_seq < i64::MAX as u64
            })
        else {
            tracing::error!(activity_id=%id, "Quarantined unreadable activity record; original database row retained");
            quarantined.insert(id);
            continue;
        };
        let mut entry = ActivityEntry::new(record);
        entry.verify_replay = entry.record.state.is_terminal();
        // Check unfinished journals before orphan recovery mutates them.
        // Immutable history is checked on its first read.
        if !entry.verify_replay {
            let cursor = entry.record.last_event_seq;
            match read_events(&mut events, &id, cursor, cursor, true) {
                Ok(_) => {}
                Err(CoreError::InvalidInput(_)) => {
                    tracing::error!(activity_id=%id, "Quarantined unreadable activity journal; original database rows retained");
                    quarantined.insert(id);
                    continue;
                }
                Err(error) => return Err(error),
            }
        }
        entries.insert(id, entry);
    }
    Ok(LoadedActivityEntries {
        entries,
        quarantined,
    })
}

const REPLAY_SQL: &str = "SELECT seq,event_json FROM activity_events
                          WHERE activity_id=?1 AND seq>?2 AND seq<=?3 ORDER BY seq";

/// Read the same bounded tail as a live observer. Delegated activity history
/// has an independent, fully paginated reader and is never trimmed here.
pub(super) fn replay(
    db: &Database,
    id: &str,
    cursor: u64,
    after_seq: u64,
    verify: bool,
) -> Result<Vec<ActivityEvent>, CoreError> {
    let conn = db.conn();
    let mut stmt = conn.prepare_cached(REPLAY_SQL)?;
    read_events(&mut stmt, id, cursor, after_seq, verify)
}

fn read_events(
    stmt: &mut rusqlite::Statement<'_>,
    id: &str,
    cursor: u64,
    after_seq: u64,
    verify: bool,
) -> Result<Vec<ActivityEvent>, CoreError> {
    let first = cursor.saturating_sub(DEFAULT_MAX_EVENTS_PER_ACTIVITY as u64);
    // On first access after a restart verify even the part the caller skipped.
    let lower = if verify {
        first
    } else {
        after_seq.clamp(first, cursor)
    };
    let mut rows = stmt.query(params![id, lower, cursor])?;
    let mut events = Vec::with_capacity(cursor.saturating_sub(after_seq.max(lower)) as usize);
    let unreadable = || {
        CoreError::InvalidInput(format!(
            "Activity {id} has an unreadable persisted journal."
        ))
    };
    let mut last = lower;
    while let Some(row) = rows.next()? {
        let seq: u64 = row.get(0)?;
        // Treat an invalid frame like malformed JSON: quarantine only its journal.
        let raw = crate::snapshot_store::json(row.get_ref(1)?)
            .map_err(|_| unreadable())?
            .ok_or_else(unreadable)?;
        let event = serde_json::from_str::<ActivityEvent>(&raw)
            .ok()
            .filter(|event| event.activity_id == id && event.seq == seq && seq == last + 1)
            .ok_or_else(unreadable)?;
        if seq > after_seq {
            events.push(event);
        }
        last = seq;
    }
    if last != cursor {
        return Err(unreadable());
    }
    Ok(events)
}
