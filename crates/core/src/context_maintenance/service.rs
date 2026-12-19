use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::activity::{
    ActivityEventKind, ActivityObservation, ActivityRuntime, ActivitySpec, ActivityState,
    ActivitySurface,
};
use crate::context_history::{ContextHistoryArchive, ContextManagementMode};
use crate::conversation::memory::estimate_tokens_for_model;
use crate::conversation::summarizer::{
    prepare_summary_input, summarize_prepared_with_controls, ControlledSummarization,
    SummarizationControlPolicy,
};
use crate::db_executor::{DatabaseExecutionMetrics, DatabaseExecutor};
use crate::error::CoreError;

use super::model::{
    ContextCheckpointInput, ContextCompactionHandle, ContextCompactionJob, ContextCompactionPhase,
    ContextCompactionResult,
};
use super::planner::{plan_compaction, PlanOutcome};
use super::store::{commit_context_checkpoint, load_compaction_snapshot, CommitOutcome};

const OWNER: &str = "context_compaction";

#[derive(Clone)]
pub struct ContextCompactionService {
    inner: Arc<ContextCompactionServiceInner>,
}

struct ContextCompactionServiceInner {
    database: DatabaseExecutor,
    activities: ActivityRuntime,
    active: Mutex<HashMap<String, ActiveCompaction>>,
}

struct ActiveCompaction {
    operation_id: String,
    cancellation: CancellationToken,
}

impl ContextCompactionService {
    pub fn new(database: DatabaseExecutor, activities: ActivityRuntime) -> Self {
        Self {
            inner: Arc::new(ContextCompactionServiceInner {
                database,
                activities,
                active: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub fn activities(&self) -> &ActivityRuntime {
        &self.inner.activities
    }

    pub async fn start(
        &self,
        job: ContextCompactionJob,
    ) -> Result<ContextCompactionHandle, CoreError> {
        self.start_with_live_target(job, None).await
    }

    pub async fn start_with_live_target(
        &self,
        mut job: ContextCompactionJob,
        live_target: Option<tokio::sync::mpsc::UnboundedSender<crate::agent::AgentSteeringMessage>>,
    ) -> Result<ContextCompactionHandle, CoreError> {
        if live_target.is_some() && !job.mode.uses_history() {
            return Err(CoreError::InvalidInput(
                "Live Fork requires history mode".into(),
            ));
        }
        job.request.policy = job.request.policy.normalized();
        if job.request.conversation_id.trim().is_empty() {
            return Err(CoreError::InvalidInput(
                "conversation_id cannot be empty".to_string(),
            ));
        }
        if job.request.idempotency_key.trim().is_empty() {
            return Err(CoreError::InvalidInput(
                "idempotency_key cannot be empty".to_string(),
            ));
        }
        let operation_id = operation_id(&job.request.conversation_id, &job.request.idempotency_key);
        if let Some(existing) = self.inner.activities.get(&operation_id) {
            return Ok(ContextCompactionHandle {
                operation_id,
                conversation_id: job.request.conversation_id,
                snapshot_version: job.snapshot_version,
                state: existing.state,
                phase: ContextCompactionPhase::Queued,
            });
        }

        let cancellation = CancellationToken::new();
        {
            let mut active = self.inner.active.lock().await;
            if let Some(existing) = active.get(&job.request.conversation_id) {
                return Err(CoreError::InvalidInput(format!(
                    "Conversation already has active context operation {}",
                    existing.operation_id
                )));
            }
            active.insert(
                job.request.conversation_id.clone(),
                ActiveCompaction {
                    operation_id: operation_id.clone(),
                    cancellation: cancellation.clone(),
                },
            );
        }

        let spec = ActivitySpec::new(ActivitySurface::Maintenance, OWNER)
            .with_activity_id(&operation_id)
            .with_session_id(&job.request.conversation_id)
            .with_conversation_id(&job.request.conversation_id);
        if let Err(error) = self.inner.activities.start(spec) {
            self.release(&job.request.conversation_id, &operation_id)
                .await;
            return Err(error);
        }
        self.progress(
            &operation_id,
            ContextCompactionPhase::Queued,
            0.0,
            serde_json::json!({ "eventKind": "operationStarted" }),
        )?;

        let service = self.clone();
        let operation_id_for_task = operation_id.clone();
        let conversation_id_for_task = job.request.conversation_id.clone();
        let conversation_id_for_handle = job.request.conversation_id.clone();
        let snapshot_version_for_handle = job.snapshot_version.clone();
        tokio::spawn(async move {
            let result = if let Some(target) = live_target {
                service
                    .run_live_fork(&operation_id_for_task, cancellation, job, target)
                    .await
            } else {
                service.run(&operation_id_for_task, cancellation, job).await
            };
            service
                .finish(&operation_id_for_task, result)
                .unwrap_or_else(|error| {
                    tracing::error!(
                        operation_id = %operation_id_for_task,
                        "Failed to finalize context compaction: {error}"
                    );
                });
            service
                .release(&conversation_id_for_task, &operation_id_for_task)
                .await;
        });

        Ok(ContextCompactionHandle {
            operation_id,
            conversation_id: conversation_id_for_handle,
            snapshot_version: snapshot_version_for_handle,
            state: ActivityState::Running,
            phase: ContextCompactionPhase::Queued,
        })
    }

    async fn run_live_fork(
        &self,
        operation_id: &str,
        cancellation: CancellationToken,
        job: ContextCompactionJob,
        target: tokio::sync::mpsc::UnboundedSender<crate::agent::AgentSteeringMessage>,
    ) -> Result<ContextCompactionResult, OperationError> {
        self.progress(
            operation_id,
            ContextCompactionPhase::WaitingForBoundary,
            0.0,
            serde_json::json!({"eventKind": "operationProgress"}),
        )?;
        let (request, mut completed) = super::live::ContextForkRequest::new(
            operation_id.to_string(),
            self.inner.activities.clone(),
            cancellation.clone(),
        );
        let admission = Arc::clone(&request.admission);
        if target
            .send(crate::agent::AgentSteeringMessage::fork(request))
            .is_ok()
        {
            let result = tokio::select! {
                biased;
                result = &mut completed => result,
                _ = cancellation.cancelled() => {
                    if admission.cancel_if_queued() {
                        return Err(CoreError::Cancelled("Fork cancelled while waiting for a safe boundary".into()).into());
                    }
                    // Once the executor owns the boundary, only its commit
                    // acknowledgement may decide cancelled versus completed.
                    completed.await
                },
            };
            if let Ok(result) = result {
                return result.map_err(Into::into);
            }
        }
        // The turn may finish between UI click and queue admission. Wait for
        // its durable finalization, then use the same offline operation. No
        // live projection is ever replaced from this service worker.
        loop {
            ensure_not_cancelled(&cancellation)?;
            let conversation_id = job.request.conversation_id.clone();
            let active = self
                .inner
                .database
                .read(move |db| db.conversation_has_active_agent_task_run(&conversation_id))
                .await?
                .value;
            if !active {
                break;
            }
            tokio::select! {
                _ = cancellation.cancelled() => ensure_not_cancelled(&cancellation)?,
                _ = tokio::time::sleep(Duration::from_millis(100)) => {},
            }
        }
        self.run(operation_id, cancellation, job).await
    }

    pub async fn cancel(&self, operation_id: &str, reason: &str) -> Result<(), CoreError> {
        let active = self.inner.active.lock().await;
        let Some(operation) = active
            .values()
            .find(|operation| operation.operation_id == operation_id)
        else {
            let record = self
                .inner
                .activities
                .get(operation_id)
                .ok_or_else(|| CoreError::NotFound(format!("Operation {operation_id}")))?;
            return if record.state.is_terminal() {
                Ok(())
            } else {
                Err(CoreError::InvalidInput(
                    "Operation is not owned by this process".to_string(),
                ))
            };
        };
        self.inner.activities.transition(
            operation_id,
            ActivityState::Cancelling,
            serde_json::json!({ "reason": reason, "eventKind": "cancellationRequested" }),
        )?;
        operation.cancellation.cancel();
        Ok(())
    }

    pub async fn observe(
        &self,
        operation_id: &str,
        after_seq: u64,
        wait_up_to: Duration,
    ) -> Result<ActivityObservation, CoreError> {
        self.inner
            .activities
            .observe(operation_id, after_seq, wait_up_to)
            .await
    }

    async fn run(
        &self,
        operation_id: &str,
        cancellation: CancellationToken,
        job: ContextCompactionJob,
    ) -> Result<ContextCompactionResult, OperationError> {
        let lease_cancel = cancellation.clone();
        let lease = self
            .inner
            .database
            .read(move |db| db.privacy_lease(&lease_cancel))
            .await?
            .value;
        tokio::select! {
            biased;
            _ = lease.cancelled() => Err(CoreError::Cancelled("Privacy settings changed during compaction".into()).into()),
            result = lease.scope(self.run_current(operation_id, cancellation, job, &lease.policy)) => result,
        }
    }

    async fn run_current(
        &self,
        operation_id: &str,
        cancellation: CancellationToken,
        job: ContextCompactionJob,
        privacy: &crate::privacy::ChatPrivacyPolicy,
    ) -> Result<ContextCompactionResult, OperationError> {
        let started = Instant::now();
        let deadline = started + Duration::from_millis(job.request.policy.total_deadline_ms);
        self.progress(
            operation_id,
            ContextCompactionPhase::Planning,
            0.1,
            serde_json::json!({ "eventKind": "operationProgress" }),
        )?;
        let conversation_id = job.request.conversation_id.clone();
        let loaded = self
            .inner
            .database
            .read(move |database| {
                if database.conversation_has_active_agent_task_run(&conversation_id)? {
                    return Err(CoreError::InvalidInput(
                        "Wait for the active response to finish before compacting this conversation"
                            .to_string(),
                    ));
                }
                load_compaction_snapshot(database, &conversation_id)
            })
            .await?;
        self.database_metrics(operation_id, "compact.load_history", loaded.metrics)?;
        ensure_not_cancelled(&cancellation)?;

        let model_for_plan = job.model.clone();
        let context_window = job.context_window;
        let max_response_tokens = job.max_response_tokens;
        let mode = job.mode;
        let current_handoff = if mode.uses_history() && loaded.value.fresh_handoff_is_current {
            let conversation_id = job.request.conversation_id.clone();
            let projection = self
                .inner
                .database
                .read(move |db| super::store::load_context_projection(db, &conversation_id))
                .await?
                .value;
            projection.projected.then_some(projection.messages)
        } else {
            None
        };
        let plan_started = Instant::now();
        let plan = tokio::task::spawn_blocking(move || {
            if let Some(messages) = current_handoff {
                return PlanOutcome::Noop {
                    messages_before: messages.len(),
                    tokens_before: messages
                        .iter()
                        .map(|message| {
                            crate::conversation::memory::estimate_tokens_for_model(
                                &model_for_plan,
                                &message.content,
                            )
                        })
                        .fold(0_u32, u32::saturating_add),
                };
            }
            plan_compaction(
                loaded.value.messages,
                &model_for_plan,
                context_window,
                max_response_tokens,
                loaded.value.checkpoint_generation,
                mode,
            )
        })
        .await
        .map_err(|error| CoreError::Internal(format!("Compaction planner failed: {error}")))?;
        self.progress(
            operation_id,
            ContextCompactionPhase::Planning,
            0.3,
            serde_json::json!({
                "eventKind": "operationProgress",
                "span": "compact.plan_boundary",
                "elapsedMs": duration_ms(plan_started.elapsed()),
            }),
        )?;
        ensure_not_cancelled(&cancellation)?;

        let PlanOutcome::Planned(plan) = plan else {
            let PlanOutcome::Noop {
                messages_before,
                tokens_before,
            } = plan
            else {
                unreachable!()
            };
            return Ok(ContextCompactionResult {
                conversation_id: job.request.conversation_id,
                checkpoint_id: None,
                messages_before,
                messages_after: messages_before,
                tokens_before,
                tokens_after: tokens_before,
                evicted_messages: 0,
                summary_kind: "unchanged".to_string(),
                fallback_reason: None,
            });
        };

        let (checkpoint_text, usage, summary_kind, fallback_reason, history_archive) = if job
            .mode
            .uses_history()
        {
            let conversation_id = job.request.conversation_id.clone();
            let notes = self
                .inner
                .database
                .read(move |db| db.get_agent_scratchpad(&conversation_id))
                .await?
                .value;
            let archive = ContextHistoryArchive::prepare_with_image_flags(
                privacy,
                &job.request.conversation_id,
                None,
                &plan.summary_messages,
                notes
                    .as_ref()
                    .map(|notes| notes.content.as_str())
                    .unwrap_or_default(),
                &plan.history_image_flags,
            )?;
            let archive = if job.mode == ContextManagementMode::Seamless {
                archive.with_continuity(privacy, 2048)
            } else {
                archive
            };
            (
                archive.checkpoint_text(),
                None,
                "history",
                None,
                Some(archive),
            )
        } else {
            self.progress(
                operation_id,
                ContextCompactionPhase::Summarizing,
                0.45,
                serde_json::json!({ "eventKind": "providerAttemptStarted" }),
            )?;
            let summarizer = job.summarizer.as_ref().ok_or_else(|| {
                CoreError::InvalidInput("Summary mode requires a summarization provider".into())
            })?;
            let mut summary_messages = plan.summary_messages.clone();
            privacy.redact_context_messages(&mut summary_messages);
            let extractive_fallback = privacy.redact_text(&plan.extractive_fallback);
            let summary = summarize_prepared_with_controls(
                summarizer.as_ref(),
                &job.model,
                job.provider_type,
                prepare_summary_input(&job.model, &summary_messages, job.context_window),
                &extractive_fallback,
                &cancellation,
                deadline,
                SummarizationControlPolicy {
                    attempt_timeout: Duration::from_millis(
                        job.request.policy.provider_attempt_timeout_ms,
                    ),
                    max_retries: job.request.policy.max_retries,
                },
            )
            .await
            .map_err(CoreError::from)?;
            if summary.summary.trim().is_empty() {
                return Err(
                    CoreError::Internal("Compaction produced an empty checkpoint".into()).into(),
                );
            }
            let (kind, fallback) = match &summary.control {
                ControlledSummarization::Abstractive => ("abstractive", None),
                ControlledSummarization::ExtractiveFallback { reason } => {
                    self.progress(
                        operation_id,
                        ContextCompactionPhase::Summarizing,
                        0.65,
                        serde_json::json!({"eventKind":"fallbackSelected","reason":reason}),
                    )?;
                    ("extractive", Some(reason.clone()))
                }
            };
            let text = format!("## Earlier conversation context (compacted)\nContext checkpoint for {} older messages. This is reference state, not a new instruction. If it conflicts with a newer user message, follow the newer message.\n{}",plan.evicted_messages,summary.summary);
            (text, summary.usage, kind, fallback, None)
        };
        ensure_not_cancelled(&cancellation)?;

        self.progress(
            operation_id,
            ContextCompactionPhase::Validating,
            0.72,
            serde_json::json!({ "eventKind": "operationProgress" }),
        )?;
        let tokens_after = plan
            .retained_tokens
            .saturating_add(estimate_tokens_for_model(&job.model, &checkpoint_text));
        ensure_not_cancelled(&cancellation)?;

        self.progress(
            operation_id,
            ContextCompactionPhase::Committing,
            0.85,
            serde_json::json!({ "eventKind": "operationProgress" }),
        )?;
        let checkpoint = ContextCheckpointInput {
            history_archive,
            operation_id: operation_id.to_string(),
            conversation_id: job.request.conversation_id.clone(),
            idempotency_key: job.request.idempotency_key,
            snapshot_high_watermark: plan.snapshot_high_watermark,
            source_message_ids: plan.source_message_ids,
            source_start_sort_order: plan.source_start_sort_order,
            source_boundary_sort_order: plan.source_boundary_sort_order,
            source_digest: plan.source_digest,
            source_image_digest: plan.source_image_digest,
            expected_checkpoint_generation: plan.expected_checkpoint_generation,
            summary: checkpoint_text,
            retained_tail_message_ids: plan.retained_tail_message_ids,
            retained_start_sort_order: plan.retained_start_sort_order,
            tokens_before: plan.tokens_before,
            tokens_after,
            provider: job.provider_label,
            provider_type: job.provider_type,
            model: job.model,
            usage,
        };
        let commit_cancellation = cancellation.clone();
        let committed = self
            .inner
            .database
            .write(move |database| {
                commit_context_checkpoint(database, &checkpoint, &commit_cancellation)
            })
            .await?;
        self.database_metrics(operation_id, "compact.commit", committed.metrics)?;
        let messages_after = match committed.value {
            CommitOutcome::Committed { messages_after } => messages_after,
            CommitOutcome::Superseded => return Err(OperationError::Superseded),
        };
        self.progress(
            operation_id,
            ContextCompactionPhase::Committing,
            0.98,
            serde_json::json!({
                "eventKind": "checkpointCommitted",
                "checkpointId": operation_id,
            }),
        )?;

        Ok(ContextCompactionResult {
            conversation_id: job.request.conversation_id,
            checkpoint_id: Some(operation_id.to_string()),
            messages_before: plan.messages_before,
            messages_after,
            tokens_before: plan.tokens_before,
            tokens_after,
            evicted_messages: plan.evicted_messages,
            summary_kind: summary_kind.to_string(),
            fallback_reason,
        })
    }

    fn finish(
        &self,
        operation_id: &str,
        result: Result<ContextCompactionResult, OperationError>,
    ) -> Result<(), CoreError> {
        match result {
            Ok(result) => {
                self.inner.activities.transition(
                    operation_id,
                    ActivityState::Completed,
                    serde_json::json!({
                        "eventKind": "operationCompleted",
                        "result": result,
                    }),
                )?;
            }
            Err(OperationError::Superseded) => {
                self.inner.activities.transition(
                    operation_id,
                    ActivityState::Superseded,
                    serde_json::json!({
                        "eventKind": "operationFailed",
                        "reason": "The source messages changed while compacting. Please retry.",
                        "diagnosticCode": "source_messages_changed",
                    }),
                )?;
            }
            Err(OperationError::Core(CoreError::Cancelled(reason))) => {
                self.inner.activities.transition(
                    operation_id,
                    ActivityState::Cancelled,
                    serde_json::json!({
                        "eventKind": "operationCancelled",
                        "reason": reason,
                    }),
                )?;
            }
            Err(OperationError::Core(error)) => {
                self.inner.activities.transition(
                    operation_id,
                    ActivityState::Failed,
                    serde_json::json!({
                        "eventKind": "operationFailed",
                        "error": error.to_string(),
                    }),
                )?;
            }
        }
        Ok(())
    }

    fn progress(
        &self,
        operation_id: &str,
        phase: ContextCompactionPhase,
        progress: f32,
        detail: serde_json::Value,
    ) -> Result<(), CoreError> {
        self.inner.activities.append(
            operation_id,
            ActivityEventKind::Progress,
            serde_json::json!({
                "phase": phase,
                "progress": progress,
                "detail": detail,
            }),
        )?;
        Ok(())
    }

    fn database_metrics(
        &self,
        operation_id: &str,
        span: &str,
        metrics: DatabaseExecutionMetrics,
    ) -> Result<(), CoreError> {
        self.inner.activities.append(
            operation_id,
            ActivityEventKind::Progress,
            serde_json::json!({
                "eventKind": "operationProgress",
                "span": span,
                "dbQueueWaitMs": duration_ms(metrics.queue_wait),
                "dbExecutionMs": duration_ms(metrics.execution),
            }),
        )?;
        Ok(())
    }

    async fn release(&self, conversation_id: &str, operation_id: &str) {
        let mut active = self.inner.active.lock().await;
        if active
            .get(conversation_id)
            .is_some_and(|entry| entry.operation_id == operation_id)
        {
            active.remove(conversation_id);
        }
    }
}

#[derive(Debug)]
enum OperationError {
    Core(CoreError),
    Superseded,
}

impl From<CoreError> for OperationError {
    fn from(value: CoreError) -> Self {
        Self::Core(value)
    }
}

fn ensure_not_cancelled(cancellation: &CancellationToken) -> Result<(), CoreError> {
    if cancellation.is_cancelled() {
        Err(CoreError::Cancelled(
            "Context compaction was cancelled before commit".to_string(),
        ))
    } else {
        Ok(())
    }
}

fn operation_id(conversation_id: &str, idempotency_key: &str) -> String {
    let digest = blake3::hash(format!("{conversation_id}\0{idempotency_key}").as_bytes());
    let hex = digest.to_hex().to_string();
    format!("ctx_{}", &hex[..24])
}

fn duration_ms(duration: Duration) -> u64 {
    duration.as_millis().min(u128::from(u64::MAX)) as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::{ConversationMessage, CreateConversationInput};
    use crate::llm::{CompletionRequest, CompletionResponse, LlmProvider, Role};
    use async_trait::async_trait;
    use futures::stream;

    struct IdleProvider;

    struct PrivacyBarrierProvider {
        started: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
    }

    #[async_trait]
    impl LlmProvider for PrivacyBarrierProvider {
        fn name(&self) -> &str {
            "privacy-barrier"
        }
        async fn list_models(&self) -> Result<Vec<String>, CoreError> {
            Ok(vec![])
        }
        async fn health_check(&self) -> Result<(), CoreError> {
            Ok(())
        }
        async fn stream_events(
            &self,
            _: &CompletionRequest,
        ) -> Result<futures::stream::BoxStream<'_, crate::llm::ProviderStreamEvent>, CoreError>
        {
            panic!("compaction does not stream")
        }
        async fn complete(&self, _: &CompletionRequest) -> Result<CompletionResponse, CoreError> {
            self.started.notify_one();
            self.release.notified().await;
            Err(CoreError::Cancelled(
                "privacy revoked during summary".into(),
            ))
        }
    }

    #[async_trait]
    impl LlmProvider for IdleProvider {
        fn name(&self) -> &str {
            "idle-test-provider"
        }

        async fn list_models(&self) -> Result<Vec<String>, CoreError> {
            Ok(Vec::new())
        }

        async fn complete(
            &self,
            _request: &CompletionRequest,
        ) -> Result<CompletionResponse, CoreError> {
            std::future::pending().await
        }

        async fn stream_events(
            &self,
            _request: &CompletionRequest,
        ) -> Result<futures::stream::BoxStream<'_, crate::llm::ProviderStreamEvent>, CoreError>
        {
            crate::llm::provider_events_from_chunk_stream(Box::pin(stream::empty()))
        }

        async fn health_check(&self) -> Result<(), CoreError> {
            Ok(())
        }
    }

    fn job(conversation_id: &str, idempotency_key: &str) -> ContextCompactionJob {
        ContextCompactionJob {
            mode: ContextManagementMode::Summary,
            request: super::super::model::StartContextCompactionRequest {
                conversation_id: conversation_id.to_string(),
                idempotency_key: idempotency_key.to_string(),
                policy: Default::default(),
            },
            snapshot_version: "snapshot".to_string(),
            model: "gpt-4o".to_string(),
            context_window: Some(8_000),
            max_response_tokens: 1_000,
            provider_type: None,
            provider_label: "test".to_string(),
            summarizer: Some(Arc::new(IdleProvider)),
        }
    }

    #[tokio::test]
    async fn privacy_revocation_cancels_manual_compaction_before_checkpoint_commit() {
        let database = crate::db::Database::open_memory().unwrap();
        database
            .save_privacy_config(&crate::privacy::PrivacyConfig {
                enabled: false,
                ..Default::default()
            })
            .unwrap();
        let conversation = database
            .create_conversation(&CreateConversationInput {
                provider: "custom".into(),
                model: "test".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        for (index, role, content) in [
            (0, Role::User, "Read the source".into()),
            (1, Role::Assistant, "source privateCODE ".repeat(3000)),
            (2, Role::User, "Continue".into()),
        ] {
            database
                .add_message(&ConversationMessage {
                    id: format!("privacy-{index}"),
                    conversation_id: conversation.id.clone(),
                    role,
                    content,
                    tool_call_id: None,
                    tool_calls: vec![],
                    artifacts: None,
                    token_count: 1,
                    created_at: String::new(),
                    sort_order: index,
                    thinking: None,
                    image_attachments: None,
                })
                .unwrap();
        }
        let service = ContextCompactionService::new(
            DatabaseExecutor::new(database.clone(), 4).unwrap(),
            ActivityRuntime::new(),
        );
        let started = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let mut request = job(&conversation.id, "privacy-cancel");
        request.summarizer = Some(Arc::new(PrivacyBarrierProvider {
            started: started.clone(),
            release: release.clone(),
        }));
        let handle = service.start(request).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), started.notified())
            .await
            .unwrap();
        let mut policy = database.load_privacy_config().unwrap();
        policy.enabled = true;
        policy.redact_patterns.push(crate::privacy::RedactRule {
            name: "source".into(),
            pattern: "privateCODE".into(),
            replacement: "[PRIVATE]".into(),
        });
        database.save_privacy_config(&policy).unwrap();
        release.notify_one();
        let observation = tokio::time::timeout(Duration::from_secs(5), async {
            let mut cursor = 0;
            loop {
                let observation = service
                    .observe(&handle.operation_id, cursor, Duration::from_millis(100))
                    .await
                    .unwrap();
                if observation.record.state.is_terminal() {
                    break observation;
                }
                cursor = observation.cursor;
            }
        })
        .await
        .unwrap();
        assert_eq!(observation.record.state, ActivityState::Cancelled);
        assert!(
            !super::super::load_context_projection(&database, &conversation.id)
                .unwrap()
                .projected
        );
        assert_eq!(
            database
                .conn()
                .query_row("SELECT count(*) FROM context_compactions", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(database.get_messages(&conversation.id).unwrap().len(), 3);
    }

    #[tokio::test]
    async fn one_conversation_has_one_active_compaction_lease() {
        let database = crate::db::Database::open_memory().expect("open database");
        let conversation = database
            .create_conversation(&CreateConversationInput {
                provider: "open_ai".to_string(),
                model: "gpt-4o".to_string(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .expect("create conversation");
        database
            .add_message(&ConversationMessage {
                id: "message-1".to_string(),
                conversation_id: conversation.id.clone(),
                role: Role::User,
                content: "hello".to_string(),
                tool_call_id: None,
                tool_calls: Vec::new(),
                artifacts: None,
                token_count: 10,
                created_at: String::new(),
                sort_order: 0,
                thinking: None,
                image_attachments: None,
            })
            .expect("add message");
        let executor = DatabaseExecutor::new(database, 4).expect("database executor");
        let service = ContextCompactionService::new(executor, ActivityRuntime::new());

        let first = service
            .start(job(&conversation.id, "first"))
            .await
            .expect("start first operation");
        let same = service
            .start(job(&conversation.id, "first"))
            .await
            .expect("same idempotency key returns existing handle");
        assert_eq!(same.operation_id, first.operation_id);

        let second = service.start(job(&conversation.id, "second")).await;
        assert!(matches!(second, Err(CoreError::InvalidInput(_))));
        service
            .cancel(&first.operation_id, "test_cleanup")
            .await
            .expect("cancel first operation");
    }

    #[tokio::test]
    async fn manual_history_handoff_commits_without_a_provider_and_preserves_full_tool_text() {
        let database = crate::db::Database::open_memory().unwrap();
        let conversation = database
            .create_conversation(&CreateConversationInput {
                provider: "custom".into(),
                model: "offline".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        let text = format!("{} EXACT_TOOL_TAIL", "evidence ".repeat(1800));
        for (index, role, content) in [
            (0, Role::User, "First request".to_owned()),
            (1, Role::Tool, text.clone()),
            (2, Role::User, "Continue the same task".to_owned()),
        ] {
            database
                .add_message(&ConversationMessage {
                    id: format!("m{index}"),
                    conversation_id: conversation.id.clone(),
                    role,
                    content,
                    tool_call_id: None,
                    tool_calls: vec![],
                    artifacts: None,
                    token_count: 1,
                    created_at: String::new(),
                    sort_order: index,
                    thinking: None,
                    image_attachments: (index == 0).then(|| {
                        vec![crate::conversation::ImageAttachment {
                            base64_data: "archived_pixels".into(),
                            media_type: "image/png".into(),
                            original_name: "scan.png".into(),
                            attachment_id: None,
                            attachment_hash: None,
                            vision_analysis: None,
                        }]
                    }),
                })
                .unwrap();
        }
        database
            .upsert_agent_scratchpad(&conversation.id, "Verify the tool tail next.")
            .unwrap();
        let service = ContextCompactionService::new(
            DatabaseExecutor::new(database.clone(), 4).unwrap(),
            ActivityRuntime::new(),
        );
        let mut request = job(&conversation.id, "history-offline");
        request.mode = ContextManagementMode::History;
        request.summarizer = None;
        let handle = service.start(request).await.unwrap();
        let observation = tokio::time::timeout(Duration::from_secs(5), async {
            let mut cursor = 0;
            loop {
                let observation = service
                    .observe(&handle.operation_id, cursor, Duration::from_millis(100))
                    .await
                    .unwrap();
                if observation.record.state.is_terminal() {
                    break observation;
                }
                cursor = observation.cursor;
            }
        })
        .await
        .unwrap();
        assert_eq!(observation.record.state, ActivityState::Completed);
        let matches = database
            .search_context_history(&conversation.id, "EXACT_TOOL_TAIL", 10)
            .unwrap();
        assert_eq!(matches["matches"].as_array().unwrap().len(), 1);
        let projection =
            super::super::load_context_projection(&database, &conversation.id).unwrap();
        assert!(projection.projected);
        assert!(!projection
            .messages
            .iter()
            .any(|message| message.content.contains("Verify the tool tail next.")));
        assert_eq!(projection.messages.len(), 2);
        assert_eq!(projection.messages[1].content, "Continue the same task");
        let window = matches["matches"][0]["windowId"].as_str().unwrap();
        let first = database
            .read_context_history(&conversation.id, window, 0, 0, 100)
            .unwrap();
        assert_eq!(first["hasImages"], true);
        assert_eq!(first["text"], "First request");
        assert_eq!(
            database
                .read_context_history(&conversation.id, window, 2, 0, 100)
                .unwrap()["hasImages"],
            false
        );
        assert_eq!(
            database
                .read_context_history_notes(&conversation.id, window, 0, 16000)
                .unwrap()["notes"],
            "Verify the tool tail next."
        );
        assert_eq!(database.get_messages(&conversation.id).unwrap().len(), 3);

        // Repeating a completed fresh-window handoff must describe that window,
        // not replace its HUD with the entire archived conversation's size.
        service
            .release(&conversation.id, &handle.operation_id)
            .await;
        let mut repeated = job(&conversation.id, "history-offline-repeat");
        repeated.mode = ContextManagementMode::History;
        repeated.summarizer = None;
        let repeated = service.start(repeated).await.unwrap();
        let observation = tokio::time::timeout(Duration::from_secs(5), async {
            let mut cursor = 0;
            loop {
                let observation = service
                    .observe(&repeated.operation_id, cursor, Duration::from_millis(100))
                    .await
                    .unwrap();
                if observation.record.state.is_terminal() {
                    break observation;
                }
                cursor = observation.cursor;
            }
        })
        .await
        .unwrap();
        assert_eq!(observation.record.state, ActivityState::Completed);
        let terminal = observation.events.last().unwrap();
        let result = &terminal.payload["detail"]["result"];
        assert_eq!(result["messagesAfter"], 2);
        assert!(
            result["tokensAfter"].as_u64().unwrap() < 1_000,
            "a second compact must not restore the archived context percentage: {result}"
        );
    }

    #[tokio::test]
    async fn queued_live_fork_is_cancellable_before_the_safe_boundary() {
        let database = crate::db::Database::open_memory().unwrap();
        let service = ContextCompactionService::new(
            DatabaseExecutor::new(database, 4).unwrap(),
            ActivityRuntime::new(),
        );
        let mut input = job("queued-conversation", "queued-fork");
        input.mode = ContextManagementMode::History;
        input.summarizer = None;
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let handle = service
            .start_with_live_target(input, Some(sender))
            .await
            .unwrap();
        let control = receiver.recv().await.unwrap().context_fork.unwrap();
        service
            .cancel(&handle.operation_id, "user_requested")
            .await
            .unwrap();
        assert!(matches!(control.begin(), Err(CoreError::Cancelled(_))));
        let observation = tokio::time::timeout(Duration::from_secs(2), async {
            let mut cursor = 0;
            loop {
                let observation = service
                    .observe(&handle.operation_id, cursor, Duration::from_millis(50))
                    .await
                    .unwrap();
                if observation.record.state.is_terminal() {
                    break observation;
                }
                cursor = observation.cursor;
            }
        })
        .await
        .unwrap();
        assert_eq!(observation.record.state, ActivityState::Cancelled);
    }

    #[tokio::test]
    async fn cancelling_a_claimed_fork_waits_for_its_commit_acknowledgement() {
        let service = ContextCompactionService::new(
            DatabaseExecutor::new(crate::db::Database::open_memory().unwrap(), 4).unwrap(),
            ActivityRuntime::new(),
        );
        let mut input = job("claimed-conversation", "claimed-fork");
        input.mode = ContextManagementMode::History;
        input.summarizer = None;
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let handle = service
            .start_with_live_target(input, Some(sender))
            .await
            .unwrap();
        let control = receiver.recv().await.unwrap().context_fork.unwrap();
        control.begin().unwrap();
        service
            .cancel(&handle.operation_id, "user_requested")
            .await
            .unwrap();
        tokio::task::yield_now().await;
        assert_eq!(
            service
                .activities()
                .get(&handle.operation_id)
                .unwrap()
                .state,
            ActivityState::Cancelling
        );
        control.complete(Ok(ContextCompactionResult {
            conversation_id: "claimed-conversation".into(),
            checkpoint_id: Some("committed".into()),
            messages_before: 4,
            messages_after: 2,
            tokens_before: 100,
            tokens_after: 50,
            evicted_messages: 2,
            summary_kind: "history_fork_live".into(),
            fallback_reason: None,
        }));
        let terminal = tokio::time::timeout(Duration::from_secs(2), async {
            let mut cursor = 0;
            loop {
                let observation = service
                    .observe(&handle.operation_id, cursor, Duration::from_millis(50))
                    .await
                    .unwrap();
                if observation.record.state.is_terminal() {
                    break observation.record.state;
                }
                cursor = observation.cursor;
            }
        })
        .await
        .unwrap();
        assert_eq!(terminal, ActivityState::Completed);
    }
}
