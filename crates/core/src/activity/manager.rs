use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, Notify};

use super::event_log::{ActivityEntry, DEFAULT_MAX_EVENTS_PER_ACTIVITY};
use super::persistence::{load_entries, persist_transition, replay};
use super::{ActivityEvent, ActivityEventKind, ActivityRecord, ActivitySpec, ActivityState};
use crate::db::Database;
use crate::error::CoreError;

pub const MAX_OBSERVE_QUANTUM: Duration = Duration::from_millis(2_500);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityObservation {
    pub record: ActivityRecord,
    pub cursor: u64,
    pub events: Vec<ActivityEvent>,
    pub timed_out: bool,
}

struct ActivityRuntimeInner {
    entries: Mutex<HashMap<String, ActivityEntry>>,
    quarantined: HashSet<String>,
    notify: Notify,
    events: broadcast::Sender<ActivityEvent>,
    database: Option<Database>,
    max_events_per_activity: usize,
}

fn persistent_runtimes() -> &'static Mutex<HashMap<PathBuf, Weak<ActivityRuntimeInner>>> {
    static RUNTIMES: OnceLock<Mutex<HashMap<PathBuf, Weak<ActivityRuntimeInner>>>> =
        OnceLock::new();
    RUNTIMES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn persistent_runtime_key(database: &Database) -> Option<PathBuf> {
    database.db_path().map(|path| {
        std::fs::canonicalize(path).unwrap_or_else(|_| {
            if path.is_absolute() {
                path.to_path_buf()
            } else {
                std::env::current_dir().unwrap_or_default().join(path)
            }
        })
    })
}

#[derive(Clone)]
pub struct ActivityRuntime {
    inner: Arc<ActivityRuntimeInner>,
    tool_dispatch_id: Option<String>,
}

impl Default for ActivityRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl ActivityRuntime {
    pub fn new() -> Self {
        let (events, _) = broadcast::channel(512);
        Self {
            inner: Arc::new(ActivityRuntimeInner {
                entries: Mutex::new(HashMap::new()),
                quarantined: HashSet::new(),
                notify: Notify::new(),
                events,
                database: None,
                max_events_per_activity: DEFAULT_MAX_EVENTS_PER_ACTIVITY,
            }),
            tool_dispatch_id: None,
        }
    }

    /// Share the journal while tagging newly started activities with the exact
    /// executor invocation. Provider call IDs and adapter session IDs are not
    /// unique across parallel workers and must not be used for this routing.
    pub(crate) fn for_tool_dispatch(&self, dispatch_id: String) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            tool_dispatch_id: Some(dispatch_id),
        }
    }

    pub fn is_persistent(&self) -> bool {
        self.inner.database.is_some()
    }

    fn ensure_readable(&self, activity_id: &str) -> Result<(), CoreError> {
        if self.inner.quarantined.contains(activity_id) {
            return Err(CoreError::InvalidInput(format!("Activity {activity_id} has an unreadable persisted journal. Its original rows are retained; repair the journal before reusing this activity ID.")));
        }
        Ok(())
    }

    pub fn with_database(database: Database) -> Result<Self, CoreError> {
        let runtime_key = persistent_runtime_key(&database);
        let mut runtime_cache = runtime_key
            .as_ref()
            .map(|_| match persistent_runtimes().lock() {
                Ok(cache) => cache,
                Err(poisoned) => {
                    tracing::error!(
                        "Persistent Activity Runtime cache was poisoned; recovering inner state"
                    );
                    poisoned.into_inner()
                }
            });
        if let (Some(key), Some(cache)) = (runtime_key.as_ref(), runtime_cache.as_ref()) {
            if let Some(inner) = cache.get(key).and_then(Weak::upgrade) {
                return Ok(Self {
                    inner,
                    tool_dispatch_id: None,
                });
            }
        }

        let loaded = load_entries(&database)?;
        let (events, _) = broadcast::channel(512);
        let runtime = Self {
            inner: Arc::new(ActivityRuntimeInner {
                entries: Mutex::new(loaded.entries),
                quarantined: loaded.quarantined,
                notify: Notify::new(),
                events,
                database: Some(database),
                max_events_per_activity: DEFAULT_MAX_EVENTS_PER_ACTIVITY,
            }),
            tool_dispatch_id: None,
        };
        runtime.mark_unfinished_as_orphaned()?;
        if let (Some(key), Some(cache)) = (runtime_key, runtime_cache.as_mut()) {
            cache.retain(|_, weak| weak.strong_count() > 0);
            cache.insert(key, Arc::downgrade(&runtime.inner));
        }
        Ok(runtime)
    }

    pub fn start(&self, spec: ActivitySpec) -> Result<ActivityRecord, CoreError> {
        self.ensure_readable(&spec.activity_id)?;
        if spec.activity_id.trim().is_empty() {
            return Err(CoreError::InvalidInput(
                "activity_id cannot be empty".to_string(),
            ));
        }
        let now = Utc::now();
        let mut record = ActivityRecord::from_spec(spec, now);
        let event = ActivityEvent {
            activity_id: record.activity_id.clone(),
            seq: 1,
            timestamp: now,
            kind: ActivityEventKind::Started,
            payload: serde_json::json!({
                "state": record.state,
                "surface": record.surface,
                "ownerTool": record.owner_tool,
                "sessionId": record.session_id,
                "conversationId": record.conversation_id,
                "turnId": record.turn_id,
                "taskRunId": record.task_run_id,
                "toolDispatchId": self.tool_dispatch_id,
            }),
        };
        let mut entry = ActivityEntry::new(record.clone());
        entry.push(event.clone(), self.inner.max_events_per_activity);
        record = entry.record.clone();
        {
            let mut entries = self.entries();
            if entries.contains_key(&record.activity_id) {
                return Err(CoreError::InvalidInput(format!(
                    "Activity '{}' already exists.",
                    record.activity_id
                )));
            }
            self.persist(&record, &event)?;
            entries.insert(record.activity_id.clone(), entry);
        }
        let _ = self.inner.events.send(event);
        self.inner.notify.notify_waiters();
        tracing::info!(
            target: "activity.runtime",
            activity_id = %record.activity_id,
            surface = ?record.surface,
            state = ?record.state,
            owner_tool = %record.owner_tool,
            cursor = record.last_event_seq,
            "activity started"
        );
        Ok(record)
    }

    pub fn append(
        &self,
        activity_id: &str,
        kind: ActivityEventKind,
        payload: serde_json::Value,
    ) -> Result<ActivityEvent, CoreError> {
        self.ensure_readable(activity_id)?;
        let (record, event) = {
            let mut entries = self.entries();
            let entry = entries
                .get_mut(activity_id)
                .ok_or_else(|| CoreError::NotFound(format!("Activity {activity_id}")))?;
            if entry.record.state.is_terminal() {
                return Err(CoreError::InvalidInput(format!(
                    "Activity '{activity_id}' is already {:?}.",
                    entry.record.state
                )));
            }
            let event = ActivityEvent {
                activity_id: activity_id.to_string(),
                seq: entry.record.last_event_seq.saturating_add(1),
                timestamp: Utc::now(),
                kind,
                payload,
            };
            let mut record = entry.record.clone();
            record.last_event_seq = event.seq;
            record.updated_at = event.timestamp;
            self.persist(&record, &event)?;
            entry.push(event.clone(), self.inner.max_events_per_activity);
            (record, event)
        };
        let _ = self.inner.events.send(event.clone());
        self.inner.notify.notify_waiters();
        tracing::debug!(
            target: "activity.runtime",
            activity_id = %record.activity_id,
            event_kind = ?event.kind,
            cursor = event.seq,
            state = ?record.state,
            "activity event appended"
        );
        Ok(event)
    }

    pub fn transition(
        &self,
        activity_id: &str,
        state: ActivityState,
        payload: serde_json::Value,
    ) -> Result<ActivityEvent, CoreError> {
        self.ensure_readable(activity_id)?;
        let (record, event) = {
            let mut entries = self.entries();
            let entry = entries
                .get_mut(activity_id)
                .ok_or_else(|| CoreError::NotFound(format!("Activity {activity_id}")))?;
            if entry.record.state.is_terminal() {
                return Err(CoreError::InvalidInput(format!(
                    "Activity '{activity_id}' is already {:?}.",
                    entry.record.state
                )));
            }
            let now = Utc::now();
            let mut record = entry.record.clone();
            record.state = state;
            record.completed_at = state.is_terminal().then_some(now);
            let kind = match state {
                ActivityState::Completed => ActivityEventKind::Completed,
                ActivityState::Failed => ActivityEventKind::Failed,
                ActivityState::Cancelled => ActivityEventKind::Cancelled,
                ActivityState::Superseded => ActivityEventKind::Superseded,
                ActivityState::TimedOut => ActivityEventKind::TimedOut,
                _ => ActivityEventKind::StateChanged,
            };
            let event = ActivityEvent {
                activity_id: activity_id.to_string(),
                seq: entry.record.last_event_seq.saturating_add(1),
                timestamp: now,
                kind,
                payload: serde_json::json!({
                    "state": state,
                    "detail": payload,
                }),
            };
            record.last_event_seq = event.seq;
            record.updated_at = event.timestamp;
            self.persist(&record, &event)?;
            entry.record = record.clone();
            if state.is_terminal() && self.is_persistent() {
                // Free both payloads and ring capacity only after SQLite commits.
                entry.events = Default::default();
            } else {
                entry.push(event.clone(), self.inner.max_events_per_activity);
            }
            (record, event)
        };
        let _ = self.inner.events.send(event.clone());
        self.inner.notify.notify_waiters();
        tracing::info!(
            target: "activity.runtime",
            activity_id = %record.activity_id,
            state = ?record.state,
            cursor = event.seq,
            elapsed_ms = (record.updated_at - record.started_at).num_milliseconds(),
            "activity state changed"
        );
        Ok(event)
    }

    pub fn get(&self, activity_id: &str) -> Option<ActivityRecord> {
        let record = {
            let entries = self.entries();
            let entry = entries.get(activity_id)?;
            if !entry.verify_replay {
                return Some(entry.record.clone());
            }
            entry.record.clone()
        };
        // A malformed recovered journal must not expose even a valid header
        // as a usable activity. Never hold the entries lock across this read.
        let db = self.inner.database.as_ref()?;
        let cursor = record.last_event_seq;
        if let Err(error) = replay(db, activity_id, cursor, cursor, true) {
            tracing::error!(%activity_id, %error, "Could not validate stored activity");
            return None;
        }
        self.mark_verified(activity_id);
        Some(record)
    }

    fn mark_verified(&self, activity_id: &str) {
        if let Some(entry) = self.entries().get_mut(activity_id) {
            entry.verify_replay = false;
        }
    }

    pub fn list(&self) -> Vec<ActivityRecord> {
        let ids = self.entries().keys().cloned().collect::<Vec<_>>();
        let mut records = ids.iter().filter_map(|id| self.get(id)).collect::<Vec<_>>();
        records.sort_by_key(|record| record.started_at);
        records
    }

    /// Stop/reconciliation must also discover unreadable receipts. These
    /// headers only select candidates. Inspect the evidence with observe().
    pub fn turn_headers(&self, turn_id: &str) -> Vec<ActivityRecord> {
        let mut records = self
            .entries()
            .values()
            .filter(|entry| entry.record.turn_id.as_deref() == Some(turn_id))
            .map(|entry| entry.record.clone())
            .collect::<Vec<_>>();
        records.sort_by_key(|record| record.started_at);
        records
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ActivityEvent> {
        self.inner.events.subscribe()
    }

    /// Wait for cancellation or another terminal transition without polling
    /// the journal or cloning unrelated activity output.
    pub async fn wait_for_terminal_state(&self, activity_id: &str) -> Option<ActivityState> {
        loop {
            let changed = self.inner.notify.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let state = self.entries().get(activity_id)?.record.state;
            if state.is_terminal() {
                // Preserve the normal verification boundary for recovered records.
                return self.get(activity_id).map(|record| record.state);
            }
            changed.await;
        }
    }

    pub async fn observe(
        &self,
        activity_id: &str,
        after_seq: u64,
        wait_up_to: Duration,
    ) -> Result<ActivityObservation, CoreError> {
        let wait_up_to = wait_up_to.min(MAX_OBSERVE_QUANTUM);
        self.wait(activity_id, after_seq, wait_up_to, false).await
    }

    /// Keep one cancellable tool call attached to a build through intermediate
    /// output. Broadcast progress still reaches the UI while this future waits.
    pub async fn wait_for_completion(
        &self,
        activity_id: &str,
        after_seq: u64,
        wait_up_to: Duration,
    ) -> Result<ActivityObservation, CoreError> {
        self.wait(
            activity_id,
            after_seq,
            wait_up_to.min(Duration::from_secs(60)),
            true,
        )
        .await
    }

    async fn wait(
        &self,
        activity_id: &str,
        after_seq: u64,
        wait_up_to: Duration,
        completion: bool,
    ) -> Result<ActivityObservation, CoreError> {
        self.ensure_readable(activity_id)?;
        let deadline = tokio::time::Instant::now() + wait_up_to;
        let (db, record, verify) = loop {
            let notified = self.inner.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            // The notifier is shared by all activities. Check only the header
            // on a wake and copy the requested output once, at return time.
            {
                let entries = self.entries();
                let entry = entries
                    .get(activity_id)
                    .ok_or_else(|| CoreError::NotFound(format!("Activity {activity_id}")))?;
                let cursor = entry.record.last_event_seq;
                let terminal = entry.record.state.is_terminal();
                let ready =
                    terminal || (!completion && (wait_up_to.is_zero() || cursor > after_seq));
                if ready || tokio::time::Instant::now() >= deadline {
                    if let Some(db) = &self.inner.database {
                        if terminal && (entry.verify_replay || after_seq < cursor) {
                            break (db.clone(), entry.record.clone(), entry.verify_replay);
                        }
                    }
                    return Ok(ActivityObservation {
                        record: entry.record.clone(),
                        cursor,
                        events: entry.events_after(after_seq),
                        timed_out: !ready,
                    });
                }
            }
            let _ = tokio::time::timeout_at(deadline, &mut notified).await;
        };
        let cursor = record.last_event_seq;
        let id = activity_id.to_owned();
        // Never hold the shared activity lock or block an async worker on
        // historical output. Terminal snapshots are immutable.
        let events =
            tokio::task::spawn_blocking(move || replay(&db, &id, cursor, after_seq, verify))
                .await
                .map_err(|e| CoreError::Internal(e.to_string()))??;
        if verify {
            self.mark_verified(activity_id);
        }
        Ok(ActivityObservation {
            record,
            cursor,
            events,
            timed_out: false,
        })
    }

    fn mark_unfinished_as_orphaned(&self) -> Result<(), CoreError> {
        let activity_ids = self
            .entries()
            .values()
            .filter(|entry| !entry.record.state.is_terminal())
            .map(|entry| entry.record.activity_id.clone())
            .collect::<Vec<_>>();
        for activity_id in activity_ids {
            self.transition(
                &activity_id,
                ActivityState::Orphaned,
                serde_json::json!({
                    "reason": "application_restarted_without_a_recoverable_adapter",
                }),
            )?;
        }
        Ok(())
    }

    fn persist(&self, record: &ActivityRecord, event: &ActivityEvent) -> Result<(), CoreError> {
        if let Some(database) = &self.inner.database {
            persist_transition(database, record, event)?;
        }
        Ok(())
    }

    fn entries(&self) -> MutexGuard<'_, HashMap<String, ActivityEntry>> {
        match self.inner.entries.lock() {
            Ok(entries) => entries,
            Err(poisoned) => {
                tracing::error!("Activity Runtime mutex was poisoned; recovering inner state");
                poisoned.into_inner()
            }
        }
    }

    #[cfg(test)]
    pub(super) fn resident_events(&self) -> usize {
        self.entries()
            .values()
            .map(|entry| entry.events.capacity())
            .sum()
    }
}
