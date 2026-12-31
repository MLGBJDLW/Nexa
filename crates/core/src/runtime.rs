//! Host-agnostic Agent Session and Runtime Protocol contracts.
//!
//! Desktop, CLI, protocol exits, and task runners should depend on this
//! interface instead of recreating agent turn assembly in each host surface.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use uuid::Uuid;

use crate::agent::power_mode::AgentPowerMode;
use crate::agent::{
    AgentExecutionMode, AgentRecoveryControl, AgentSteeringMessage, CancellationToken,
    ExternalToolSession,
};
use crate::agent_run::{AgentRunEvent, AGENT_RUN_EVENT_VERSION};
use crate::app_settings::ShellAccessMode;
use crate::approval::{ApprovalDecision, ToolApprovalMode};
use crate::context_maintenance::StartContextCompactionRequest;
use crate::conversation::ImageAttachment;
use crate::error::CoreError;
use crate::mixture_of_agents::{AgentCollaborationMode, MoaPresetId};
use crate::quality_profile::{CustomOrchestrationOptions, OrchestrationProfile};
pub use crate::run_event_outbox::{AgentRunEventOutbox, AgentRunEventSubmitError};

pub const RUNTIME_PROTOCOL_VERSION: u16 = 1;

/// A registered turn can be stopped before its external driver is ready to
/// retain input. Ordinary executors accept steering from registration.
#[derive(Clone, Default)]
pub struct SteeringReadiness(Option<Arc<SteeringInbox>>);

#[derive(Default)]
struct SteeringInbox {
    ready: AtomicBool,
    // Only the last empty check competes with producers. Never hold this
    // across an await, a database write or a provider request.
    admission: Mutex<()>,
    // The driver and its receiver are destroyed at a hard stop. Keep only
    // accepted text that has not yet reached the ordered transcript.
    pending: Mutex<VecDeque<(Uuid, String)>>,
    tools: OnceLock<Weak<ExternalToolSession>>,
}

#[derive(Clone, Debug)]
pub(crate) struct SteeringReceipt {
    pub(crate) id: Uuid,
    inbox: Weak<SteeringInbox>,
}

impl SteeringReceipt {
    pub(crate) fn release(&self) {
        if let Some(inbox) = self.inbox.upgrade() {
            let mut pending = inbox.pending.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(index) = pending.iter().position(|(id, _)| *id == self.id) {
                pending.remove(index);
            }
        }
    }
}

impl SteeringReadiness {
    pub fn starting() -> Self {
        Self(Some(Arc::default()))
    }

    pub fn mark_ready(&self) {
        if let Some(inbox) = &self.0 {
            inbox.ready.store(true, Ordering::Release);
        }
    }

    pub fn is_ready(&self) -> bool {
        self.0
            .as_ref()
            .is_none_or(|inbox| inbox.ready.load(Ordering::Acquire))
    }

    fn admission(&self) -> Option<std::sync::MutexGuard<'_, ()>> {
        self.0
            .as_ref()
            .map(|inbox| inbox.admission.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn enqueue(
        &self,
        sender: &tokio::sync::mpsc::UnboundedSender<AgentSteeringMessage>,
        message: AgentSteeringMessage,
    ) -> Result<(), CoreError> {
        let _admission = self.admission();
        // Fence the old scope before waking the driver. External tool servers
        // can otherwise run a late callback while the driver is writing to
        // its peer. Leave delegated cancellation to the driver outside the
        // sender's lifecycle lock.
        if !sender.is_closed() {
            if let Some(tools) = self
                .0
                .as_ref()
                .and_then(|inbox| inbox.tools.get())
                .and_then(Weak::upgrade)
            {
                tools.dispatch_scope(false).cancel();
            }
        }
        sender.send(message).map_err(|error| {
            if let Some(receipt) = error.0.receipt {
                receipt.release();
            }
            CoreError::InvalidInput(
                "Agent turn is no longer accepting steering messages.".to_string(),
            )
        })
    }

    /// After all locally buffered corrections have been acknowledged, a
    /// concurrently enqueued correction must still keep admission closed.
    pub fn resume_external_tools(
        &self,
        tools: &ExternalToolSession,
        receiver: &tokio::sync::mpsc::UnboundedReceiver<AgentSteeringMessage>,
    ) -> CancellationToken {
        let _admission = self.admission();
        tools.dispatch_scope(receiver.is_empty())
    }

    /// An accepted correction keeps the receiver open for its continuation.
    /// Otherwise close it before admitting the next sender.
    pub fn next_or_close(
        &self,
        receiver: &mut tokio::sync::mpsc::UnboundedReceiver<AgentSteeringMessage>,
    ) -> Option<AgentSteeringMessage> {
        let _admission = self.admission();
        match receiver.try_recv() {
            Ok(message) => Some(message),
            Err(_) => {
                receiver.close();
                None
            }
        }
    }

    /// An in-flight host callback may still own the transcript when the driver
    /// is aborted. Never keep its event sender alive past normal completion.
    pub fn bind_external_tools(&self, tools: &Arc<ExternalToolSession>) {
        if let Some(inbox) = &self.0 {
            let _ = inbox.tools.set(Arc::downgrade(tools));
        }
    }

    pub(crate) fn track(&self, message: &mut AgentSteeringMessage) {
        if let Some(inbox) = &self.0 {
            let id = Uuid::new_v4();
            inbox
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push_back((id, message.content.clone()));
            message.receipt = Some(SteeringReceipt {
                id,
                inbox: Arc::downgrade(inbox),
            });
        }
    }

    /// Called only after removing the turn from admission and joining its driver.
    pub async fn persist_after_stop(
        &self,
        db: &crate::db::Database,
        handle: &AgentTurnHandle,
    ) -> Result<(), CoreError> {
        let Some(inbox) = &self.0 else {
            return Ok(());
        };
        let pending = std::mem::take(&mut *inbox.pending.lock().unwrap_or_else(|e| e.into_inner()));
        if pending.is_empty() {
            return Ok(());
        }
        let tools = inbox.tools.get().and_then(Weak::upgrade);
        ExternalToolSession::persist_stopped_steering(db, handle, tools, pending).await
    }
}

/// Runtime-owned control plane for one active turn.
///
/// The host owns transport-only concerns; cancellation, steering, task
/// lifetime, identifiers, and event ordering stay together here.
pub struct ActiveAgentTurn {
    pub handle: AgentTurnHandle,
    pub cancel_token: CancellationToken,
    pub task: tokio::task::JoinHandle<()>,
    pub steering_tx: tokio::sync::mpsc::UnboundedSender<AgentSteeringMessage>,
    pub steering_readiness: SteeringReadiness,
    pub event_outbox: Arc<AgentRunEventOutbox>,
    pub orchestrator_run_id: Option<String>,
    pub frontend_paint_recorded: AtomicBool,
    /// Only desktop API chat launches collect a rendered-answer measurement.
    pub api_answer_paint_recorded: Option<AtomicBool>,
}

impl ActiveAgentTurn {
    pub fn is_finished(&self) -> bool {
        self.task.is_finished()
    }

    pub fn steer(&self, message: impl Into<String>) -> Result<(), CoreError> {
        if self.is_finished() {
            return Err(CoreError::InvalidInput(
                "Agent turn is no longer running.".to_string(),
            ));
        }
        if !self.steering_readiness.is_ready() {
            // A startup conflict must keep the draft. A closed-turn error
            // would instruct the desktop client to launch a second turn.
            return Err(CoreError::Conflict(
                "The agent is still starting. Send your correction again once it is ready.".into(),
            ));
        }
        let mut message = AgentSteeringMessage::text(message);
        self.steering_readiness.track(&mut message);
        self.steering_readiness.enqueue(&self.steering_tx, message)
    }

    pub fn recover(&self, control: AgentRecoveryControl) -> Result<(), CoreError> {
        if self.is_finished() {
            return Err(CoreError::InvalidInput(
                "Agent turn is no longer running.".to_string(),
            ));
        }
        self.steering_readiness
            .enqueue(&self.steering_tx, AgentSteeringMessage::recovery(control))
            .map_err(|_| {
                CoreError::InvalidInput(
                    "Agent turn is no longer accepting recovery controls.".to_string(),
                )
            })
    }

    pub fn cancel(&self) {
        self.cancel_token.cancel();
    }

    pub fn abort(&self) {
        self.task.abort();
    }
}

/// Owns all live turns for a host process.
///
/// Registering a second turn for one session cancels and aborts the previous
/// turn before replacing it, so every host observes the same lifecycle rule.
#[derive(Default)]
pub struct AgentSessionManager {
    active: tokio::sync::Mutex<HashMap<String, ActiveAgentTurn>>,
    run_lifecycle_locks: Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
    shutting_down: AtomicBool,
    launch_admission: tokio::sync::RwLock<()>,
}

impl AgentSessionManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Serialize launch, pause, and stop decisions for one durable Agent Run.
    ///
    /// The lock deliberately spans the desktop's database launch transaction,
    /// executor spawn, and session registration. A repeated checkpoint or
    /// interaction continuation therefore observes the registered executor
    /// instead of starting a second producer in the spawn/register gap.
    pub async fn acquire_run_lifecycle(&self, run_id: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let lock = {
            let mut locks = match self.run_lifecycle_locks.lock() {
                Ok(locks) => locks,
                Err(poisoned) => poisoned.into_inner(),
            };
            locks.retain(|_, lock| lock.strong_count() > 0);
            if let Some(lock) = locks.get(run_id).and_then(Weak::upgrade) {
                lock
            } else {
                let lock = Arc::new(tokio::sync::Mutex::new(()));
                locks.insert(run_id.to_string(), Arc::downgrade(&lock));
                lock
            }
        };
        lock.lock_owned().await
    }

    pub async fn register(&self, turn: ActiveAgentTurn) {
        self.install_turn(turn, true).await;
    }

    /// A failed or replayed continuation may return its original producer
    /// after Retry has already replaced it under a different run ID.
    pub async fn restore_if_vacant(&self, turn: ActiveAgentTurn) {
        self.install_turn(turn, false).await;
    }

    async fn install_turn(&self, turn: ActiveAgentTurn, replace: bool) {
        let session_id = turn.handle.session_id.clone();
        let mut active = self.active.lock().await;
        if !replace && active.contains_key(&session_id) {
            drop(active);
            turn.cancel();
            turn.abort();
            let _ = turn.task.await;
            return;
        }
        if self.shutting_down.load(Ordering::SeqCst) {
            drop(active);
            turn.cancel();
            turn.abort();
            let _ = turn.task.await;
            // A launch already admitted while the host began shutting down
            // still gets a durable, conservative resumable boundary.
            if !turn.event_outbox.is_closed_for_submission() {
                let _ = turn
                    .event_outbox
                    .pause_with_checkpoint(
                        &turn.handle.turn_id,
                        "user_stop_requires_action_reconciliation:host_exit_race",
                    )
                    .await;
            }
            return;
        }
        if let Some(previous) = active.remove(&session_id) {
            previous.cancel();
            previous.abort();
        }
        active.insert(session_id, turn);
    }

    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst)
    }

    /// Shared during launch through registration. Shutdown waits for already
    /// admitted launches, then prevents a producer entering after the drain.
    pub async fn acquire_launch_admission(
        &self,
    ) -> Result<tokio::sync::RwLockReadGuard<'_, ()>, CoreError> {
        let admission = self.launch_admission.read().await;
        if self.is_shutting_down() {
            return Err(CoreError::Cancelled(
                "The application is shutting down".into(),
            ));
        }
        Ok(admission)
    }

    pub async fn drain_for_shutdown(&self) -> Vec<ActiveAgentTurn> {
        let _admission = self.launch_admission.write().await;
        self.shutting_down.store(true, Ordering::SeqCst);
        let turns = self
            .active
            .lock()
            .await
            .drain()
            .map(|(_, turn)| turn)
            .collect::<Vec<_>>();
        for turn in &turns {
            turn.cancel();
            turn.abort();
        }
        turns
    }

    pub async fn steer(
        &self,
        session_id: &str,
        message: impl Into<String>,
    ) -> Result<(), CoreError> {
        self.steer_active_run(session_id, None, message).await
    }

    pub async fn steer_active_run(
        &self,
        session_id: &str,
        expected_run_id: Option<&str>,
        message: impl Into<String>,
    ) -> Result<(), CoreError> {
        let mut active = self.active.lock().await;
        let Some(turn) = active.get(session_id) else {
            return Err(CoreError::NotFound(
                "No running agent turn for this session.".to_string(),
            ));
        };
        if turn.is_finished() {
            if turn.event_outbox.is_closed_for_submission() {
                active.remove(session_id);
            }
            return Err(CoreError::NotFound(
                "No running agent turn for this session.".to_string(),
            ));
        }
        if expected_run_id.is_some_and(|id| id != turn.handle.run_id)
            || turn.cancel_token.is_cancelled()
            || turn.event_outbox.is_closed_for_submission()
        {
            return Err(CoreError::Conflict(
                "This run is no longer accepting instructions.".into(),
            ));
        }
        turn.steer(message)
    }

    pub async fn recover(
        &self,
        session_id: &str,
        control: AgentRecoveryControl,
    ) -> Result<(), CoreError> {
        let mut active = self.active.lock().await;
        let Some(turn) = active.get(session_id) else {
            return Err(CoreError::NotFound(
                "No running agent turn for this session.".to_string(),
            ));
        };
        if turn.is_finished() {
            if turn.event_outbox.is_closed_for_submission() {
                active.remove(session_id);
            }
            return Err(CoreError::NotFound(
                "No running agent turn for this session.".to_string(),
            ));
        }
        turn.recover(control)
    }

    /// Clone the live turn's control lane without interrupting its model sample.
    pub async fn context_fork_target(
        &self,
        session_id: &str,
    ) -> Option<tokio::sync::mpsc::UnboundedSender<AgentSteeringMessage>> {
        let active = self.active.lock().await;
        active
            .get(session_id)
            // External drivers own their context and must never expose a
            // sender that could bypass the coordinated follow-up boundary.
            .filter(|turn| !turn.is_finished() && turn.steering_readiness.0.is_none())
            .map(|turn| turn.steering_tx.clone())
    }

    pub async fn take(&self, session_id: &str) -> Option<ActiveAgentTurn> {
        let turn = self.active.lock().await.remove(session_id)?;
        (!turn.is_finished() || !turn.event_outbox.is_closed_for_submission()).then_some(turn)
    }

    pub async fn take_for_run(
        &self,
        session_id: &str,
        run_id: &str,
    ) -> Result<Option<ActiveAgentTurn>, CoreError> {
        let mut active = self.active.lock().await;
        let Some(turn) = active.get(session_id) else {
            return Ok(None);
        };
        if turn.handle.run_id != run_id {
            return Err(CoreError::InvalidInput(format!(
                "Interaction continuation run mismatch: active {}, resumed {run_id}",
                turn.handle.run_id
            )));
        }
        let turn = active
            .remove(session_id)
            .expect("validated agent session should remain registered");
        Ok((!turn.is_finished() || !turn.event_outbox.is_closed_for_submission()).then_some(turn))
    }

    pub async fn contains(&self, session_id: &str) -> bool {
        let mut active = self.active.lock().await;
        if let Some(turn) = active.get(session_id) {
            if turn.is_finished() {
                if turn.event_outbox.is_closed_for_submission() {
                    active.remove(session_id);
                }
                return false;
            }
        } else {
            return false;
        }
        true
    }

    /// Claim each frontend-paint milestone once for an active turn.
    ///
    /// The identity check prevents a delayed frame from a previous turn from
    /// writing telemetry into a newer turn for the same conversation.
    pub async fn claim_frontend_paint_metric(
        &self,
        session_id: &str,
        run_id: &str,
        turn_id: &str,
        stage: TurnLaunchStage,
    ) -> bool {
        let active = self.active.lock().await;
        let Some(turn) = active.get(session_id) else {
            return false;
        };
        if turn.handle.run_id != run_id || turn.handle.turn_id != turn_id {
            return false;
        }
        let recorded = match stage {
            TurnLaunchStage::FrontendFirstPaintMs => &turn.frontend_paint_recorded,
            TurnLaunchStage::FrontendFirstAnswerPaintMs if !turn.cancel_token.is_cancelled() => {
                let Some(recorded) = &turn.api_answer_paint_recorded else {
                    return false;
                };
                recorded
            }
            _ => return false,
        };
        !recorded.swap(true, Ordering::SeqCst)
    }

    /// Returns `None` only while another runtime operation holds the manager.
    pub fn try_is_empty(&self) -> Option<bool> {
        self.active.try_lock().ok().map(|mut active| {
            active.retain(|_, turn| {
                !turn.is_finished() || !turn.event_outbox.is_closed_for_submission()
            });
            !active.values().any(|turn| !turn.is_finished())
        })
    }
}

/// An explicit assignment refers to one saved connection and one model.
/// The host mints the binding from the saved endpoint or ACP launch profile.
/// No provider credentials, launch arguments or arbitrary URLs cross here.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkerRoute {
    pub connection_id: String,
    pub provider: String,
    pub provider_endpoint_id: Option<String>,
    pub model: String,
    pub binding: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkerRoutes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub general: Option<WorkerRoute>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub research: Option<WorkerRoute>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<WorkerRoute>,
}

impl WorkerRoutes {
    pub fn assigned(&self) -> impl Iterator<Item = (&'static str, &WorkerRoute)> {
        [
            ("general", &self.general),
            ("research", &self.research),
            ("review", &self.review),
        ]
        .into_iter()
        .filter_map(|(name, route)| route.as_ref().map(|route| (name, route)))
    }

    pub fn valid(&self) -> bool {
        self.assigned().next().is_some()
            && self.assigned().all(|(_, route)| {
                route.binding.len() == 64
                    && route.binding.bytes().all(|b| b.is_ascii_hexdigit())
                    && [&route.connection_id, &route.provider, &route.model]
                        .into_iter()
                        .chain(route.provider_endpoint_id.as_ref())
                        .all(|v| {
                            !v.is_empty()
                                && v.len() <= 4096
                                && v.trim() == v
                                && !v.chars().any(char::is_control)
                        })
            })
    }
}

/// Canonical host request for starting one agent turn.
///
/// Hosts may add transport-specific metadata before handing this request to a
/// runtime adapter, but the identifiers and execution policy enter through one
/// versioned boundary. `idempotency_key` is supplied by the caller so retrying
/// an uncertain launch cannot create a second user message or run.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartTurnRequest {
    #[serde(default = "runtime_protocol_version")]
    pub version: u16,
    #[serde(default = "new_runtime_id")]
    pub idempotency_key: String,
    pub conversation_id: String,
    pub message: String,
    /// Optional durable checkpoint whose original turn/run should be resumed.
    ///
    /// Legacy hosts omit this field and continue to allocate a new turn.
    #[serde(default)]
    pub resume_checkpoint_id: Option<String>,
    /// Optional user-message anchor whose completed or paused suffix should be replaced.
    /// This is distinct from transport idempotency: it models an intentional
    /// reply retry/edit while preserving one durable user bubble.
    #[serde(default)]
    pub retry_from_message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_expected_tail: Option<crate::conversation::ReplyRetryTail>,
    #[serde(default)]
    pub attachments: Vec<ImageAttachment>,
    #[serde(default)]
    pub agent_config_id: Option<String>,
    /// Per-turn model/reasoning choice. Credentials and endpoint stay host-owned.
    #[serde(default)]
    pub model_selection: Option<crate::conversation::TurnModelSelection>,
    #[serde(default)]
    pub persona_id: Option<String>,
    #[serde(default)]
    pub skill_ids: Vec<String>,
    #[serde(default)]
    pub execution_mode: AgentExecutionMode,
    #[serde(default)]
    pub power_mode: AgentPowerMode,
    #[serde(default)]
    pub collaboration_mode: AgentCollaborationMode,
    #[serde(default)]
    pub moa_preset: MoaPresetId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moa_roles: Option<crate::mixture_of_agents::MoaRoleModels>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_routes: Option<WorkerRoutes>,
    #[serde(default)]
    pub orchestration_profile: OrchestrationProfile,
    #[serde(default)]
    pub custom_orchestration: Option<CustomOrchestrationOptions>,
    #[serde(default)]
    pub vision_turn_override: Option<crate::vision_router::VisionTurnOverride>,
    #[serde(default)]
    pub user_artifacts: Option<serde_json::Value>,
    #[serde(default)]
    pub task_orchestrator_run_id: Option<String>,
}

impl StartTurnRequest {
    pub fn apply_protocol_defaults(&mut self) {
        if self.version == 0 {
            self.version = RUNTIME_PROTOCOL_VERSION;
        }
        if self.idempotency_key.trim().is_empty() {
            self.idempotency_key = new_runtime_id();
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuntimeHostSurface {
    #[default]
    Desktop,
    Mobile,
    Cli,
    Ide,
    Mcp,
    Acp,
    Gateway,
    Test,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeSourceScope {
    #[serde(default)]
    pub source_ids: Vec<String>,
    #[serde(default)]
    pub collection_id: Option<String>,
    #[serde(default)]
    pub working_directory: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeSkillContext {
    #[serde(default)]
    pub available_skill_ids: Vec<String>,
    #[serde(default)]
    pub loaded_skill_ids: Vec<String>,
    #[serde(default)]
    pub trust_state: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimePackageContext {
    #[serde(default)]
    pub enabled_package_ids: Vec<String>,
    #[serde(default)]
    pub disabled_package_ids: Vec<String>,
}

impl RuntimePackageContext {
    pub fn from_package_host_snapshot(snapshot: &crate::package_host::PackageHostSnapshot) -> Self {
        let mut enabled_package_ids = Vec::new();
        let mut disabled_package_ids = Vec::new();
        for record in &snapshot.records {
            if record.is_runtime_visible() {
                enabled_package_ids.push(record.id.clone());
            } else {
                disabled_package_ids.push(record.id.clone());
            }
        }
        enabled_package_ids.sort();
        disabled_package_ids.sort();
        Self {
            enabled_package_ids,
            disabled_package_ids,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSessionConfig {
    #[serde(default = "runtime_protocol_version")]
    pub version: u16,
    #[serde(default = "new_runtime_id")]
    pub session_id: String,
    #[serde(default)]
    pub conversation_id: Option<String>,
    #[serde(default)]
    pub task_run_id: Option<String>,
    #[serde(default)]
    pub host_surface: RuntimeHostSurface,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub reasoning_enabled: Option<bool>,
    #[serde(default)]
    pub thinking_budget: Option<u32>,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub source_scope: RuntimeSourceScope,
    #[serde(default)]
    pub approval_mode: ToolApprovalMode,
    #[serde(default)]
    pub shell_access_mode: ShellAccessMode,
    #[serde(default)]
    pub execution_mode: AgentExecutionMode,
    #[serde(default)]
    pub collaboration_mode: AgentCollaborationMode,
    #[serde(default)]
    pub moa_preset: MoaPresetId,
    #[serde(default)]
    pub orchestration_profile: OrchestrationProfile,
    #[serde(default)]
    pub custom_orchestration: Option<CustomOrchestrationOptions>,
    #[serde(default = "default_trace_enabled")]
    pub trace_enabled: bool,
    #[serde(default)]
    pub skill_context: RuntimeSkillContext,
    #[serde(default)]
    pub package_context: RuntimePackageContext,
    #[serde(default)]
    pub metadata: serde_json::Value,
}

impl Default for AgentSessionConfig {
    fn default() -> Self {
        Self {
            version: RUNTIME_PROTOCOL_VERSION,
            session_id: new_runtime_id(),
            conversation_id: None,
            task_run_id: None,
            host_surface: RuntimeHostSurface::Desktop,
            provider: None,
            model: None,
            reasoning_enabled: None,
            thinking_budget: None,
            reasoning_effort: None,
            source_scope: RuntimeSourceScope::default(),
            approval_mode: ToolApprovalMode::default(),
            shell_access_mode: ShellAccessMode::Restricted,
            execution_mode: AgentExecutionMode::Normal,
            collaboration_mode: AgentCollaborationMode::Direct,
            moa_preset: MoaPresetId::FastReview,
            orchestration_profile: OrchestrationProfile::Balanced,
            custom_orchestration: None,
            trace_enabled: true,
            skill_context: RuntimeSkillContext::default(),
            package_context: RuntimePackageContext::default(),
            metadata: serde_json::json!({}),
        }
    }
}

impl AgentSessionConfig {
    pub fn from_versioned_json(value: serde_json::Value) -> Result<Self, serde_json::Error> {
        let mut config: Self = serde_json::from_value(value)?;
        config.apply_protocol_defaults();
        Ok(config)
    }

    pub fn apply_protocol_defaults(&mut self) {
        if self.version == 0 {
            self.version = RUNTIME_PROTOCOL_VERSION;
        }
        if self.session_id.trim().is_empty() {
            self.session_id = new_runtime_id();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTurnAttachment {
    pub id: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub mime_type: Option<String>,
    /// Inline image bytes supplied by a host after validating its upload budget.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base64_data: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTurnInput {
    pub user_text: String,
    #[serde(default)]
    pub attachments: Vec<AgentTurnAttachment>,
    #[serde(default)]
    pub selected_source_ids: Vec<String>,
    #[serde(default)]
    pub selected_collection_id: Option<String>,
    #[serde(default)]
    pub mode: AgentExecutionMode,
    #[serde(default)]
    pub host_metadata: serde_json::Value,
}

impl AgentTurnInput {
    pub fn text(user_text: impl Into<String>) -> Self {
        Self {
            user_text: user_text.into(),
            attachments: Vec::new(),
            selected_source_ids: Vec::new(),
            selected_collection_id: None,
            mode: AgentExecutionMode::Normal,
            host_metadata: serde_json::json!({}),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeTerminalStatus {
    Completed,
    Failed,
    Cancelled,
    TimedOut,
    /// Compatibility for trajectories recorded before resumable pauses became
    /// a nonterminal [`AgentTurnState::Paused`] state. New live runs must not
    /// emit a terminal event with this status.
    Paused,
}

impl RuntimeTerminalStatus {
    pub fn from_run_event(event: &AgentRunEvent) -> Option<Self> {
        if !event.is_terminal() {
            return None;
        }
        match event.status.as_deref() {
            Some("cancelled") => Some(Self::Cancelled),
            Some("timed_out") => Some(Self::TimedOut),
            Some("paused") => Some(Self::Paused),
            Some("completed") => Some(Self::Completed),
            _ => Some(Self::Failed),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::TimedOut => "timed_out",
            Self::Paused => "paused",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentTurnState {
    Starting,
    Running,
    WaitingApproval,
    AwaitingUserInput,
    Paused,
    Terminal(RuntimeTerminalStatus),
}

/// Stable stage names shared by backend launch telemetry and frontend paint
/// instrumentation. Values include their unit so exported metrics remain
/// self-describing across protocol boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnLaunchStage {
    LaunchAckMs,
    HistoryLoadMs,
    ContextBuildMs,
    SkillSelectMs,
    McpSyncMs,
    ToolRegistryMs,
    AttachmentPrepareMs,
    RequestBuildMs,
    ProviderConnectMs,
    FirstSseByteMs,
    FirstVisibleTokenMs,
    FrontendFirstPaintMs,
    FrontendFirstAnswerPaintMs,
}

impl TurnLaunchStage {
    pub const ALL: [Self; 13] = [
        Self::LaunchAckMs,
        Self::HistoryLoadMs,
        Self::ContextBuildMs,
        Self::SkillSelectMs,
        Self::McpSyncMs,
        Self::ToolRegistryMs,
        Self::AttachmentPrepareMs,
        Self::RequestBuildMs,
        Self::ProviderConnectMs,
        Self::FirstSseByteMs,
        Self::FirstVisibleTokenMs,
        Self::FrontendFirstPaintMs,
        Self::FrontendFirstAnswerPaintMs,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LaunchAckMs => "launch_ack_ms",
            Self::HistoryLoadMs => "history_load_ms",
            Self::ContextBuildMs => "context_build_ms",
            Self::SkillSelectMs => "skill_select_ms",
            Self::McpSyncMs => "mcp_sync_ms",
            Self::ToolRegistryMs => "tool_registry_ms",
            Self::AttachmentPrepareMs => "attachment_prepare_ms",
            Self::RequestBuildMs => "request_build_ms",
            Self::ProviderConnectMs => "provider_connect_ms",
            Self::FirstSseByteMs => "first_sse_byte_ms",
            Self::FirstVisibleTokenMs => "first_visible_token_ms",
            Self::FrontendFirstPaintMs => "frontend_first_paint_ms",
            Self::FrontendFirstAnswerPaintMs => "frontend_first_answer_paint_ms",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTurnHandle {
    pub session_id: String,
    pub run_id: String,
    pub turn_id: String,
    pub state: AgentTurnState,
}

impl AgentTurnHandle {
    pub fn running(
        session_id: impl Into<String>,
        run_id: impl Into<String>,
        turn_id: impl Into<String>,
    ) -> Self {
        Self {
            session_id: session_id.into(),
            run_id: run_id.into(),
            turn_id: turn_id.into(),
            state: AgentTurnState::Running,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
#[allow(clippy::large_enum_variant)]
pub enum RuntimeOperation {
    ConfigureSession {
        config: AgentSessionConfig,
    },
    StartTurn {
        input: AgentTurnInput,
    },
    SteerTurn {
        turn_id: String,
        text: String,
    },
    InterruptTurn {
        turn_id: String,
        reason: String,
    },
    ResolveApproval {
        request_id: String,
        decision: ApprovalDecision,
    },
    ReadEvents {
        run_id: String,
    },
    ResumeSession {
        session_id: String,
    },
    CloseSession {
        session_id: String,
    },
    StartContextCompaction {
        request: StartContextCompactionRequest,
    },
    CancelOperation {
        operation_id: String,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTurnResult {
    pub handle: AgentTurnHandle,
    pub final_message: Option<String>,
    pub artifacts: serde_json::Value,
    pub usage: serde_json::Value,
    pub trace_id: Option<String>,
    pub status: RuntimeTerminalStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSessionDependencyContract {
    pub provider_adapter: bool,
    pub tool_registry: bool,
    pub package_host: bool,
    pub skill_activation: bool,
    pub approval_adapter: bool,
    pub persistence_adapter: bool,
    pub execution_environment: bool,
}

impl AgentSessionDependencyContract {
    pub fn complete_runtime() -> Self {
        Self {
            provider_adapter: true,
            tool_registry: true,
            package_host: true,
            skill_activation: true,
            approval_adapter: true,
            persistence_adapter: true,
            execution_environment: true,
        }
    }
}

#[async_trait]
pub trait AgentSession: Send {
    fn config(&self) -> &AgentSessionConfig;

    async fn configure(&mut self, config: AgentSessionConfig) -> Result<(), CoreError>;

    async fn start_turn(&mut self, input: AgentTurnInput) -> Result<AgentTurnHandle, CoreError>;

    async fn steer_turn(&mut self, turn_id: &str, text: String) -> Result<(), CoreError>;

    async fn interrupt_turn(&mut self, turn_id: &str, reason: String) -> Result<(), CoreError>;

    async fn resolve_approval(
        &mut self,
        request_id: &str,
        decision: ApprovalDecision,
    ) -> Result<(), CoreError>;

    async fn read_events(&self, run_id: &str) -> Result<Vec<AgentRunEvent>, CoreError>;

    async fn close(&mut self) -> Result<(), CoreError>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeTurnContractReport {
    pub run_id: String,
    pub turn_id: String,
    pub event_count: usize,
    pub terminal_status: RuntimeTerminalStatus,
    pub approval_denied: bool,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RuntimeProtocolError {
    #[error("turn emitted no events")]
    Empty,
    #[error("event {event_seq} has unsupported run event version {version}")]
    UnsupportedRunEventVersion { event_seq: u64, version: u16 },
    #[error("event {event_seq} has an empty run id")]
    MissingRunId { event_seq: u64 },
    #[error("event {event_seq} has an empty turn id")]
    MissingTurnId { event_seq: u64 },
    #[error("event sequence is not monotonic: expected {expected}, got {actual}")]
    EventSequenceGap { expected: u64, actual: u64 },
    #[error("events from multiple runs were mixed")]
    MixedRunIds,
    #[error("events from multiple turns were mixed")]
    MixedTurnIds,
    #[error("turn must emit exactly one terminal event, got {count}")]
    TerminalEventCount { count: usize },
    #[error("terminal event must be the final event in a turn")]
    TerminalNotLast,
}

pub fn validate_runtime_turn_events(
    events: &[AgentRunEvent],
) -> Result<RuntimeTurnContractReport, RuntimeProtocolError> {
    let first = events.first().ok_or(RuntimeProtocolError::Empty)?;
    let run_id = first.run_id.clone();
    let turn_id = first.turn_id.clone();

    if run_id.trim().is_empty() {
        return Err(RuntimeProtocolError::MissingRunId {
            event_seq: first.event_seq,
        });
    }
    if turn_id.trim().is_empty() {
        return Err(RuntimeProtocolError::MissingTurnId {
            event_seq: first.event_seq,
        });
    }

    let mut terminal_indexes = Vec::new();
    let mut approval_denied = false;

    for (expected_seq, (index, event)) in (first.event_seq..).zip(events.iter().enumerate()) {
        if event.version != AGENT_RUN_EVENT_VERSION {
            return Err(RuntimeProtocolError::UnsupportedRunEventVersion {
                event_seq: event.event_seq,
                version: event.version,
            });
        }
        if event.run_id != run_id {
            return Err(RuntimeProtocolError::MixedRunIds);
        }
        if event.turn_id != turn_id {
            return Err(RuntimeProtocolError::MixedTurnIds);
        }
        if event.event_seq != expected_seq {
            return Err(RuntimeProtocolError::EventSequenceGap {
                expected: expected_seq,
                actual: event.event_seq,
            });
        }
        if event.closes_run() {
            terminal_indexes.push(index);
        }
        if event.kind.as_str() == "approvalResolved"
            && matches!(event.status.as_deref(), Some("denied"))
        {
            approval_denied = true;
        }
    }

    if terminal_indexes.len() != 1 {
        return Err(RuntimeProtocolError::TerminalEventCount {
            count: terminal_indexes.len(),
        });
    }
    let terminal_index = terminal_indexes[0];
    if terminal_index + 1 != events.len() {
        return Err(RuntimeProtocolError::TerminalNotLast);
    }

    let terminal_event = &events[terminal_index];
    let terminal_status = RuntimeTerminalStatus::from_run_event(terminal_event)
        .unwrap_or(RuntimeTerminalStatus::Failed);

    Ok(RuntimeTurnContractReport {
        run_id,
        turn_id,
        event_count: events.len(),
        terminal_status,
        approval_denied,
    })
}

fn runtime_protocol_version() -> u16 {
    RUNTIME_PROTOCOL_VERSION
}

fn default_trace_enabled() -> bool {
    true
}

fn new_runtime_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn shutdown_waits_for_admitted_launches_and_rejects_late_launches() {
        let sessions = Arc::new(AgentSessionManager::new());
        let admitted = sessions.acquire_launch_admission().await.unwrap();
        let pending = sessions.clone();
        let mut shutdown = tokio::spawn(async move { pending.drain_for_shutdown().await.len() });
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(30), &mut shutdown)
                .await
                .is_err()
        );
        assert!(!sessions.is_shutting_down());
        drop(admitted);
        assert_eq!(shutdown.await.unwrap(), 0);
        assert!(sessions.is_shutting_down());
        assert!(sessions.acquire_launch_admission().await.is_err());
    }

    use super::*;
    use crate::agent::AgentEvent;
    use crate::agent_run::{
        AgentRunDisplayKind, AgentRunEventImportance, AgentRunEventKind, AgentRunEventPersistence,
        AgentRunEventVisibility, AgentRunPhase,
    };
    use crate::conversation::AgentTaskRun;
    use crate::db::Database;
    use crate::db_executor::DatabaseExecutor;
    use crate::run_event_outbox::{AgentRunEventDelivery, AgentRunEventOutboxes};

    struct NoopRunEventDelivery;

    impl AgentRunEventDelivery for NoopRunEventDelivery {
        fn deliver_run_event(&self, _conversation_id: &str, _event: &AgentRunEvent) {}

        fn deliver_task_run_snapshot(&self, _conversation_id: &str, _snapshot: AgentTaskRun) {}
    }

    async fn test_outbox(run_id: &str) -> Arc<AgentRunEventOutbox> {
        let database = Database::open_memory().expect("in-memory database");
        let executor = DatabaseExecutor::new(database, 8).expect("database executor");
        AgentRunEventOutboxes::new(executor, Arc::new(NoopRunEventDelivery))
            .open("session-1", run_id)
            .await
            .expect("test Run Event outbox")
    }

    #[test]
    fn turn_launch_stages_expose_a_stable_cross_layer_metric_contract() {
        assert_eq!(
            TurnLaunchStage::ALL.map(TurnLaunchStage::as_str),
            [
                "launch_ack_ms",
                "history_load_ms",
                "context_build_ms",
                "skill_select_ms",
                "mcp_sync_ms",
                "tool_registry_ms",
                "attachment_prepare_ms",
                "request_build_ms",
                "provider_connect_ms",
                "first_sse_byte_ms",
                "first_visible_token_ms",
                "frontend_first_paint_ms",
                "frontend_first_answer_paint_ms",
            ]
        );
    }

    #[tokio::test]
    async fn run_lifecycle_lock_serializes_same_run_without_blocking_other_runs() {
        let manager = Arc::new(AgentSessionManager::new());
        let first = manager.acquire_run_lifecycle("run-1").await;

        let same_run_entered = Arc::new(AtomicBool::new(false));
        let same_run_task = {
            let manager = Arc::clone(&manager);
            let entered = Arc::clone(&same_run_entered);
            tokio::spawn(async move {
                let _guard = manager.acquire_run_lifecycle("run-1").await;
                entered.store(true, Ordering::SeqCst);
            })
        };
        tokio::task::yield_now().await;
        assert!(!same_run_entered.load(Ordering::SeqCst));

        let other_run = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            manager.acquire_run_lifecycle("run-2"),
        )
        .await
        .expect("another run must not share the lifecycle lock");
        drop(other_run);

        drop(first);
        tokio::time::timeout(std::time::Duration::from_secs(1), same_run_task)
            .await
            .expect("same run continues after the first lifecycle completes")
            .expect("same-run lifecycle task");
        assert!(same_run_entered.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn session_manager_replaces_turns_and_routes_steering() {
        let manager = AgentSessionManager::new();
        let first_cancel = CancellationToken::new();
        let first_cancel_observer = first_cancel.clone();
        let (first_tx, _first_rx) = tokio::sync::mpsc::unbounded_channel();
        manager
            .register(ActiveAgentTurn {
                handle: AgentTurnHandle::running("session-1", "run-1", "turn-1"),
                cancel_token: first_cancel,
                task: tokio::spawn(std::future::pending::<()>()),
                steering_tx: first_tx,
                steering_readiness: SteeringReadiness::default(),
                event_outbox: test_outbox("run-1").await,
                orchestrator_run_id: None,
                frontend_paint_recorded: AtomicBool::new(false),
                api_answer_paint_recorded: None,
            })
            .await;

        let answer = TurnLaunchStage::FrontendFirstAnswerPaintMs;
        assert!(
            !manager
                .claim_frontend_paint_metric("session-1", "run-1", "turn-1", answer)
                .await
        );
        let second_cancel = CancellationToken::new();
        let (second_tx, mut second_rx) = tokio::sync::mpsc::unbounded_channel();
        let readiness = SteeringReadiness::starting();
        manager
            .register(ActiveAgentTurn {
                handle: AgentTurnHandle::running("session-1", "run-2", "turn-2"),
                cancel_token: second_cancel,
                task: tokio::spawn(std::future::pending::<()>()),
                steering_tx: second_tx,
                steering_readiness: readiness.clone(),
                event_outbox: test_outbox("run-2").await,
                orchestrator_run_id: None,
                frontend_paint_recorded: AtomicBool::new(false),
                api_answer_paint_recorded: Some(AtomicBool::new(false)),
            })
            .await;

        assert!(first_cancel_observer.is_cancelled());
        assert!(matches!(
            manager.steer("session-1", "keep going").await,
            Err(CoreError::Conflict(_))
        ));
        assert!(second_rx.is_empty());
        readiness.mark_ready();
        assert!(manager
            .take_for_run("session-1", "run-other")
            .await
            .is_err());
        assert!(manager
            .steer_active_run("session-1", Some("run-1"), "stale")
            .await
            .is_err());
        assert!(manager.context_fork_target("session-1").await.is_none());
        assert!(matches!(
            second_rx.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ));
        manager
            .steer_active_run("session-1", Some("run-2"), "keep going")
            .await
            .expect("active turn should accept steering");
        assert_eq!(
            readiness.next_or_close(&mut second_rx).unwrap().content,
            "keep going"
        );
        assert!(!second_rx.is_closed());
        manager.steer("session-1", "one more change").await.unwrap();
        assert_eq!(
            readiness.next_or_close(&mut second_rx).unwrap().content,
            "one more change"
        );
        assert!(readiness.next_or_close(&mut second_rx).is_none());
        assert!(second_rx.is_closed());
        assert!(manager.steer("session-1", "too late").await.is_err());
        assert!(
            !manager
                .claim_frontend_paint_metric(
                    "session-1",
                    "run-1",
                    "turn-1",
                    TurnLaunchStage::FrontendFirstPaintMs
                )
                .await
        );
        assert!(
            manager
                .claim_frontend_paint_metric(
                    "session-1",
                    "run-2",
                    "turn-2",
                    TurnLaunchStage::FrontendFirstPaintMs
                )
                .await
        );
        assert!(
            !manager
                .claim_frontend_paint_metric(
                    "session-1",
                    "run-2",
                    "turn-2",
                    TurnLaunchStage::FrontendFirstPaintMs
                )
                .await
        );

        assert!(
            !manager
                .claim_frontend_paint_metric("session-1", "run-1", "turn-1", answer)
                .await
        );
        assert!(
            !manager
                .claim_frontend_paint_metric("session-1", "run-2", "turn-1", answer)
                .await
        );
        assert!(
            manager
                .claim_frontend_paint_metric("session-1", "run-2", "turn-2", answer)
                .await
        );
        assert!(
            !manager
                .claim_frontend_paint_metric("session-1", "run-2", "turn-2", answer)
                .await
        );
        let active = manager.take("session-1").await.expect("active turn");
        active.cancel();
        active.abort();
        assert!(!manager.contains("session-1").await);
    }

    #[tokio::test]
    async fn session_manager_retains_open_outbox_after_suspended_task_finishes() {
        let manager = AgentSessionManager::new();
        let outbox = test_outbox("run-1").await;
        let (steering_tx, _steering_rx) = tokio::sync::mpsc::unbounded_channel();
        manager
            .register(ActiveAgentTurn {
                handle: AgentTurnHandle::running("session-1", "run-1", "turn-1"),
                cancel_token: CancellationToken::new(),
                task: tokio::spawn(async {}),
                steering_tx,
                steering_readiness: SteeringReadiness::default(),
                event_outbox: Arc::clone(&outbox),
                orchestrator_run_id: None,
                frontend_paint_recorded: AtomicBool::new(false),
                api_answer_paint_recorded: None,
            })
            .await;
        tokio::task::yield_now().await;

        assert!(!manager.contains("session-1").await);
        assert!(manager.try_is_empty().unwrap());
        let retained = manager
            .take("session-1")
            .await
            .expect("finished suspended turn should retain its open outbox");
        assert!(Arc::ptr_eq(&retained.event_outbox, &outbox));

        let replacement = CancellationToken::new();
        manager
            .register(ActiveAgentTurn {
                handle: AgentTurnHandle::running("session-1", "retry", "turn-2"),
                cancel_token: replacement.clone(),
                task: tokio::spawn(std::future::pending::<()>()),
                steering_tx: retained.steering_tx.clone(),
                steering_readiness: SteeringReadiness::default(),
                event_outbox: test_outbox("retry").await,
                orchestrator_run_id: None,
                frontend_paint_recorded: AtomicBool::new(false),
                api_answer_paint_recorded: None,
            })
            .await;
        manager.restore_if_vacant(retained).await;
        assert!(!replacement.is_cancelled());
        manager
            .take_for_run("session-1", "retry")
            .await
            .unwrap()
            .unwrap()
            .abort();
    }

    #[test]
    fn session_config_defaults_are_runtime_protocol_v1() {
        let config = AgentSessionConfig::default();

        assert_eq!(config.version, RUNTIME_PROTOCOL_VERSION);
        assert!(!config.session_id.trim().is_empty());
        assert_eq!(config.host_surface, RuntimeHostSurface::Desktop);
        assert_eq!(config.shell_access_mode, ShellAccessMode::Restricted);
        assert_eq!(config.execution_mode, AgentExecutionMode::Normal);
        assert!(config.trace_enabled);
    }

    #[test]
    fn session_config_migrates_missing_or_zero_version() {
        let raw = serde_json::json!({
            "version": 0,
            "sessionId": "",
            "hostSurface": "cli",
            "model": "gpt-test"
        });

        let config = AgentSessionConfig::from_versioned_json(raw).unwrap();

        assert_eq!(config.version, RUNTIME_PROTOCOL_VERSION);
        assert!(!config.session_id.trim().is_empty());
        assert_eq!(config.host_surface, RuntimeHostSurface::Cli);
        assert_eq!(config.model.as_deref(), Some("gpt-test"));
    }

    #[test]
    fn runtime_package_context_projects_package_host_visibility() {
        let snapshot = crate::package_host::PackageHostSnapshot::new(vec![
            crate::package_host::PackageHostRecord {
                id: "pkg-enabled".to_string(),
                version: None,
                state: crate::package_host::PackageLifecycleState::Enabled,
                health: crate::package_host::PackageHealthState::Healthy,
                dependencies: Vec::new(),
                settings_surfaces: Vec::new(),
                permissions: Vec::new(),
                components: Vec::new(),
            },
            crate::package_host::PackageHostRecord {
                id: "pkg-disabled".to_string(),
                version: None,
                state: crate::package_host::PackageLifecycleState::Disabled,
                health: crate::package_host::PackageHealthState::Healthy,
                dependencies: Vec::new(),
                settings_surfaces: Vec::new(),
                permissions: Vec::new(),
                components: Vec::new(),
            },
            crate::package_host::PackageHostRecord {
                id: "pkg-unhealthy".to_string(),
                version: None,
                state: crate::package_host::PackageLifecycleState::Enabled,
                health: crate::package_host::PackageHealthState::Unhealthy,
                dependencies: Vec::new(),
                settings_surfaces: Vec::new(),
                permissions: Vec::new(),
                components: Vec::new(),
            },
        ]);

        let context = RuntimePackageContext::from_package_host_snapshot(&snapshot);

        assert_eq!(context.enabled_package_ids, vec!["pkg-enabled".to_string()]);
        assert_eq!(
            context.disabled_package_ids,
            vec!["pkg-disabled".to_string(), "pkg-unhealthy".to_string()]
        );
    }

    #[test]
    fn runtime_turn_events_accept_one_terminal_event() {
        let events = vec![
            AgentRunEvent::status_update(
                "run-1",
                Some("turn-1"),
                1,
                AgentRunPhase::Routing,
                "Route selected: Direct",
                Some("running"),
                None,
            ),
            AgentRunEvent::from_agent_event(&AgentEvent::Done {
                message: crate::llm::Message::text(crate::llm::Role::Assistant, "done"),
                usage_total: crate::llm::Usage::default(),
                last_prompt_tokens: 0,
                context_breakdown: None,
                assistant_message_id: None,
                cached: false,
                finish_reason: Some("stop".to_string()),
            })
            .with_context(Some("run-1"), Some("turn-1"), Some(2)),
        ];

        let report = validate_runtime_turn_events(&events).unwrap();

        assert_eq!(report.run_id, "run-1");
        assert_eq!(report.turn_id, "turn-1");
        assert_eq!(report.terminal_status, RuntimeTerminalStatus::Completed);
        assert_eq!(report.event_count, 2);
    }

    #[test]
    fn resumable_pause_is_a_nonterminal_turn_state() {
        let event = AgentRunEvent::status_update(
            "run-1",
            Some("turn-1"),
            1,
            AgentRunPhase::Paused,
            "Paused with a resumable checkpoint",
            Some("paused"),
            None,
        );

        assert!(!event.is_terminal());
        assert_eq!(RuntimeTerminalStatus::from_run_event(&event), None);
        assert_eq!(
            serde_json::to_value(AgentTurnState::Paused).unwrap(),
            serde_json::json!("paused")
        );
        assert_eq!(
            serde_json::from_value::<AgentTurnState>(serde_json::json!("paused")).unwrap(),
            AgentTurnState::Paused
        );
    }

    #[test]
    fn legacy_paused_terminal_status_remains_readable() {
        let event = AgentRunEvent::terminal_status(
            "run-1",
            Some("turn-1"),
            1,
            "Legacy paused run",
            "paused",
            None,
        );

        assert_eq!(
            RuntimeTerminalStatus::from_run_event(&event),
            Some(RuntimeTerminalStatus::Paused)
        );
        assert_eq!(
            serde_json::from_value::<RuntimeTerminalStatus>(serde_json::json!("paused")).unwrap(),
            RuntimeTerminalStatus::Paused
        );
    }

    #[test]
    fn runtime_contract_ignores_legacy_pause_when_a_later_terminal_closes_the_run() {
        let events = vec![
            AgentRunEvent::terminal_status(
                "run-1",
                Some("turn-1"),
                1,
                "Legacy paused run",
                "paused",
                None,
            ),
            AgentRunEvent::status_update(
                "run-1",
                Some("turn-1"),
                2,
                AgentRunPhase::Responding,
                "Resumed",
                Some("running"),
                None,
            ),
            AgentRunEvent::terminal_status(
                "run-1",
                Some("turn-1"),
                3,
                "Completed after resume",
                "completed",
                None,
            ),
        ];

        let report = validate_runtime_turn_events(&events).unwrap();
        assert_eq!(report.event_count, 3);
        assert_eq!(report.terminal_status, RuntimeTerminalStatus::Completed);
    }

    #[test]
    fn runtime_turn_events_reject_sequence_gap() {
        let events = vec![
            AgentRunEvent::status_update(
                "run-1",
                Some("turn-1"),
                1,
                AgentRunPhase::Routing,
                "Route selected: Direct",
                Some("running"),
                None,
            ),
            AgentRunEvent::terminal_error("run-1", Some("turn-1"), 3, "failed", "failed", None),
        ];

        assert_eq!(
            validate_runtime_turn_events(&events).unwrap_err(),
            RuntimeProtocolError::EventSequenceGap {
                expected: 2,
                actual: 3
            }
        );
    }

    #[test]
    fn runtime_turn_events_reject_multiple_terminal_events() {
        let events = vec![
            AgentRunEvent::terminal_error("run-1", Some("turn-1"), 1, "failed", "failed", None),
            AgentRunEvent {
                version: AGENT_RUN_EVENT_VERSION,
                run_id: "run-1".to_string(),
                turn_id: "turn-1".to_string(),
                event_seq: 2,
                kind: AgentRunEventKind::Done,
                phase: AgentRunPhase::Done,
                visibility: AgentRunEventVisibility::User,
                persistence: AgentRunEventPersistence::Durable,
                display_kind: AgentRunDisplayKind::Completion,
                importance: AgentRunEventImportance::High,
                label: "done".to_string(),
                status: Some("completed".to_string()),
                payload: serde_json::json!({ "message": "done" }),
                created_at: None,
            },
        ];

        assert_eq!(
            validate_runtime_turn_events(&events).unwrap_err(),
            RuntimeProtocolError::TerminalEventCount { count: 2 }
        );
    }
}
