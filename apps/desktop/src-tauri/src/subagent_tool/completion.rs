//! Only workers launched by this parent participate. A shared conversation
//! can have other turns, and a completed handle can still have unread output.
use super::*;
use crate::subagent_lifecycle::SubagentWorkerSnapshot;
use nexa_core::tools::DelegationCompletion;

/// A question/checkpoint may rebuild the runtime for the same parent run.
/// Reconcile its pre-existing rows only. New workers use lifecycle notifications.
pub(super) struct Restored {
    db: Database,
    parent: String,
    ids: BTreeSet<String>,
}

impl Restored {
    async fn receipt(
        &self,
        id: &str,
        wait: bool,
        limit: usize,
    ) -> Result<Option<serde_json::Value>, CoreError> {
        let start = tokio::time::Instant::now();
        loop {
            let row = self.db.get_agent_subtask_run(id)?;
            if row.parent_run_id != self.parent {
                return Err(CoreError::InvalidInput("Delegation owner mismatch".into()));
            }
            if row.finished_at.is_some() {
                let run = row.output.as_ref().and_then(|o| o.get("run"));
                let excerpt = |s: &str| truncate_excerpt(s, limit);
                return Ok(Some(serde_json::json!({
                    "workerId": row.label,
                    "name": run.and_then(|r| r["name"].as_str())
                        .or_else(|| row.input.as_ref().and_then(|input| input["name"].as_str())),
                    "status": row.status,
                    "result": run.and_then(|r| r["result"].as_str()).map(excerpt),
                    "error": row.error_message.as_deref().map(excerpt),
                    "candidateId": run.and_then(|r| r.pointer("/candidate/id")).and_then(|v| v.as_str()),
                    "restored": true,
                })));
            }
            if !wait {
                return Ok(None);
            }
            // The old parent has been retired. A crash can strand a row
            // forever. Never claim success or rerun the operation on timeout.
            if start.elapsed() >= Duration::from_secs(5) {
                return Err(CoreError::RecoveryRequired {
                    message: "A previous worker has no terminal receipt yet. Check the task history before resuming.".into(),
                    action_reconciliation: true,
                });
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
}

impl WorkerHandleOwner {
    pub(super) fn restore(
        &self,
        db: &Database,
        parent: &str,
        conversation: &str,
    ) -> Result<(), CoreError> {
        if self.restored.get().is_some() {
            return Ok(());
        }
        if db.get_agent_task_run(parent)?.conversation_id != conversation {
            return Err(CoreError::InvalidInput("Delegation owner mismatch".into()));
        }
        let ids: BTreeSet<_> = db
            .list_agent_subtask_runs(parent)?
            .into_iter()
            .filter(|row| {
                row.input
                    .as_ref()
                    .is_some_and(|v| v["kind"] == "subagent_run")
            })
            .map(|row| row.id)
            .collect();
        let restored = self.restored.get_or_init(|| Restored {
            db: db.clone(),
            parent: parent.into(),
            ids,
        });
        self.pending().extend(restored.ids.iter().cloned());
        Ok(())
    }

    fn pending(&self) -> std::sync::MutexGuard<'_, BTreeSet<String>> {
        self.uncollected.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn track(&self, id: &str) {
        self.pending().insert(id.to_owned());
    }

    pub(super) fn delivered(&self, ids: &[String]) {
        let mut pending = self.pending();
        for id in ids {
            pending.remove(id);
        }
    }
}

// Never include the worker's raw tool calls, thinking, inputs or context.
pub(super) fn receipt(worker: &SubagentWorkerSnapshot, limit: usize) -> serde_json::Value {
    let clip = |value: &str| truncate_excerpt(value, limit);
    let field = |path: &str| worker.result.as_ref()?.pointer(path)?.as_str().map(clip);
    serde_json::json!({
        "agentId": worker.agent_id,
        "status": worker.status,
        "name": worker.name,
        "workerId": field("/id"),
        "result": field("/result"),
        "candidateId": field("/candidate/id"),
        "error": worker.error_message.as_deref().map(clip),
        "reconciliationRequired": worker.result.as_ref()
            .and_then(|r| r.pointer("/recoveryRequired/actionReconciliation"))
            .and_then(serde_json::Value::as_bool).unwrap_or(false),
    })
}

#[async_trait]
impl DelegationCompletion for WorkerHandleOwner {
    fn started(&self) -> bool {
        !self
            .ids
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
            || self.restored.get().is_some_and(|r| !r.ids.is_empty())
    }

    fn outstanding(&self) -> bool {
        !self.pending().is_empty()
    }

    fn interrupt_wait(&self) {
        // Only the current owner's live workers can be signalled. A sibling
        // turn can share the lifecycle and restored rows are evidence only.
        let pending = self.pending().clone();
        for id in pending {
            if self.restored.get().is_some_and(|old| old.ids.contains(&id)) {
                continue;
            }
            if let Err(error) = self.lifecycle.cancel(&id) {
                warn!("Unable to interrupt delegated worker {id}: {error}");
            }
        }
    }

    async fn collect(&self, wait: bool) -> Result<Vec<serde_json::Value>, CoreError> {
        let ids: Vec<_> = self.pending().iter().cloned().collect();
        let limit = (32_768 / ids.len().max(1)).clamp(512, 8192);
        let mut ready = Vec::new();
        for id in ids {
            if let Some(restored) = self.restored.get().filter(|r| r.ids.contains(&id)) {
                if let Some(result) = restored.receipt(&id, wait, limit).await? {
                    ready.push((id, result));
                }
                continue;
            }
            let mut worker = self.lifecycle.snapshot(&id)?;
            while wait && !worker.status.is_terminal() {
                // Timeouts are wakeups, never proof that work completed.
                worker = self
                    .lifecycle
                    .wait(&id, Duration::from_secs(30))
                    .await?
                    .worker;
            }
            if worker.status.is_terminal() {
                ready.push((id, receipt(&worker, limit)));
            }
        }
        // Commit only when the entire read succeeded. A steering interrupt
        // may drop the wait future between any two worker completions.
        let mut pending = self.pending();
        Ok(ready
            .into_iter()
            .filter_map(|(id, result)| pending.remove(&id).then_some(result))
            .collect())
    }
}
