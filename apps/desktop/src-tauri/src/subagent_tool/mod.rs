use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures::stream::{FuturesUnordered, StreamExt};
use log::warn;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};

use crate::delegation_scheduler::{
    with_optional_timeout, BudgetSnapshot, DelegationLimitPolicy, DelegationLimitsV2,
    DelegationScheduler as SubagentBudgetController,
};
use crate::subagent_lifecycle::{
    RegisterSubagentRequest, SubagentEventBridge, SubagentLifecycleEventKind,
    SubagentLifecycleRuntime, SubagentLifecycleStatus,
};

use nexa_core::agent::context::estimate_tool_tokens_for_model;
use nexa_core::agent::{
    llm_streaming_disabled_by_env, AgentConfig, AgentEvent, AgentExecutor, AgentRequestKind,
    AgentSteeringMessage, CancellationToken,
};
use nexa_core::conversation::conversation_message_llm_context_content;
use nexa_core::conversation::memory::{
    estimate_tokens_for_model, ContextWindowAuthority, ResolvedContextWindow,
};
#[cfg(test)]
use nexa_core::conversation::memory::{model_context_window, resolve_model_context_window};
use nexa_core::db::Database;
use nexa_core::error::CoreError;
use nexa_core::llm::message_validation::{
    normalize_assistant_message, validate_message_sequence, InvalidAssistantHandling,
    MessageNormalizationContext, MessageSource,
};
use nexa_core::llm::{
    create_provider, provider_uses_non_streaming_fallback, CompletionRequest, ContentPart, Message,
    ProviderConfig, ProviderType, ReasoningEffort, Role, Usage,
};
use nexa_core::provider_catalog::{
    model_capabilities_from_catalog, model_limits_from_catalog,
    resolve_endpoint_model_context_window,
};
use nexa_core::search;
use nexa_core::skills::Skill;
use nexa_core::task_run::AgentTaskRuntime;
use nexa_core::task_timeline::TaskTimelineEvent;
use nexa_core::tools::{Tool, ToolCategory, ToolRegistry, ToolResult};
use nexa_core::workflow_catalog::{
    workflow_template_by_id, workflow_template_id_values, WorkflowTemplateDefinition,
};
use nexa_core::workflow_ir::ModelRoutingClass;

pub struct SubagentTool {
    runtime: DelegationRuntime,
}

#[derive(Default)]
pub struct SubagentModelsTool {
    assignments: Option<Arc<nexa_core::runtime::WorkerRoutes>>,
}

impl SubagentModelsTool {
    pub(crate) fn from_runtime(runtime: &DelegationRuntime) -> Self {
        Self {
            assignments: runtime.worker_routes.clone(),
        }
    }
}

pub struct SubagentBatchTool {
    runtime: DelegationRuntime,
}

pub struct JudgeSubagentResultsTool {
    runtime: DelegationRuntime,
}

pub struct ObserveSubagentBatchTool {
    runtime: DelegationRuntime,
}

pub struct SubagentLifecycleTool {
    runtime: DelegationRuntime,
    action: SubagentLifecycleAction,
}

#[derive(Clone, Copy)]
enum SubagentLifecycleAction {
    Observe,
    Wait,
    SendInput,
    Cancel,
    Close,
}

struct DelegationBatchState {
    agent_ids: Vec<String>,
    expected_workers: usize,
    results: BTreeMap<usize, SubagentRunArtifact>,
    completion_order: Vec<usize>,
    cancel_tokens: Vec<CancellationToken>,
    changed: Arc<tokio::sync::Notify>,
}

struct DelegationBatchSnapshot {
    agent_ids: Vec<String>,
    expected_workers: usize,
    completed_workers: usize,
    cursor: u64,
    reset: bool,
    runs: Vec<SubagentRunArtifact>,
    outcome: &'static str,
    blocked_workers: usize,
}

struct WorkerHandleOwner {
    lifecycle: SubagentLifecycleRuntime,
    ids: StdMutex<Vec<String>>,
    uncollected: StdMutex<BTreeSet<String>>,
    restored: OnceLock<completion::Restored>,
}

mod completion;

impl Drop for WorkerHandleOwner {
    fn drop(&mut self) {
        if let Ok(ids) = self.ids.get_mut() {
            self.lifecycle.release_owned_handles(ids);
        }
    }
}

#[derive(Clone)]
struct WorkerExecutionServices {
    approval: nexa_core::approval::ApprovalCallback,
    visual: nexa_core::agent::ToolVisualInterpreter,
    // Workers may outlive an early batch result. Do not keep the parent
    // stream open after its owner finishes.
    events: mpsc::WeakSender<AgentEvent>,
}

#[derive(Clone)]
pub struct DelegationRuntime {
    provider_config: ProviderConfig,
    base_config: AgentConfig,
    allowed_tools: Option<Vec<String>>,
    allowed_skill_ids: Option<Vec<String>>,
    parent_task_run_id: Option<String>,
    parent_conversation_id: Option<String>,
    tool_registry: Arc<StdMutex<Option<ToolRegistry>>>,
    sessions: Arc<StdMutex<HashMap<String, SubagentSessionSnapshot>>>,
    skill_index: Arc<OnceLock<SkillIndexSnapshot>>,
    batches: Arc<StdMutex<HashMap<String, DelegationBatchState>>>,
    lifecycle: SubagentLifecycleRuntime,
    worker_handles: Arc<WorkerHandleOwner>,
    budget: SubagentBudgetController,
    cancel_token: CancellationToken,
    parent_runtime: Option<crate::agent_runtime::AgentRuntimeKind>,
    parent_connection_id: Option<String>,
    worker_routes: Option<Arc<nexa_core::runtime::WorkerRoutes>>,
    worker_lane: Option<crate::delegation_scheduler::DelegationLane>,
    execution_services: Arc<StdMutex<Option<WorkerExecutionServices>>>,
}

impl SubagentTool {
    pub fn from_runtime(runtime: DelegationRuntime) -> Self {
        Self { runtime }
    }
}

impl SubagentBatchTool {
    pub fn from_runtime(runtime: DelegationRuntime) -> Self {
        Self { runtime }
    }
}

impl JudgeSubagentResultsTool {
    pub fn from_runtime(runtime: DelegationRuntime) -> Self {
        Self { runtime }
    }
}

impl ObserveSubagentBatchTool {
    pub fn from_runtime(runtime: DelegationRuntime) -> Self {
        Self { runtime }
    }
}

impl SubagentLifecycleTool {
    pub fn all(runtime: DelegationRuntime) -> Vec<Self> {
        [
            SubagentLifecycleAction::Observe,
            SubagentLifecycleAction::Wait,
            SubagentLifecycleAction::SendInput,
            SubagentLifecycleAction::Cancel,
            SubagentLifecycleAction::Close,
        ]
        .into_iter()
        .map(|action| Self {
            runtime: runtime.clone(),
            action,
        })
        .collect()
    }
}

/// Settings and both spawn schemas describe the same set of possible tools.
/// Launch still intersects this ceiling with the current role and isolation.
pub(crate) fn delegable_tools(
    registry: &ToolRegistry,
    selection: Option<&[String]>,
    private_workspace: bool,
) -> Vec<String> {
    let read_only = registry.read_only_worker().tool_names();
    normalize_allowed_tools(selection, &registry.tool_names())
        .into_iter()
        .filter(|name| {
            can_delegate(name)
                && (read_only.contains(name)
                    || (private_workspace && nexa_core::workspace::worker::supports_tool(name)))
        })
        .collect()
}

impl DelegationRuntime {
    fn register_worker(
        &self,
        request: RegisterSubagentRequest,
    ) -> Result<crate::subagent_lifecycle::SubagentWorkerRegistration, CoreError> {
        let mut ids = self
            .worker_handles
            .ids
            .lock()
            .map_err(|_| CoreError::Internal("worker handle owner is unavailable".into()))?;
        let registration = self.lifecycle.register(request)?;
        ids.push(registration.agent_id.clone());
        self.worker_handles.track(&registration.agent_id);
        Ok(registration)
    }

    fn scope_spawn_schema(&self, mut schema: serde_json::Value, batch: bool) -> serde_json::Value {
        if let Ok(registry) = self.get_tool_registry() {
            let private_workspace = self.parent_conversation_id.is_some()
                && registry
                    .workspace()
                    .is_some_and(|workspace| workspace.cwd().is_some());
            let allowed =
                delegable_tools(&registry, self.allowed_tools.as_deref(), private_workspace);
            let properties = if batch {
                &mut schema["properties"]["tasks"]["items"]["properties"]
            } else {
                &mut schema["properties"]
            };
            if let Some(routes) = &self.worker_routes {
                let slots = routes
                    .assigned()
                    .map(|(job, _)| job)
                    .collect::<Vec<_>>()
                    .join(", ");
                properties["model_policy"]["description"] = serde_json::json!(format!(
                    "The user assigned these worker roles: {slots}. Omit connection, model and effort overrides. Use role_id researcher/planner or fast for research, verifier/critic or independentReviewer for review, otherwise general. Unassigned specialists use general, then inherit the parent. Assign roles according to the work."
                ));
                properties["agent_config_id"]["description"] = serde_json::json!(
                    "Leave unset for user-assigned roles. Never change a worker's role to bypass its assigned connection. Unassigned alternatives require an explicit user request and list_subagent_models."
                );
            }
            if !private_workspace {
                properties["isolation"]["enum"] = serde_json::json!(["inherit"]);
                properties["isolation"]["description"] = serde_json::json!(
                    "Read-only delegation. Keep shell and write checks with the parent until this chat has a workspace folder."
                );
            }
            if allowed.is_empty() {
                properties["allowed_tools"]["maxItems"] = serde_json::json!(0);
            } else {
                properties["allowed_tools"]["items"]["enum"] = serde_json::json!(allowed);
            }
        }
        schema
    }

    pub fn new(
        provider_config: ProviderConfig,
        base_config: AgentConfig,
        allowed_tools: Option<Vec<String>>,
        allowed_skill_ids: Option<Vec<String>>,
        lifecycle: SubagentLifecycleRuntime,
        cancel_token: CancellationToken,
        parent_task_run_id: Option<String>,
        parent_conversation_id: Option<String>,
    ) -> Self {
        let budget = SubagentBudgetController::new(&base_config);
        let worker_handles = Arc::new(WorkerHandleOwner {
            lifecycle: lifecycle.clone(),
            ids: StdMutex::new(Vec::new()),
            uncollected: StdMutex::default(),
            restored: OnceLock::new(),
        });
        Self {
            provider_config,
            base_config,
            allowed_tools,
            allowed_skill_ids,
            parent_task_run_id,
            parent_conversation_id,
            tool_registry: Arc::new(StdMutex::new(None)),
            sessions: Arc::new(StdMutex::new(HashMap::new())),
            skill_index: Arc::new(OnceLock::new()),
            batches: Arc::new(StdMutex::new(HashMap::new())),
            lifecycle,
            worker_handles,
            budget,
            cancel_token,
            parent_runtime: None,
            parent_connection_id: None,
            worker_routes: None,
            worker_lane: None,
            execution_services: Arc::new(StdMutex::new(None)),
        }
    }

    pub fn set_tool_registry(&self, registry: ToolRegistry) {
        // Delegation tools own this runtime. Retaining them here creates
        // runtime -> registry -> tool -> runtime cycles, leaking every turn's
        // provider, context snapshots and completed worker histories.
        let worker_tools: Vec<String> = registry
            .tool_names()
            .into_iter()
            .filter(|name| can_delegate(name))
            .collect();
        if let Ok(mut slot) = self.tool_registry.lock() {
            *slot = Some(registry.filtered(&worker_tools));
        }
    }

    pub fn restore_accounting(&self, db: &Database) {
        if let (Some(run), Some(conversation)) = (
            self.parent_task_run_id.as_deref(),
            self.parent_conversation_id.as_deref(),
        ) {
            if let Err(error) = self
                .budget
                .bind_resume_accounting(db.clone(), run, conversation)
            {
                self.budget.block_accounting(error.to_string());
            } else if let Err(error) = self.worker_handles.restore(db, run, conversation) {
                self.budget.block_accounting(error.to_string());
            }
        }
    }

    pub fn with_parent_runtime(mut self, kind: crate::agent_runtime::AgentRuntimeKind) -> Self {
        self.parent_runtime = Some(kind);
        self
    }

    pub(crate) fn set_worker_routes(
        &mut self,
        parent: String,
        routes: Option<nexa_core::runtime::WorkerRoutes>,
    ) {
        self.parent_connection_id = Some(parent);
        self.worker_routes = routes.map(Arc::new);
    }

    pub fn set_execution_services(
        &self,
        approval: nexa_core::approval::ApprovalCallback,
        visual: nexa_core::agent::ToolVisualInterpreter,
        events: mpsc::WeakSender<AgentEvent>,
    ) {
        *self
            .execution_services
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(WorkerExecutionServices {
            approval,
            visual,
            events,
        });
    }

    fn get_tool_registry(&self) -> Result<ToolRegistry, CoreError> {
        self.tool_registry
            .lock()
            .map_err(|_| {
                CoreError::Internal("delegation runtime tool registry lock poisoned".into())
            })?
            .clone()
            .ok_or_else(|| {
                CoreError::Internal("delegation runtime tool registry not initialized".into())
            })
    }

    fn scoped_to_worker(&self, cancel_token: CancellationToken) -> Self {
        Self {
            provider_config: self.provider_config.clone(),
            base_config: self.base_config.clone(),
            allowed_tools: self.allowed_tools.clone(),
            allowed_skill_ids: self.allowed_skill_ids.clone(),
            parent_task_run_id: self.parent_task_run_id.clone(),
            parent_conversation_id: self.parent_conversation_id.clone(),
            tool_registry: Arc::clone(&self.tool_registry),
            sessions: Arc::clone(&self.sessions),
            skill_index: Arc::clone(&self.skill_index),
            batches: Arc::clone(&self.batches),
            lifecycle: self.lifecycle.clone(),
            worker_handles: Arc::clone(&self.worker_handles),
            budget: self.budget.clone(),
            cancel_token,
            parent_runtime: self.parent_runtime.clone(),
            parent_connection_id: self.parent_connection_id.clone(),
            worker_routes: self.worker_routes.clone(),
            worker_lane: self.worker_lane,
            execution_services: Arc::clone(&self.execution_services),
        }
    }

    fn get_session_snapshot(&self, task_id: &str) -> Option<SubagentSessionSnapshot> {
        self.sessions
            .lock()
            .ok()
            .and_then(|sessions| sessions.get(task_id).cloned())
    }

    fn restore_session_snapshot(
        &self,
        db: &Database,
        task_id: &str,
    ) -> Option<SubagentSessionSnapshot> {
        if let Some(snapshot) = self.get_session_snapshot(task_id) {
            return Some(snapshot);
        }
        // Only receipts owned by this exact parent run may restore a session.
        let parent = self.parent_task_run_id.as_deref()?;
        let runs = db.list_agent_subtask_runs(parent).ok()?;
        let run = runs
            .iter()
            .rev()
            .filter_map(|row| row.output.as_ref()?.get("run"))
            .find(|run| {
                run.get("sessionId").and_then(serde_json::Value::as_str) == Some(task_id)
            })?;
        let snapshot = SubagentSessionSnapshot {
            route_fingerprint: run
                .pointer("/contextSnapshot/routeFingerprint")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
            name: run
                .get("name")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
            task_id: task_id.to_string(),
            last_run_id: run.get("id")?.as_str()?.to_string(),
            task: run.get("task")?.as_str()?.to_string(),
            role_id: run
                .get("roleId")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
            role_name: run
                .get("roleName")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
            result: resumable_worker_result(
                run.get("result")?.as_str()?,
                run.get("status")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("unknown"),
                run.get("errorMessage").and_then(serde_json::Value::as_str),
                run.get("isError")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false),
            ),
            finish_reason: run
                .get("finishReason")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
            usage_total: serde_json::from_value(run.get("usageTotal")?.clone()).ok()?,
            tool_event_count: run
                .get("toolEvents")
                .and_then(serde_json::Value::as_array)
                .map_or(0, Vec::len),
        };
        self.save_session_snapshot(snapshot.clone());
        Some(snapshot)
    }

    fn inherit_worker_name(&self, db: &Database, args: &mut SpawnSubagentArgs) {
        if args.name.is_none() {
            args.name = args
                .task_id
                .as_deref()
                .and_then(|id| self.restore_session_snapshot(db, id))
                .and_then(|session| session.name);
        }
    }

    fn save_session_snapshot(&self, snapshot: SubagentSessionSnapshot) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.insert(snapshot.task_id.clone(), snapshot);
        }
    }

    fn register_batch(&self, batch_id: &str, expected_workers: usize) {
        if let Ok(mut batches) = self.batches.lock() {
            batches.insert(
                batch_id.to_string(),
                DelegationBatchState {
                    agent_ids: Vec::with_capacity(expected_workers),
                    expected_workers,
                    results: BTreeMap::new(),
                    completion_order: Vec::with_capacity(expected_workers),
                    cancel_tokens: Vec::with_capacity(expected_workers),
                    changed: Arc::new(tokio::sync::Notify::new()),
                },
            );
        }
    }

    fn add_batch_worker(&self, batch_id: &str, id: &str, token: CancellationToken) {
        if let Ok(mut batches) = self.batches.lock() {
            if let Some(batch) = batches.get_mut(batch_id) {
                batch.agent_ids.push(id.to_owned());
                batch.cancel_tokens.push(token);
            }
        }
    }

    fn record_batch_result(&self, batch_id: &str, index: usize, run: SubagentRunArtifact) {
        let changed = if let Ok(mut batches) = self.batches.lock() {
            if let Some(batch) = batches.get_mut(batch_id) {
                if batch.results.contains_key(&index) {
                    return;
                }
                batch.results.insert(index, run);
                batch.completion_order.push(index);
                Some(Arc::clone(&batch.changed))
            } else {
                None
            }
        } else {
            None
        };
        if let Some(changed) = changed {
            changed.notify_waiters();
        }
    }

    fn batch_snapshot(
        &self,
        batch_id: &str,
        after_seq: Option<u64>,
    ) -> Option<DelegationBatchSnapshot> {
        self.batches.lock().ok().and_then(|batches| {
            batches.get(batch_id).map(|batch| {
                let cursor = batch.completion_order.len() as u64;
                let reset = after_seq.is_some_and(|after| after > cursor);
                let after = if reset { 0 } else { after_seq.unwrap_or(0) };
                // Cursor order follows completion, while response order follows
                // original task index for deterministic synthesis.
                let selected: BTreeSet<_> = batch
                    .completion_order
                    .iter()
                    .skip(after as usize)
                    .copied()
                    .collect();
                DelegationBatchSnapshot {
                    agent_ids: selected
                        .iter()
                        .filter_map(|i| batch.agent_ids.get(*i).cloned())
                        .collect(),
                    expected_workers: batch.expected_workers,
                    completed_workers: batch.results.len(),
                    cursor,
                    reset,
                    outcome: if batch.results.len() < batch.expected_workers {
                        "running"
                    } else if batch.results.values().any(|run| run.is_error) {
                        "failed"
                    } else {
                        "completed"
                    },
                    blocked_workers: batch
                        .results
                        .values()
                        .filter(|run| {
                            run.error_message
                                .as_deref()
                                .is_some_and(|error| error.contains("dependency_failed:"))
                        })
                        .count(),
                    runs: selected
                        .into_iter()
                        .filter_map(|index| batch.results.get(&index).cloned())
                        .collect(),
                }
            })
        })
    }

    fn batch_notification(&self, batch_id: &str) -> Option<Arc<tokio::sync::Notify>> {
        self.batches
            .lock()
            .ok()?
            .get(batch_id)
            .map(|batch| Arc::clone(&batch.changed))
    }

    fn batch_progress(&self, batch_id: &str) -> Option<(usize, u64)> {
        self.batches
            .lock()
            .ok()?
            .get(batch_id)
            .map(|batch| (batch.expected_workers, batch.completion_order.len() as u64))
    }

    fn cancel_batch(&self, batch_id: &str) -> bool {
        let Some(tokens) = self.batches.lock().ok().and_then(|batches| {
            batches
                .get(batch_id)
                .map(|batch| batch.cancel_tokens.clone())
        }) else {
            return false;
        };
        for token in tokens {
            token.cancel();
        }
        true
    }

    fn context_snapshot(
        &self,
        db: &Database,
        model: &str,
        context_limit: Option<u32>,
        handoff_token_budget: u32,
    ) -> Arc<DelegationContextSnapshot> {
        // The core projection owns fork generation and source validation. A
        // second cache keyed only by model/budget resurrected pre-fork history.
        Arc::new(load_delegation_context_snapshot(
            db,
            self.parent_conversation_id.as_deref(),
            model,
            context_limit,
            handoff_token_budget,
        ))
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct SpawnSubagentArgs {
    #[serde(default)]
    name: Option<String>,
    task: String,
    #[serde(skip)]
    stage_handoff: WorkflowStageHandoff,
    #[serde(flatten)]
    route: SubagentRouteArgs,
    #[serde(default)]
    task_id: Option<String>,
    #[serde(default)]
    role_id: Option<String>,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    model_policy: Option<ModelRoutingClass>,
    #[serde(default)]
    context: Option<String>,
    #[serde(default)]
    expected_output: Option<String>,
    #[serde(default)]
    max_iterations: Option<u32>,
    #[serde(default)]
    timeout_secs: Option<u32>,
    #[serde(default)]
    acceptance_criteria: Option<Vec<String>>,
    #[serde(default)]
    evidence_chunk_ids: Option<Vec<String>>,
    #[serde(default)]
    source_ids: Option<Vec<String>>,
    #[serde(default)]
    allowed_tools: Option<Vec<String>>,
    #[serde(default)]
    parallel_group: Option<String>,
    #[serde(default)]
    deliverable_style: Option<String>,
    #[serde(default)]
    return_sections: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct BatchSubagentTaskArgs {
    #[serde(default)]
    name: Option<String>,
    #[serde(flatten)]
    route: SubagentRouteArgs,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    depends_on: Vec<String>,
    #[serde(default)]
    task_id: Option<String>,
    task: String,
    #[serde(default)]
    role_id: Option<String>,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    model_policy: Option<ModelRoutingClass>,
    #[serde(default)]
    context: Option<String>,
    #[serde(default)]
    expected_output: Option<String>,
    #[serde(default)]
    max_iterations: Option<u32>,
    #[serde(default)]
    timeout_secs: Option<u32>,
    #[serde(default)]
    acceptance_criteria: Option<Vec<String>>,
    #[serde(default)]
    evidence_chunk_ids: Option<Vec<String>>,
    #[serde(default)]
    source_ids: Option<Vec<String>>,
    #[serde(default)]
    allowed_tools: Option<Vec<String>>,
    #[serde(default)]
    parallel_group: Option<String>,
    #[serde(default)]
    deliverable_style: Option<String>,
    #[serde(default)]
    return_sections: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct SpawnSubagentBatchArgs {
    #[serde(default)]
    strategy: BatchStrategy,
    #[serde(default)]
    tasks: Vec<BatchSubagentTaskArgs>,
    #[serde(default)]
    batch_goal: Option<String>,
    #[serde(default)]
    workflow_template: Option<String>,
    #[serde(default)]
    parallel_group: Option<String>,
    #[serde(default)]
    max_parallel: Option<u32>,
    #[serde(default)]
    completion_policy: Option<String>,
    #[serde(default)]
    quorum: Option<u32>,
    #[serde(default)]
    deadline_ms: Option<u64>,
    #[serde(default)]
    cancel_remaining: Option<bool>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum BatchStrategy {
    #[default]
    Parallel,
    Sharded,
    Arena,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ObserveSubagentBatchArgs {
    batch_id: String,
    #[serde(default)]
    wait_ms: Option<u64>,
    #[serde(default)]
    after_seq: Option<u64>,
    #[serde(default)]
    cancel_remaining: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubagentLifecycleArgs {
    agent_id: String,
    #[serde(default)]
    after_seq: Option<u64>,
    #[serde(default)]
    wait_ms: Option<u64>,
    #[serde(default)]
    input: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case")]
enum DelegationCompletionPolicy {
    All,
    Quorum { required: usize },
    FirstSuccess,
    Deadline { deadline_ms: u64 },
    ParentDecides,
}

impl DelegationCompletionPolicy {
    fn resolve(args: &SpawnSubagentBatchArgs, worker_count: usize) -> Result<Self, CoreError> {
        let mode = args
            .completion_policy
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("all")
            .to_ascii_lowercase();
        match mode.as_str() {
            "all" => Ok(Self::All),
            "quorum" => {
                let required = args.quorum.unwrap_or_else(|| {
                    u32::try_from(worker_count.saturating_div(2).saturating_add(1))
                        .unwrap_or(u32::MAX)
                }) as usize;
                if required == 0 || required > worker_count {
                    return Err(CoreError::InvalidInput(format!(
                        "spawn_subagent_batch quorum must be between 1 and {worker_count}"
                    )));
                }
                Ok(Self::Quorum { required })
            }
            "first_success" | "firstsuccess" => Ok(Self::FirstSuccess),
            "deadline" => Ok(Self::Deadline {
                deadline_ms: args.deadline_ms.unwrap_or(60_000).clamp(250, 3_600_000),
            }),
            "parent_decides" | "parentdecides" => Ok(Self::ParentDecides),
            _ => Err(CoreError::InvalidInput(format!(
                "Unsupported spawn_subagent_batch completion_policy '{mode}'"
            ))),
        }
    }

    fn is_satisfied<'a>(
        &self,
        runs: impl IntoIterator<Item = &'a SubagentRunArtifact>,
        pending: usize,
    ) -> bool {
        let (settled, successes) = runs.into_iter().fold((0, 0), |(settled, successes), run| {
            (settled + 1, successes + usize::from(!run.is_error))
        });
        match self {
            Self::All | Self::Deadline { .. } => pending == 0,
            Self::Quorum { required } => successes >= *required,
            Self::FirstSuccess => successes > 0,
            // Return after the first settled result. The parent can then wait
            // for more evidence or cancel residual workers through the
            // observe_subagent_batch decision channel.
            Self::ParentDecides => settled > 0 || pending == 0,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct JudgeCandidateArgs {
    id: String,
    #[serde(default)]
    label: Option<String>,
    result: String,
    #[serde(default)]
    evidence_summary: Option<String>,
    #[serde(default)]
    concerns: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, Serialize)]
struct JudgeSubagentResultsArgs {
    candidates: Vec<JudgeCandidateArgs>,
    #[serde(default)]
    task: Option<String>,
    #[serde(default)]
    rubric: Option<Vec<String>>,
    #[serde(default)]
    decision_mode: Option<String>,
    #[serde(default)]
    required_winner_count: Option<u32>,
    #[serde(default)]
    expected_output: Option<String>,
    #[serde(default)]
    parallel_group: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct SubagentRuntimeIdentity {
    provider: String,
    model: String,
}

#[derive(Default)]
struct EventCapture {
    partial_output: String,
    runtime_identity: Option<SubagentRuntimeIdentity>,
    usage_total: Usage,
    finish_reason: Option<String>,
    tool_events: Vec<serde_json::Value>,
    thinking: Vec<String>,
    error_message: Option<String>,
}

#[derive(Clone)]
struct SkillIndexSnapshot {
    generation: String,
    skills: Arc<[Skill]>,
}

#[derive(Clone)]
struct DelegationContextSnapshot {
    id: String,
    selected_message_ids: Arc<[String]>,
    messages: Arc<[Message]>,
    token_estimate: u32,
    context_limit: Option<u32>,
    handoff_token_budget: u32,
    dropped_invalid_messages: usize,
}

#[derive(Debug, Clone, Serialize)]
struct EvidenceHandoffItem {
    chunk_id: String,
    path: String,
    title: String,
    excerpt: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AppliedSkillRef {
    id: String,
    name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SubagentSessionSnapshot {
    #[serde(skip)]
    route_fingerprint: Option<String>,
    name: Option<String>,
    task_id: String,
    last_run_id: String,
    task: String,
    role_id: Option<String>,
    role_name: Option<String>,
    result: String,
    finish_reason: Option<String>,
    usage_total: Usage,
    tool_event_count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SubagentRunArtifact {
    #[serde(skip_serializing_if = "Option::is_none")]
    candidate: Option<nexa_core::workspace::worker::WorkerCandidate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    runtime_identity: Option<SubagentRuntimeIdentity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recovery_required: Option<nexa_core::error::AgentRecoveryRequirement>,
    verification_source: Option<nexa_core::workflow_verification::VerificationSourceState>,
    name: Option<String>,
    id: String,
    session_id: String,
    resumed_from_task_id: Option<String>,
    previous_session: Option<SubagentSessionSnapshot>,
    status: String,
    depends_on: Vec<String>,
    predecessor_results: Vec<WorkflowDependencyEvidence>,
    task: String,
    role_id: Option<String>,
    role_name: Option<String>,
    role: Option<String>,
    model_policy: Option<ModelRoutingClass>,
    effective_model: Option<String>,
    model_route_fallback: bool,
    expected_output: Option<String>,
    acceptance_criteria: Option<Vec<String>>,
    evidence_chunk_ids: Option<Vec<String>>,
    evidence_handoff: Vec<EvidenceHandoffItem>,
    requested_source_scope: Option<Vec<String>>,
    effective_source_scope: Vec<String>,
    requested_allowed_tools: Option<Vec<String>>,
    allowed_tools: Vec<String>,
    allowed_skills: Vec<AppliedSkillRef>,
    parallel_group: Option<String>,
    deliverable_style: Option<String>,
    return_sections: Option<Vec<String>>,
    result: String,
    finish_reason: Option<String>,
    usage_total: Usage,
    tool_events: Vec<serde_json::Value>,
    thinking: Option<Vec<String>>,
    source_scope_applied: bool,
    is_error: bool,
    error_message: Option<String>,
    preflight_failure: Option<SubagentPreflightFailure>,
    preflight: Option<SubagentPreflightReport>,
    context_snapshot: Option<serde_json::Value>,
    effective_model_budgets: Option<serde_json::Value>,
}

fn subtask_role_label(
    args: &SpawnSubagentArgs,
    role_profile: Option<&SubagentRoleProfile>,
    fallback: &str,
) -> String {
    role_profile
        .map(|profile| profile.label.to_string())
        .or_else(|| args.role.as_ref().map(|role| role.trim().to_string()))
        .filter(|role| !role.is_empty())
        .unwrap_or_else(|| fallback.to_string())
}

#[allow(clippy::too_many_arguments)]
fn subtask_input_payload(
    kind: &str,
    call_label: &str,
    worker_id: Option<&str>,
    args: &SpawnSubagentArgs,
    role_profile: Option<&SubagentRoleProfile>,
    effective_source_scope: &[String],
    effective_allowed_tools: &[String],
    applied_skill_refs: &[AppliedSkillRef],
    reserved_tokens: u32,
    timeout_secs: Option<u64>,
) -> serde_json::Value {
    serde_json::json!({
        "kind": kind,
        "callLabel": call_label,
        "workerId": worker_id,
        "taskId": &args.task_id,
        "task": &args.task,
        "name": &args.name,
        "roleId": role_profile.map(|profile| profile.id),
        "roleName": role_profile.map(|profile| profile.label),
        "role": &args.role,
        "modelPolicy": &args.model_policy,
        "requestedRoute": &args.route,
        "context": &args.context,
        "expectedOutput": &args.expected_output,
        "acceptanceCriteria": &args.acceptance_criteria,
        "evidenceChunkIds": &args.evidence_chunk_ids,
        "requestedSourceScope": &args.source_ids,
        "effectiveSourceScope": effective_source_scope,
        "requestedAllowedTools": &args.allowed_tools,
        "allowedTools": effective_allowed_tools,
        "allowedSkills": applied_skill_refs,
        "parallelGroup": &args.parallel_group,
        "deliverableStyle": &args.deliverable_style,
        "returnSections": &args.return_sections,
        "maxIterations": args.max_iterations,
        "timeoutSecs": timeout_secs,
        "reservedTokens": reserved_tokens,
        "dependsOn": &args.stage_handoff.depends_on,
        "predecessorResults": args.stage_handoff.evidence(),
    })
}

fn record_subtask_event(
    db: &Database,
    parent_run_id: &str,
    label: &str,
    status: &str,
    payload: Option<&serde_json::Value>,
) {
    let timeline_event = TaskTimelineEvent::subtask(label, status, payload);
    if let Err(err) =
        AgentTaskRuntime::new(db).record_timeline_event(parent_run_id, &timeline_event)
    {
        warn!("Failed to record subtask event for {parent_run_id}: {err}");
    }
}

#[allow(clippy::too_many_arguments)]
fn record_subagent_launch_metric(
    db: &Database,
    parent_run_id: &str,
    subtask_run_id: &str,
    call_label: &str,
    stage: &str,
    elapsed_ms: Option<u64>,
    provider_invocation_id: Option<&str>,
    measurement_status: &str,
) {
    record_subtask_event(
        db,
        parent_run_id,
        &format!("Subagent telemetry {stage}: {call_label}"),
        "telemetry",
        Some(&serde_json::json!({
            "kind": "turnLaunchMetric",
            "scope": if provider_invocation_id.is_some() { "provider" } else { "subagent" },
            "stage": stage,
            "elapsedMs": elapsed_ms,
            "measurementStatus": measurement_status,
            "subtaskRunId": subtask_run_id,
            "callLabel": call_label,
            "providerInvocationId": provider_invocation_id,
        })),
    );
}

fn instant_elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

async fn acquire_batch_slot(
    batch_slots: Arc<tokio::sync::Semaphore>,
    cancel_token: &CancellationToken,
    call_label: &str,
    queue_started: Instant,
    queue_deadline_ms: Option<u64>,
) -> Result<tokio::sync::OwnedSemaphorePermit, CoreError> {
    if cancel_token.is_cancelled() {
        return Err(CoreError::Agent(format!(
            "Delegated execution '{call_label}' was cancelled while waiting for its batch slot."
        )));
    }
    let elapsed_ms = u64::try_from(queue_started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let remaining_ms = queue_deadline_ms.map(|limit| limit.saturating_sub(elapsed_ms));
    if remaining_ms == Some(0) {
        return Err(CoreError::Agent(format!(
            "Delegated execution '{call_label}' exceeded its {}ms queue deadline while waiting for a batch slot.",
            queue_deadline_ms.unwrap_or_default()
        )));
    }

    match Arc::clone(&batch_slots).try_acquire_owned() {
        Ok(permit) => return Ok(permit),
        Err(tokio::sync::TryAcquireError::Closed) => {
            return Err(CoreError::Internal(
                "delegated batch semaphore closed".into(),
            ));
        }
        Err(tokio::sync::TryAcquireError::NoPermits) => {}
    }

    tokio::select! {
        biased;
        _ = cancel_token.cancelled() => Err(CoreError::Agent(format!(
            "Delegated execution '{call_label}' was cancelled while waiting for its batch slot."
        ))),
        result = with_optional_timeout(
            remaining_ms,
            batch_slots.acquire_owned(),
        ) => match result {
            Ok(Ok(permit)) => Ok(permit),
            Ok(Err(_)) => Err(CoreError::Internal(
                "delegated batch semaphore closed".into()
            )),
            Err(_) => Err(CoreError::Agent(format!(
                "Delegated execution '{call_label}' exceeded its {}ms queue deadline while waiting for a batch slot.",
                queue_deadline_ms.unwrap_or_default()
            ))),
        },
    }
}

fn finish_subtask_run_best_effort(
    db: &Database,
    subtask_run_id: Option<&str>,
    status: &str,
    output: Option<&serde_json::Value>,
    error_message: Option<&str>,
) {
    if let Some(id) = subtask_run_id {
        if let Err(err) = db.finish_agent_subtask_run(id, status, output, error_message) {
            warn!("Failed to finish subtask run {id}: {err}");
        }
    }
}

/// Owns the durable subtask row and its parent timeline projection.
///
/// Callers still own admission-budget rollback because that is async, while
/// this guard guarantees every created row receives a terminal settlement.
struct SubtaskRecorder {
    db: Database,
    parent_run_id: Option<String>,
    subtask_run_id: Option<String>,
    call_label: String,
    settled: bool,
}

impl SubtaskRecorder {
    #[allow(clippy::too_many_arguments)]
    fn create(
        db: &Database,
        parent_run_id: Option<&str>,
        call_label: &str,
        role_label: &str,
        input: &serde_json::Value,
        reserved_tokens: u32,
        queued_label: String,
        queued_payload: serde_json::Value,
    ) -> Result<Self, CoreError> {
        let subtask_run_id = if let Some(parent_run_id) = parent_run_id {
            let subtask = db.create_agent_subtask_run(
                parent_run_id,
                call_label,
                role_label,
                Some(input),
                Some(reserved_tokens),
            )?;
            let mut payload = queued_payload;
            payload["subtaskRunId"] = serde_json::json!(&subtask.id);
            record_subtask_event(db, parent_run_id, &queued_label, "queued", Some(&payload));
            Some(subtask.id)
        } else {
            None
        };
        Ok(Self {
            db: db.clone(),
            parent_run_id: parent_run_id.map(str::to_string),
            subtask_run_id,
            call_label: call_label.to_string(),
            settled: false,
        })
    }

    fn id(&self) -> Option<&str> {
        self.subtask_run_id.as_deref()
    }

    fn record_launch_metrics(&self, metrics: &[(&str, Option<u64>, Option<&str>, &str)]) {
        let (Some(parent_run_id), Some(subtask_run_id)) =
            (self.parent_run_id.as_deref(), self.id())
        else {
            return;
        };
        for (stage, elapsed_ms, provider_invocation_id, status) in metrics {
            record_subagent_launch_metric(
                &self.db,
                parent_run_id,
                subtask_run_id,
                &self.call_label,
                stage,
                *elapsed_ms,
                *provider_invocation_id,
                status,
            );
        }
    }

    fn emit(&self, label: String, status: &str, payload: &serde_json::Value) {
        if let Some(parent_run_id) = self.parent_run_id.as_deref() {
            record_subtask_event(&self.db, parent_run_id, &label, status, Some(payload));
        }
    }

    fn mark_started(
        &self,
        run_status: &str,
        event_label: String,
        event_payload: serde_json::Value,
    ) -> Result<(), CoreError> {
        if let Some(subtask_run_id) = self.id() {
            self.db
                .mark_agent_subtask_run_started(subtask_run_id, run_status)?;
        }
        self.emit(event_label, "running", &event_payload);
        Ok(())
    }

    fn finish(
        &mut self,
        status: &str,
        output: Option<&serde_json::Value>,
        error_message: Option<&str>,
        event_label: Option<String>,
    ) {
        if self.settled {
            return;
        }
        finish_subtask_run_best_effort(&self.db, self.id(), status, output, error_message);
        if let (Some(label), Some(payload)) = (event_label, output) {
            self.emit(label, status, payload);
        }
        self.settled = true;
    }
}

impl Drop for SubtaskRecorder {
    fn drop(&mut self) {
        if self.settled || self.subtask_run_id.is_none() {
            return;
        }
        let error = "Subtask exited without an explicit terminal settlement";
        finish_subtask_run_best_effort(&self.db, self.id(), "failed", None, Some(error));
        let payload = serde_json::json!({
            "kind": "subtask_settlement_error",
            "callLabel": &self.call_label,
            "error": error,
        });
        self.emit(
            format!("Subagent failed: {}", self.call_label),
            "failed",
            &payload,
        );
        self.settled = true;
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct JudgeDecisionArtifact {
    verdict: String,
    review_source: Option<nexa_core::workflow_verification::VerificationSourceState>,
    kind: &'static str,
    task: Option<String>,
    rubric: Option<Vec<String>>,
    decision_mode: String,
    expected_output: Option<String>,
    parallel_group: Option<String>,
    winner_ids: Vec<String>,
    confidence: Option<String>,
    summary: String,
    rationale: Option<String>,
    raw_response: String,
    candidates: Vec<JudgeCandidateArgs>,
    usage_total: Usage,
    budget: BudgetSnapshot,
}

pub(crate) mod assignments;
mod catalog;
mod dependencies;
mod event_pump;
mod judge;
mod policy;
mod preflight;
mod request;
mod routing;
pub(crate) use assignments::validate_worker_routes;
mod stages;
mod strategies;
mod tools;
mod worker;

use catalog::*;
use dependencies::*;
use event_pump::*;
use policy::*;
use preflight::*;
use request::*;
use routing::*;
use stages::*;
use worker::*;

#[cfg(test)]
mod tests;
