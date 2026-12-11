//! Durable observation text is independent of the lossy UI broadcast. Revision
//! coalescing happens at publication time, before the rolling window can evict a row.
use super::{LiveEntry, LiveRecord, LiveSessionManager, LiveSnapshot, Session, MAX_ENTRIES};
use crate::db_executor::DatabaseExecutor;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{watch, Notify};

pub(super) type Batch = HashMap<String, (u64, LiveEntry)>;
const MAX_PENDING: usize = 4 * MAX_ENTRIES;

pub(super) struct Journal {
    pending: Mutex<Batch>,
    pub(super) wake: Notify,
    done: watch::Sender<Option<Result<(), String>>>,
}

impl Default for Journal {
    fn default() -> Self {
        Self {
            pending: Mutex::default(),
            wake: Notify::new(),
            done: watch::channel(None).0,
        }
    }
}

impl Journal {
    pub(super) fn queue(&self, ordinal: u64, entry: &LiveEntry) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        // A blocked disk must never block the microphone or grow memory without bound.
        // The header counts all expected rows, so any lost prefix is visible on read.
        if pending.len() >= MAX_PENDING && !pending.contains_key(&entry.id) {
            return;
        }
        let previous = pending.insert(entry.id.clone(), (ordinal, entry.clone()));
        if previous.is_none() && pending.len().is_multiple_of(64) {
            self.wake.notify_one();
        }
    }

    pub(super) async fn finish(&self) -> Result<(), String> {
        let mut done = self.done.subscribe();
        let completed =
            tokio::time::timeout(Duration::from_secs(20), done.wait_for(Option::is_some))
                .await
                .map_err(|_| "Timed out saving the Live transcript. Check history before closing.")?
                .map_err(|_| "Live archive writer stopped")?
                .clone();
        completed.expect("waited for the archive result")
    }
}

pub(super) async fn run(session: Arc<Session>, db: DatabaseExecutor) {
    let journal = session.archive.as_ref().expect("archive writer installed");
    let mut warned = false;
    loop {
        let forced = tokio::select! {
            _ = journal.wake.notified() => true,
            _ = tokio::time::sleep(Duration::from_secs(1)) => false,
        };
        let (mut snapshot, mut batch) = {
            // Same lock order as Session::entry. The metadata and changed rows
            // describe exactly the same revision, including a concurrent stop.
            let state = session.snapshot.lock().unwrap_or_else(|e| e.into_inner());
            let mut pending = journal.pending.lock().unwrap_or_else(|e| e.into_inner());
            if !forced && pending.is_empty() && !state.phase.is_terminal() {
                continue;
            }
            (state.clone(), std::mem::take(&mut *pending))
        };
        let terminal = snapshot.phase.is_terminal();
        let saturated = batch.len() >= MAX_PENDING;
        if terminal || saturated {
            for (i, entry) in snapshot.entries.iter().enumerate() {
                batch.insert(
                    entry.id.clone(),
                    (snapshot.metrics.omitted_entries + i as u64, entry.clone()),
                );
            }
        }
        snapshot.metrics.omitted_entries += snapshot.entries.len() as u64;
        snapshot.entries.clear();
        let snapshot = Arc::new(snapshot);
        let batch = Arc::new(batch);
        // A terminal batch has no later checkpoint to retry it. Keep the
        // original header and rows together and release the SQLite lane
        // between attempts. Tombstones always win over a delayed write.
        let save = || {
            let owner = session.owner.clone();
            let header = snapshot.clone();
            let writes = batch.clone();
            db.write_control(move |db| db.save_live_batch(&owner, &header, &writes))
        };
        let mut result = save().await;
        if terminal {
            for delay in [250, 750] {
                if matches!(result, Ok(_) | Err(crate::error::CoreError::NotFound(_))) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(delay)).await;
                result = save().await;
            }
            journal
                .done
                .send_replace(Some(result.map(|_| ()).map_err(|e| {
                    format!(
                        "The final transcript could not be saved. History may be incomplete. {e}"
                    )
                })));
            break;
        }
        if let Err(error) = result {
            // Keep the newest revision per entry while retrying the failed batch.
            {
                let mut pending = journal.pending.lock().unwrap_or_else(|e| e.into_inner());
                for (id, value) in batch.iter() {
                    if pending.len() >= MAX_PENDING {
                        break;
                    }
                    pending.entry(id.clone()).or_insert_with(|| value.clone());
                }
            }
            if !warned {
                tracing::warn!(%error, "Live archive checkpoint failed");
                session.entry("archive:warning", "notice", "The transcript could not be saved. Retrying locally. Check the recording for gaps.", false, true);
                warned = true;
            }
        } else {
            if saturated {
                session.entry("archive:backlog", "notice", "Storage fell behind the incoming transcript. Check the saved record for missing entries.", false, true);
            }
            warned = false;
        }
    }
}

impl LiveSessionManager {
    /// Stop returns the entire committed meeting, whereas periodic snapshots stay small.
    pub async fn stop_and_archive(
        &self,
        db: &DatabaseExecutor,
        owner: &str,
        id: &str,
    ) -> Result<LiveSnapshot, String> {
        let session = self.session(owner, id)?;
        let snapshot = self.stop(owner, id).await?;
        let owner = owner.to_owned();
        if let Some(journal) = &session.archive {
            journal.finish().await?;
            let id = id.to_owned();
            return db
                .read_control(move |db| db.load_live_record(&owner, &id))
                .await
                .map(|row| row.value.snapshot)
                .map_err(|e| e.to_string());
        }
        let record = LiveRecord {
            snapshot: snapshot.clone(),
            summary: None,
        };
        db.write_control(move |db| db.save_live_record(&owner, &record))
            .await
            .map_err(|e| e.to_string())?;
        Ok(snapshot)
    }
}
