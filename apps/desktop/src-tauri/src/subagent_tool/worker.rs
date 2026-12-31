use super::*;

pub(super) struct WorkerExecutionSlots {
    pub(super) lane: tokio::sync::OwnedSemaphorePermit,
    pub(super) batch: Option<tokio::sync::OwnedSemaphorePermit>,
    pub(super) queue_wait_ms: u64,
}

struct WorkerLifecycleOwner {
    handles: Arc<WorkerHandleOwner>,
    agent_id: String,
    cancellation: CancellationToken,
    settled: bool,
}

impl WorkerLifecycleOwner {
    async fn settle(
        &mut self,
        outcome: Result<&SubagentRunArtifact, &CoreError>,
    ) -> Result<(), CoreError> {
        settle_worker_lifecycle(
            &self.handles.lifecycle,
            &self.agent_id,
            &self.cancellation,
            outcome,
        )
        .await?;
        self.settled = true;
        Ok(())
    }
}

impl Drop for WorkerLifecycleOwner {
    fn drop(&mut self) {
        if self.settled {
            return;
        }
        let status = if self.cancellation.is_cancelled() {
            SubagentLifecycleStatus::Cancelled
        } else {
            SubagentLifecycleStatus::Failed
        };
        self.cancellation.cancel();
        if let Err(error) = self.handles.lifecycle.finish_blocking(
            &self.agent_id,
            status,
            None,
            Some("Worker execution ended before its result was settled".into()),
        ) {
            warn!(
                "Failed to retire abandoned subagent {}: {error}",
                self.agent_id
            );
        }
    }
}

pub(super) async fn acquire_worker_execution_slots(
    runtime: &DelegationRuntime,
    call_label: &str,
    args: &SpawnSubagentArgs,
    batch_slots: Option<Arc<tokio::sync::Semaphore>>,
) -> Result<WorkerExecutionSlots, CoreError> {
    let started = Instant::now();
    let profile = resolve_role_profile(args.role_id.as_deref(), args.role.as_deref())?;
    let lane = runtime
        .budget
        .acquire_slot(
            call_label,
            runtime.worker_lane.unwrap_or(
                if profile.is_some_and(|profile| profile.id == "verifier") {
                    crate::delegation_scheduler::DelegationLane::Verification
                } else {
                    crate::delegation_scheduler::DelegationLane::Exploration
                },
            ),
            &runtime.cancel_token,
        )
        .await
        .map_err(|error| subagent_admission_failure(&error))?;
    // Preserve lane-first ordering: queued explorers must not occupy the
    // batch slots required by an independently reserved verifier lane.
    let batch = match batch_slots {
        Some(slots) => Some(
            acquire_batch_slot(
                slots,
                &runtime.cancel_token,
                call_label,
                started,
                runtime.budget.limits().await.queue_deadline_ms,
            )
            .await
            .map_err(|error| subagent_admission_failure(&error))?,
        ),
        None => None,
    };
    ensure_worker_not_cancelled(&runtime.cancel_token, call_label)?;
    Ok(WorkerExecutionSlots {
        lane,
        batch,
        queue_wait_ms: instant_elapsed_ms(started),
    })
}

pub(super) fn ensure_worker_not_cancelled(
    cancellation: &CancellationToken,
    call_label: &str,
) -> Result<(), CoreError> {
    if cancellation.is_cancelled() {
        Err(CoreError::Agent(format!(
            "Delegated execution '{call_label}' was cancelled before starting."
        )))
    } else {
        Ok(())
    }
}

pub(super) async fn await_subagent_worker_completion<T, F>(
    call_label: &str,
    cancel_token: &CancellationToken,
    fatal_error_rx: &mut mpsc::UnboundedReceiver<String>,
    run_future: F,
    run_deadline_ms: Option<u64>,
) -> Result<T, CoreError>
where
    F: std::future::Future<Output = Result<T, CoreError>>,
{
    tokio::select! {
        biased;
        // A clean event-pump shutdown may precede final persistence. Only an
        // actual fatal event can preempt that successful worker completion.
        Some(error) = fatal_error_rx.recv() => Err(CoreError::Agent(format!(
            "Delegated execution '{call_label}' failed: {error}"
        ))),
        _ = cancel_token.cancelled() => Err(CoreError::Agent(format!(
            "Delegated execution '{call_label}' was cancelled by the parent turn."
        ))),
        result = with_optional_timeout(run_deadline_ms, run_future) => match result {
            Ok(result) => result,
            Err(_) => {
                cancel_token.cancel();
                Err(CoreError::Agent(format!(
                    "Delegated execution '{call_label}' timed out after {}ms.",
                    run_deadline_ms.unwrap_or_default()
                )))
            }
        }
    }
}

pub(super) async fn run_subagent_once(
    runtime: DelegationRuntime,
    db: Database,
    inherited_source_scope: Vec<String>,
    call_label: String,
    worker_id: Option<String>,
    args: SpawnSubagentArgs,
    execution_slots: Option<WorkerExecutionSlots>,
    steering_rx: Option<mpsc::UnboundedReceiver<AgentSteeringMessage>>,
    lifecycle_events: Option<SubagentEventBridge>,
) -> Result<SubagentRunArtifact, CoreError> {
    let launch_started = Instant::now();
    let execution_slots = match execution_slots {
        Some(slots) => slots,
        None => acquire_worker_execution_slots(&runtime, &call_label, &args, None).await?,
    };
    ensure_worker_not_cancelled(&runtime.cancel_token, &call_label)?;
    let mut prepared = prepare_subagent_worker(
        &runtime,
        &db,
        inherited_source_scope,
        &args,
        &call_label,
        worker_id.as_deref(),
    )
    .await?;
    ensure_worker_not_cancelled(&runtime.cancel_token, &call_label)?;
    if let Some(events) = lifecycle_events.as_ref() {
        prepared.subtask_input["agentId"] = serde_json::json!(events.agent_id());
    }
    let admitted = admit_subagent_worker(
        &runtime,
        &db,
        &call_label,
        &args,
        execution_slots,
        launch_started,
        &prepared,
    )
    .await?;
    let parent_task_run_id = runtime.parent_task_run_id.clone();
    let AdmittedSubagentWorker {
        mut subtask,
        subtask_run_id,
        _lane_permit,
        _batch_permit,
        mut reservation,
    } = admitted;
    if let Some(events) = lifecycle_events.as_ref() {
        runtime
            .lifecycle
            .set_status(events.agent_id(), SubagentLifecycleStatus::Running)?;
        emit_subagent_lifecycle_event(
            Some(events),
            SubagentLifecycleEventKind::Progress,
            serde_json::json!({ "status": "running", "effectiveModel": &prepared.effective_model,
                "preflight": &prepared.preflight, "effectiveModelBudgets": &prepared.effective_model_budgets }),
        )
        .await;
    }
    let PreparedSubagentWorker {
        isolation,
        worker_cancel_token,
        role_profile,
        requested_task_id,
        session_id,
        previous_session,
        config,
        provider,
        effective_provider_type,
        effective_model,
        model_route_fallback,
        delegation_limits,
        context_snapshot,
        run_deadline_ms,
        effective_allowed_tools,
        effective_source_scope,
        preflight,
        evidence_handoff,
        enabled_skills,
        applied_skill_refs,
        tools,
        request_text,
        context_snapshot_artifact,
        effective_model_budgets,
        source_scope_applied,
        ..
    } = prepared;
    use nexa_core::workspace::worker::{WorkerIsolationLease, WorkerIsolationMode};
    let mut lease = if isolation == WorkerIsolationMode::Inherit {
        None
    } else {
        let workspace = tools.workspace().ok_or_else(|| {
            CoreError::InvalidInput(
                "Select a project workspace before launching an isolated worker".into(),
            )
        })?;
        let conversation = runtime.parent_conversation_id.as_deref().ok_or_else(|| {
            CoreError::InvalidInput("An isolated worker requires a parent conversation".into())
        })?;
        Some(
            WorkerIsolationLease::prepare_with_dependencies(
                &db,
                isolation,
                workspace,
                &args.route.staged_files,
                conversation,
                &args.stage_handoff.candidate_ids(),
            )
            .await?,
        )
    };
    let mut request_text = request_text;
    let mut tools = tools;
    // For automatic checkouts, keep the file reads the worker had
    // before the host supplied a private scratch area for checks. Explicit
    // isolation, staged inputs and narrowed source requests stay exact.
    let file_readers = effective_allowed_tools.iter().any(|name| {
        matches!(
            name.as_str(),
            "read_file" | "read_files" | "list_dir" | "search_files" | "glob_files"
        )
    });
    let read_workspace = tools
        .workspace()
        .filter(|_| {
            file_readers
                && isolation != WorkerIsolationMode::Inherit
                && args.route.isolation.is_none()
                && args.route.staged_files.is_empty()
                && args.source_ids.is_none()
        })
        .cloned();
    if let Some(lease) = lease.as_mut() {
        let workspace = lease.workspace()?;
        request_text.push_str(&format!("\n\nYour private checkout is {}. Use workspace-relative paths here. The host retains changes as a candidate for review.", workspace.cwd().unwrap_or_default()));
        if isolation == WorkerIsolationMode::ArtifactStaging {
            request_text.push_str(&format!(
                " Only these files were copied into the checkout: {}. The shell cannot see any parent files.",
                serde_json::to_string(&args.route.staged_files)?
            ));
        }
        tools = tools.with_worker_workspace(workspace);
        if let Some(shell) = tools.definition("run_shell") {
            request_text.push_str(&format!("\nrun_shell: {}", shell.description));
        }
    } else if runtime.worker_lane != Some(crate::delegation_scheduler::DelegationLane::Judge) {
        request_text
            .push_str("\n\nThis worker is read-only. Leave commands and mutations to the parent.");
    }
    // Use one read grant for all worker modes. Only explicitly linked,
    // still-authorized IDs are visible, and only through plain file readers
    // and scoped knowledge tools. The shell always sees its own checkout.
    if let Some(parent) = runtime
        .parent_conversation_id
        .as_deref()
        .filter(|_| !effective_source_scope.is_empty() || read_workspace.is_some())
    {
        let linked = db.get_effective_conversation_source_scope(parent)?;
        let references: Vec<_> = effective_source_scope
            .iter()
            .filter(|id| linked.contains(id))
            .cloned()
            .collect();
        if file_readers && (!references.is_empty() || read_workspace.is_some()) {
            let roots: Vec<_> = references
                .iter()
                .filter_map(|id| db.get_source(id).ok())
                .map(|source| source.root_path)
                .chain(
                    read_workspace
                        .iter()
                        .flat_map(|workspace| workspace.roots.iter().cloned()),
                )
                .collect();
            request_text.push_str(&format!(
                "\nLinked read-only references (absolute paths with file readers only): {}.",
                serde_json::to_string(&roots)?
            ));
        }
        tools = tools.with_worker_references(parent, &references, read_workspace);
        if let Some(lease) = lease.as_mut() {
            let handed_off = (isolation != WorkerIsolationMode::ArtifactStaging).then(|| {
                evidence_handoff
                    .iter()
                    .map(|item| item.chunk_id.clone())
                    .collect()
            });
            lease.set_document_evidence(references, handed_off);
        }
    }
    let verification_workspace = tools.workspace().cloned();
    let parent_turn = parent_task_run_id
        .as_deref()
        .and_then(|id| db.get_agent_task_run(id).ok())
        .map(|run| run.turn_id);
    let verification_capture =
        nexa_core::workflow_verification::Capture::new(worker_cancel_token.clone());
    let source_before = verification_capture
        .capture(
            &db,
            runtime.parent_conversation_id.as_deref(),
            parent_turn.as_deref(),
            &effective_source_scope,
            verification_workspace.as_ref(),
            nexa_core::workflow_verification::CaptureMode::Authoritative,
        )
        .await
        .ok();
    let (final_message, capture) = Box::pin(execute_subagent_worker(
        SubagentExecutionInput {
            runtime: &runtime,
            db: &db,
            call_label: &call_label,
            launch_started,
            parent_task_run_id: parent_task_run_id.clone(),
            subtask_run_id: subtask_run_id.clone(),
            session_id: session_id.clone(),
            worker_cancel_token: worker_cancel_token.clone(),
            effective_provider_type,
            effective_model: effective_model.clone(),
            worker_actual_token_limit: delegation_limits
                .max_actual_tokens_per_worker
                .and_then(|limit| u32::try_from(limit).ok()),
            run_deadline_ms,
            context_messages: context_snapshot.messages,
            effective_source_scope: effective_source_scope.clone(),
            provider,
            tools,
            config,
            enabled_skills,
            request_text,
            steering_rx,
            lifecycle_events,
        },
        &mut reservation,
    ))
    .await?;
    let source_after = if source_before.is_some() {
        verification_capture
            .capture(
                &db,
                runtime.parent_conversation_id.as_deref(),
                parent_turn.as_deref(),
                &effective_source_scope,
                verification_workspace.as_ref(),
                nexa_core::workflow_verification::CaptureMode::Authoritative,
            )
            .await
            .ok()
    } else {
        None
    };
    let candidate = match lease {
        Some(lease)
            if final_message.is_ok()
                && capture.finish_reason.as_deref() != Some("max_iterations") =>
        {
            lease
                .finish(
                    &db,
                    runtime.parent_conversation_id.as_deref().unwrap(),
                    args.name.as_deref().unwrap_or(&call_label),
                    &args.route.owned_paths,
                    Some(strategies::candidate_review(
                        &capture,
                        launch_started,
                        effective_provider_type,
                        &args.route.required_checks,
                    )),
                )
                .await?
        }
        _ => None,
    };
    let run = settle_subagent_artifact(
        &runtime,
        SubagentSettlementInput {
            candidate,
            verification_source: source_before
                .filter(|before| !before.pending && source_after.as_ref() == Some(before)),
            worker_id,
            call_label,
            args,
            role_profile,
            requested_task_id,
            session_id,
            previous_session,
            effective_model,
            model_route_fallback,
            evidence_handoff,
            effective_source_scope,
            effective_allowed_tools,
            applied_skill_refs,
            preflight,
            context_snapshot_artifact,
            effective_model_budgets,
            source_scope_applied,
        },
        final_message,
        capture,
        &mut subtask,
    );
    Ok(run)
}
pub(super) fn isolated_subagent_runtime() -> Result<tokio::runtime::Runtime, CoreError> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| {
            CoreError::Internal(format!(
                "Failed to build isolated subagent runtime: {error}"
            ))
        })
}
pub(super) async fn settle_worker_lifecycle(
    lifecycle: &SubagentLifecycleRuntime,
    agent_id: &str,
    cancellation: &CancellationToken,
    outcome: Result<&SubagentRunArtifact, &CoreError>,
) -> Result<(), CoreError> {
    let (status, result, error) = match outcome {
        Ok(run) if run.is_error => (
            if run.status == "cancelled" {
                SubagentLifecycleStatus::Cancelled
            } else {
                SubagentLifecycleStatus::Failed
            },
            serde_json::to_value(run).ok(),
            run.error_message.clone(),
        ),
        Ok(run) => (
            SubagentLifecycleStatus::Completed,
            serde_json::to_value(run).ok(),
            None,
        ),
        Err(error) => (
            if cancellation.is_cancelled() {
                SubagentLifecycleStatus::Cancelled
            } else {
                SubagentLifecycleStatus::Failed
            },
            error.recovery_requirement().map(|requirement| {
                serde_json::json!({
                    "kind": "subagent_result", "id": agent_id, "status": "error",
                    "result": if requirement.action_reconciliation {
                        format!("Subagent requires action reconciliation before retry: {error}")
                    } else { format!("Subagent interrupted: {error}") },
                    "recoveryRequired": requirement,
                })
            }),
            Some(error.to_string()),
        ),
    };
    lifecycle.finish(agent_id, status, result, error).await?;
    Ok(())
}
#[allow(clippy::too_many_arguments)]
async fn run_admitted_worker(
    mut runtime: DelegationRuntime,
    db: Database,
    inherited_source_scope: Vec<String>,
    call_label: String,
    worker_id: Option<String>,
    args: SpawnSubagentArgs,
    execution_slots: WorkerExecutionSlots,
    registration: crate::subagent_lifecycle::SubagentWorkerRegistration,
) -> Result<SubagentRunArtifact, CoreError> {
    // Folder grants can change while waiting for dependencies. Refresh at
    // execution time on the worker thread, away from the parent's event loop.
    ensure_worker_not_cancelled(&runtime.cancel_token, &call_label)?;
    runtime.refresh_worker_workspace(&db)?;
    run_subagent_once(
        runtime,
        db,
        inherited_source_scope,
        call_label,
        worker_id,
        args,
        Some(execution_slots),
        Some(registration.steering_rx),
        Some(registration.events),
    )
    .await
}
impl DelegationRuntime {
    fn refresh_worker_workspace(&mut self, db: &Database) -> Result<(), CoreError> {
        let Some(parent) = self.parent_conversation_id.as_deref() else {
            return Ok(());
        };
        let registry = self.get_tool_registry()?;
        let current = db.conversation_workspace(parent)?;
        if current.as_ref() == registry.workspace() {
            return Ok(());
        }
        let changed = || {
            CoreError::InvalidInput(
                "The chat workspace changed before this worker started. Refresh the handoff."
                    .into(),
            )
        };
        // A project can receive its first approved folder during a turn.
        let empty = nexa_core::workspace::Workspace { roots: vec![] };
        let initial = registry.workspace().unwrap_or(&empty);
        let Some(current) = current.filter(|new| new.roots.starts_with(&initial.roots)) else {
            return Err(changed());
        };
        let run = db.get_agent_task_run(self.parent_task_run_id.as_deref().ok_or_else(changed)?)?;
        if run.conversation_id != parent
            || db.authorized_workspace_for_turn(parent, &run.turn_id, initial)? != current
        {
            return Err(changed());
        }
        let refreshed = registry.as_ref().clone().with_workspace(Some(current));
        self.tool_registry = Arc::new(StdMutex::new(Some(Arc::new(refreshed))));
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_registered_subagent_isolated(
    runtime: DelegationRuntime,
    db: Database,
    inherited_source_scope: Vec<String>,
    call_label: String,
    worker_id: Option<String>,
    mut args: SpawnSubagentArgs,
    batch_slots: Option<Arc<tokio::sync::Semaphore>>,
    registration: crate::subagent_lifecycle::SubagentWorkerRegistration,
) -> Result<SubagentRunArtifact, CoreError> {
    let agent_id = registration.agent_id.clone();
    let cancellation = registration.cancel_token.clone();
    let runtime = runtime.scoped_to_worker(cancellation.clone());
    let mut owner = Some(WorkerLifecycleOwner {
        handles: Arc::clone(&runtime.worker_handles),
        agent_id,
        cancellation: cancellation.clone(),
        settled: false,
    });
    let outcome = async {
        let workspace_lease = runtime.parent_conversation_id.as_deref().map(|id| nexa_core::chat_worktrees::activity(&db, id)).transpose()?;
        registration.events.start().await?;
        if let Some(gate) = &args.stage_handoff.gate {
            emit_subagent_lifecycle_event(Some(&registration.events), SubagentLifecycleEventKind::Progress,
                serde_json::json!({"phase":"waiting_dependencies","dependsOn":args.stage_handoff.depends_on})).await;
            args.stage_handoff.results = runtime.wait_for_dependencies(gate, &cancellation).await?;
            if let Some(narrowed) = &args.source_ids {
                if args.stage_handoff.results.iter().any(|result| result.source_scope.is_empty() || result.source_scope.iter().any(|source| !narrowed.contains(source))) {
                    return Err(CoreError::InvalidInput("Dependency output is outside the receiving stage's explicit source scope; use compatible source scopes or an authorized evidence handoff".into()));
                }
            }
        }
        let execution_slots =
            acquire_worker_execution_slots(&runtime, &call_label, &args, batch_slots).await?;
        ensure_worker_not_cancelled(&cancellation, &call_label)?;
        // Provider/executor futures are kept on an isolated current-thread
        // runtime. Only admitted workers allocate this thread and reactor.
        let isolated_runtime = isolated_subagent_runtime()?;
        let (result_tx, result_rx) = oneshot::channel();
        let mut worker_owner = owner.take().expect("worker owner transferred only once");
        std::thread::Builder::new()
            .name("nexa-subagent-worker".to_string())
            // The current-thread runtime polls the nested agent and provider
            // futures on this OS thread. The default 2 MiB stack overflows on
            // Windows during a multi-route worker retry. Only admitted workers
            // need the extra stack reservation.
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let _workspace_lease = workspace_lease;
                let result = isolated_runtime.block_on(async move {
                    let result = run_admitted_worker(
                        runtime,
                        db,
                        inherited_source_scope,
                        call_label,
                        worker_id,
                        args,
                        execution_slots,
                        registration,
                    )
                    .await;
                    // The isolated worker owns settlement even when the parent
                    // drops/aborts its collector or the result receiver closes.
                    worker_owner.settle(result.as_ref()).await?;
                    result
                });
                let _ = result_tx.send(result);
            })
            .map_err(|error| {
                CoreError::Internal(format!("Failed to start isolated subagent thread: {error}"))
            })?;
        result_rx.await.map_err(|_| {
            CoreError::Agent("Isolated subagent thread exited without a result".to_string())
        })?
    }
    .await;
    if let Some(owner) = owner.as_mut() {
        owner.settle(outcome.as_ref()).await?;
    }
    outcome
}
pub(super) fn launch_detached_subagent(
    runtime: DelegationRuntime,
    db: Database,
    inherited_source_scope: Vec<String>,
    args: SpawnSubagentArgs,
    registration: crate::subagent_lifecycle::SubagentWorkerRegistration,
) {
    let agent_id = registration.agent_id.clone();
    tokio::spawn(async move {
        if let Err(error) = run_registered_subagent_isolated(
            runtime,
            db,
            inherited_source_scope,
            agent_id.clone(),
            Some(agent_id.clone()),
            args,
            None,
            registration,
        )
        .await
        {
            warn!("Detached subagent {agent_id} failed: {error}");
        }
    });
}
pub(super) fn failed_subagent_run_artifact(
    label: String,
    fallback: SpawnSubagentArgs,
    parallel_group: Option<String>,
    error: &CoreError,
) -> SubagentRunArtifact {
    SubagentRunArtifact {
        candidate: None,
        runtime_identity: None,
        recovery_required: error.recovery_requirement(),
        verification_source: None,
        name: fallback.name.clone(),
        id: label.clone(),
        session_id: label,
        resumed_from_task_id: None,
        previous_session: None,
        status: "error".to_string(),
        depends_on: fallback.stage_handoff.depends_on.clone(),
        predecessor_results: fallback.stage_handoff.evidence(),
        task: fallback.task,
        role_id: fallback.role_id.clone(),
        role_name: resolve_role_profile(fallback.role_id.as_deref(), fallback.role.as_deref())
            .ok()
            .flatten()
            .map(|profile| profile.label.to_string()),
        role: fallback.role,
        model_policy: fallback.model_policy,
        effective_model: None,
        model_route_fallback: false,
        expected_output: fallback.expected_output,
        acceptance_criteria: fallback.acceptance_criteria,
        evidence_chunk_ids: fallback.evidence_chunk_ids,
        evidence_handoff: Vec::new(),
        requested_source_scope: fallback.source_ids,
        effective_source_scope: Vec::new(),
        requested_allowed_tools: fallback.allowed_tools,
        allowed_tools: Vec::new(),
        allowed_skills: Vec::new(),
        parallel_group,
        deliverable_style: fallback.deliverable_style,
        return_sections: fallback.return_sections,
        result: if error
            .recovery_requirement()
            .is_some_and(|requirement| requirement.action_reconciliation)
        {
            format!("Subagent requires action reconciliation before retry: {error}")
        } else {
            format!("Subagent failed: {error}")
        },
        finish_reason: None,
        usage_total: Usage::default(),
        tool_events: Vec::new(),
        thinking: None,
        source_scope_applied: false,
        is_error: true,
        error_message: Some(error.to_string()),
        preflight_failure: subagent_preflight_failure_from_error(error),
        preflight: None,
        context_snapshot: None,
        effective_model_budgets: None,
    }
}
pub(super) fn summarize_subagent_run(run: &SubagentRunArtifact) -> String {
    let role_suffix = run
        .role_name
        .as_deref()
        .or(run.role.as_deref())
        .map(|role| format!(" ({role})"))
        .unwrap_or_default();
    let mut summary = format!(
        "[{} | {}] {}{}: {}",
        run.id,
        run.status,
        truncate_excerpt(&run.task, 320),
        role_suffix,
        truncate_excerpt(&run.result, 1024)
    );
    if let Some(error) = run
        .error_message
        .as_deref()
        .filter(|e| !e.trim().is_empty())
    {
        summary.push_str(&format!(" (error: {})", truncate_excerpt(error, 512)));
    }
    if let Some(candidate) = &run.candidate {
        summary.push_str(&format!(" (candidate: {})", candidate.id));
    }
    summary
}
