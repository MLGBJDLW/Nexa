use super::*;
#[async_trait]
impl Tool for SubagentTool {
    fn delegation_completion(&self) -> Option<&dyn nexa_core::tools::DelegationCompletion> {
        Some(self.runtime.worker_handles.as_ref())
    }
    fn name(&self) -> &str {
        "spawn_subagent"
    }
    fn description(&self) -> &str {
        &delegation_tool_def(&SPAWN_SUBAGENT_DEF, SPAWN_SUBAGENT_JSON).description
    }
    fn parameters_schema(&self) -> serde_json::Value {
        self.runtime
            .scope_spawn_schema(spawn_subagent_parameters_schema(), false)
    }
    fn categories(&self) -> &'static [ToolCategory] {
        &[ToolCategory::SubAgent]
    }
    async fn execute(
        &self,
        context: nexa_core::tools::ToolExecutionContext<'_>,
    ) -> Result<ToolResult, CoreError> {
        let nexa_core::tools::ToolExecutionContext {
            call_id,
            arguments,
            db,
            source_scope,
            conversation_id,
            turn_id,
            activity_runtime,
            ..
        } = context;
        let args: SpawnSubagentArgs = serde_json::from_str(arguments).map_err(|e| {
            CoreError::InvalidInput(format!("Invalid spawn_subagent arguments: {e}"))
        })?;
        let mut args = normalize_spawn_args(args)?;
        self.runtime.inherit_worker_name(db, &mut args);
        let agent_id = format!("subagent-{}", uuid::Uuid::new_v4());
        let registration = self.runtime.register_worker(RegisterSubagentRequest {
            name: args.name.clone(),
            agent_id: agent_id.clone(),
            parent_call_id: call_id.to_string(),
            task: args.task.clone(),
            role_id: args.role_id.clone(),
            role: args.role.clone(),
            conversation_id: conversation_id.map(str::to_string),
            turn_id: turn_id.map(str::to_string),
            task_run_id: self.runtime.parent_task_run_id.clone(),
            cancel_token: self.runtime.cancel_token.child_token(),
            activity_runtime: activity_runtime.cloned().unwrap_or_default(),
        })?;
        launch_detached_subagent(
            self.runtime.clone(),
            db.clone(),
            source_scope.to_vec(),
            args.clone(),
            registration,
        );
        let content = format!(
            "Subagent {agent_id} accepted and queued for execution. Use observe_subagent for incremental events, wait_subagent before consuming its final result, send_subagent_input to steer it, or cancel_subagent to stop it."
        );
        Ok(ToolResult {
            call_id: call_id.to_string(),
            content,
            is_error: false,
            artifacts: Some(serde_json::json!({
                "kind": "subagent_result",
                "id": agent_id,
                "sessionId": args.task_id,
                "status": "queued",
                "task": args.task,
                "name": args.name,
                "roleId": args.role_id,
                "role": args.role,
                "expectedOutput": args.expected_output,
                "acceptanceCriteria": args.acceptance_criteria,
                "parallelGroup": args.parallel_group,
                "result": "",
                "isError": false,
                "lifecycleTools": {
                    "observe": "observe_subagent",
                    "wait": "wait_subagent",
                    "sendInput": "send_subagent_input",
                    "cancel": "cancel_subagent",
                    "close": "close_subagent",
                },
            })),
        })
    }
}
#[async_trait]
impl Tool for SubagentBatchTool {
    fn delegation_completion(&self) -> Option<&dyn nexa_core::tools::DelegationCompletion> {
        Some(self.runtime.worker_handles.as_ref())
    }
    fn name(&self) -> &str {
        "spawn_subagent_batch"
    }
    fn description(&self) -> &str {
        &delegation_tool_def(&SPAWN_SUBAGENT_BATCH_DEF, SPAWN_SUBAGENT_BATCH_JSON).description
    }
    fn parameters_schema(&self) -> serde_json::Value {
        self.runtime
            .scope_spawn_schema(spawn_subagent_batch_parameters_schema(), true)
    }
    fn categories(&self) -> &'static [ToolCategory] {
        &[ToolCategory::SubAgent]
    }
    async fn execute(
        &self,
        context: nexa_core::tools::ToolExecutionContext<'_>,
    ) -> Result<ToolResult, CoreError> {
        let nexa_core::tools::ToolExecutionContext {
            call_id,
            arguments,
            db,
            source_scope,
            conversation_id,
            turn_id,
            activity_runtime,
            ..
        } = context;
        let mut args: SpawnSubagentBatchArgs = serde_json::from_str(arguments).map_err(|e| {
            CoreError::InvalidInput(format!("Invalid spawn_subagent_batch arguments: {e}"))
        })?;
        args.batch_goal = trim_optional(args.batch_goal);
        args.parallel_group = trim_optional(args.parallel_group);
        args.workflow_template = normalize_workflow_template_id(args.workflow_template)?;
        let workflow_template = args
            .workflow_template
            .as_deref()
            .and_then(workflow_template_by_id);
        if args.tasks.is_empty() {
            let Some(template) = workflow_template else {
                return Err(CoreError::InvalidInput(
                    "spawn_subagent_batch requires either explicit tasks or workflow_template plus batch_goal".into(),
                ));
            };
            let Some(batch_goal) = args.batch_goal.clone() else {
                return Err(CoreError::InvalidInput(
                    "spawn_subagent_batch workflow_template expansion requires a non-empty batch_goal".into(),
                ));
            };
            if args.parallel_group.is_none() {
                args.parallel_group = Some(template.id.to_string());
            }
            args.tasks = expand_workflow_template_tasks(
                template,
                &batch_goal,
                args.parallel_group.as_deref(),
            );
        }
        strategies::configure_batch(&mut args)?;
        let strategy = args.strategy;
        let batch_goal = args.batch_goal.clone();
        let workflow_template_id = args.workflow_template.clone();
        let workflow_template_label = workflow_template.map(|template| template.label);
        let workflow_template_description = workflow_template.map(|template| template.description);
        let parallel_group = args.parallel_group.clone();
        if args.tasks.len() > 32 {
            return Err(CoreError::InvalidInput(
                "A batch may contain at most 32 workers; split larger work into separate batches."
                    .into(),
            ));
        }
        let completion_policy = DelegationCompletionPolicy::resolve(&args, args.tasks.len())?;
        let requested_max_parallel = args.max_parallel;
        let cancel_remaining = args.cancel_remaining.unwrap_or(false);
        let normalized_tasks: Vec<(Option<String>, SpawnSubagentArgs)> = args
            .tasks
            .into_iter()
            .enumerate()
            .map(|(index, mut task)| {
                if task.parallel_group.is_none() {
                    task.parallel_group = parallel_group.clone();
                }
                if task.id.as_deref().is_none_or(|id| id.trim().is_empty()) {
                    task.id = Some(format!("{}-{}", call_id, index + 1));
                }
                normalize_batch_task_args(task)
            })
            .collect::<Result<_, _>>()?;
        let dependency_indices = resolve_batch_dependencies(&normalized_tasks)?;
        let budget_before = self.runtime.budget.snapshot().await;
        let requested_parallel = requested_max_parallel
            .unwrap_or_else(|| {
                workflow_template
                    .map(|template| template.max_parallel)
                    .unwrap_or(budget_before.max_parallel)
            })
            .clamp(1, 12);
        let effective_parallel = requested_parallel.min(budget_before.max_parallel).max(1) as usize;
        let runtime = self.runtime.clone();
        let db = db.clone();
        let inherited_source_scope = source_scope.to_vec();
        let parent_conversation_id = conversation_id.map(str::to_string);
        let parent_turn_id = turn_id.map(str::to_string);
        let activity_runtime = activity_runtime.cloned().unwrap_or_default();
        let batch_parallel_group = parallel_group.clone();
        let worker_count = normalized_tasks.len();
        let batch_id = format!(
            "{}:{}",
            self.runtime
                .parent_task_run_id
                .as_deref()
                .unwrap_or("detached"),
            call_id
        );
        runtime.register_batch(&batch_id, worker_count);
        // Dropping a JoinHandle detaches the task. If this foreground tool is
        // interrupted, explicitly stop its workers while their monitors retain
        // responsibility for publishing terminal state. A normal partial result
        // releases ownership to the existing background completion policy.
        let foreground = runtime.cancel_token.child_token();
        let foreground_guard = foreground.clone().drop_guard();
        let batch_slots = Arc::new(tokio::sync::Semaphore::new(effective_parallel));
        let mut lifecycle_workers = Vec::with_capacity(worker_count);
        let mut pending = FuturesUnordered::new();
        for (index, (worker_id, mut task_args)) in normalized_tasks.into_iter().enumerate() {
            runtime.inherit_worker_name(&db, &mut task_args);
            if !dependency_indices[index].is_empty() {
                task_args.stage_handoff.gate = Some(BatchDependencyGate {
                    batch_id: batch_id.clone(),
                    indices: dependency_indices[index].clone(),
                });
            }
            let db = db.clone();
            let inherited_source_scope = inherited_source_scope.clone();
            let batch_parallel_group = batch_parallel_group.clone();
            let worker_cancel = foreground.child_token();
            let batch_runtime = runtime.clone();
            let batch_slots = Arc::clone(&batch_slots);
            let lifecycle_cancellation_for_join = worker_cancel.clone();
            let worker_batch_id = batch_id.clone();
            let detached_label = worker_id
                .clone()
                .unwrap_or_else(|| format!("{}-{}", call_id, index + 1));
            let detached_fallback = task_args.clone();
            let detached_parallel_group = batch_parallel_group.clone();
            let batch_call_id = call_id.to_string();
            let lifecycle_agent_id = format!("subagent-{}", uuid::Uuid::new_v4());
            runtime.add_batch_worker(&batch_id, &lifecycle_agent_id, worker_cancel.clone());
            let registration = runtime.register_worker(RegisterSubagentRequest {
                name: task_args.name.clone(),
                agent_id: lifecycle_agent_id.clone(),
                parent_call_id: call_id.to_string(),
                task: task_args.task.clone(),
                role_id: task_args.role_id.clone(),
                role: task_args.role.clone(),
                conversation_id: parent_conversation_id.clone(),
                turn_id: parent_turn_id.clone(),
                task_run_id: self.runtime.parent_task_run_id.clone(),
                cancel_token: worker_cancel,
                activity_runtime: activity_runtime.clone(),
            })?;
            lifecycle_workers.push(serde_json::json!({
                "agentId": &lifecycle_agent_id,
                "workerId": &worker_id,
                "task": &task_args.task,
                "name": &task_args.name,
                "roleId": &task_args.role_id,
                "role": &task_args.role,
                "dependsOn": &task_args.stage_handoff.depends_on,
            }));
            let worker_task = tokio::spawn(async move {
                let label = worker_id
                    .clone()
                    .unwrap_or_else(|| format!("{}-{}", batch_call_id, index + 1));
                let fallback = task_args.clone();
                let run = match run_registered_subagent_isolated(
                    batch_runtime.clone(),
                    db,
                    inherited_source_scope,
                    label.clone(),
                    worker_id,
                    task_args,
                    Some(batch_slots),
                    registration,
                )
                .await
                {
                    Ok(run) => run,
                    Err(err) => {
                        failed_subagent_run_artifact(label, fallback, batch_parallel_group, &err)
                    }
                };
                batch_runtime.record_batch_result(&worker_batch_id, index, run.clone());
                (index, run)
            });
            // This monitor retains publication ownership after a partial batch
            // policy releases the parent and drops its observation futures.
            let monitor = BatchWorkerSettlement {
                runtime: runtime.clone(),
                batch_id: batch_id.clone(),
                index,
                agent_id: lifecycle_agent_id,
                cancellation: lifecycle_cancellation_for_join,
                label: detached_label,
                fallback: detached_fallback,
                parallel_group: detached_parallel_group,
            }
            .monitor(worker_task);
            pending
                .push(async move { monitor.await.expect("batch settlement monitor must finish") });
        }
        let policy_deadline = match &completion_policy {
            DelegationCompletionPolicy::Deadline { deadline_ms } => {
                Some(tokio::time::Instant::now() + Duration::from_millis(*deadline_ms))
            }
            _ => None,
        };
        let mut indexed_runs = Vec::with_capacity(worker_count);
        let mut policy_deadline_reached = false;
        while !pending.is_empty() {
            let next = if let Some(deadline) = policy_deadline {
                match tokio::time::timeout_at(deadline, pending.next()).await {
                    Ok(next) => next,
                    Err(_) => {
                        policy_deadline_reached = true;
                        None
                    }
                }
            } else {
                pending.next().await
            };
            let Some((index, run)) = next else {
                break;
            };
            indexed_runs.push((index, run));
            if completion_policy
                .is_satisfied(indexed_runs.iter().map(|(_, run)| run), pending.len())
            {
                break;
            }
        }
        let policy_satisfied = policy_deadline_reached
            || completion_policy
                .is_satisfied(indexed_runs.iter().map(|(_, run)| run), pending.len());
        let pending_at_policy_completion = pending.len();
        let continuing_workers = if !pending.is_empty() && !cancel_remaining {
            // Each entry owns a Tokio JoinHandle. Dropping the collector
            // detaches those tasks rather than cancelling them; their normal
            // completion path persists a supplemental subtask timeline event.
            pending.len()
        } else {
            0
        };
        if !pending.is_empty() && cancel_remaining {
            // Dropping a future is not cancellation. Signal every worker first,
            // then provide a bounded settlement window for durable final state.
            foreground.cancel();
            let settle_deadline = tokio::time::Instant::now() + Duration::from_millis(500);
            while !pending.is_empty() {
                match tokio::time::timeout_at(settle_deadline, pending.next()).await {
                    Ok(Some((index, run))) => indexed_runs.push((index, run)),
                    _ => break,
                }
            }
        }
        let unsettled_workers = if cancel_remaining { pending.len() } else { 0 };
        drop(pending);
        // Publish one coherent result/cursor snapshot. Workers can settle
        // between policy release and response assembly; never advance past a
        // result which was not included in this acknowledgement.
        let snapshot = runtime
            .batch_snapshot(&batch_id, None)
            .ok_or_else(|| CoreError::NotFound(format!("Delegated batch {batch_id}")))?;
        let cursor = snapshot.cursor;
        let workflow_outcome = snapshot.outcome;
        let blocked_workers = snapshot.blocked_workers;
        let runs = snapshot.runs;
        let judgement = if strategy == BatchStrategy::Arena {
            let review =
                strategies::judge_arena(&self.runtime, &runs, batch_goal.as_deref(), context).await;
            for run in &runs {
                if let Some(candidate) = &run.candidate {
                    let verdict = review["verdict"]
                        .as_str()
                        .or_else(|| review["status"].as_str())
                        .unwrap_or("unavailable");
                    let winner = (verdict == "accepted").then(|| {
                        review["winnerIds"].as_array().is_some_and(|ids| {
                            ids.iter().any(|id| id.as_str() == Some(run.id.as_str()))
                        })
                    });
                    nexa_core::workspace::worker::review::record_judgement(
                        &db,
                        &candidate.conversation_id,
                        uuid::Uuid::parse_str(&candidate.id)
                            .map_err(|e| CoreError::Internal(e.to_string()))?,
                        verdict,
                        winner,
                        review["rationale"].as_str(),
                    )
                    .await?;
                }
            }
            Some(review)
        } else {
            None
        };
        let budget_after = self.runtime.budget.snapshot().await;
        let completed_runs = runs.iter().filter(|run| !run.is_error).count();
        let failed_runs = runs.len().saturating_sub(completed_runs);
        let mut content = format!("Completed {} delegated worker(s) in batch", runs.len());
        if let Some(goal) = batch_goal.as_deref() {
            content.push_str(&format!(" for: {goal}"));
        }
        if let Some(template_label) = workflow_template_label {
            content.push_str(&format!(" using {template_label}"));
        }
        if let Some(review) = &judgement {
            content.push_str(&format!("\nArena review: {review}"));
        }
        if pending_at_policy_completion > 0 {
            content.push_str(&format!(
                "; completion policy released the parent with {pending_at_policy_completion} worker(s) still settling"
            ));
            content.push_str(&format!(
                ". Call observe_subagent_batch with batchId '{batch_id}', afterSeq {cursor}, and waitMs 30000 before final synthesis to receive only new evidence, wait for more results, or cancel residual workers"
            ));
        }
        content.push_str(".\n\n");
        for run in &runs {
            content.push_str("- ");
            content.push_str(&summarize_subagent_run(run));
            content.push('\n');
        }
        self.runtime.worker_handles.delivered(&snapshot.agent_ids);
        foreground_guard.disarm();
        Ok(ToolResult {
            call_id: call_id.to_string(),
            content,
            is_error: failed_runs > 0 && completed_runs == 0,
            artifacts: Some(serde_json::json!({
                "kind": "subagent_batch_result",
                "batchId": &batch_id,
                "strategy": strategy,
                "judgement": judgement,
                "cursor": cursor,
                "lifecycleWorkers": lifecycle_workers,
                "batchGoal": batch_goal,
                "workflowTemplate": workflow_template_id,
                "workflowTemplateLabel": workflow_template_label,
                "workflowTemplateDescription": workflow_template_description,
                "parallelGroup": parallel_group,
                "requestedMaxParallel": requested_parallel,
                "effectiveMaxParallel": effective_parallel,
                "completionPolicy": completion_policy,
                "completionPolicySatisfied": policy_satisfied,
                "pendingAtPolicyCompletion": pending_at_policy_completion,
                "unsettledWorkers": unsettled_workers,
                "continuingWorkers": continuing_workers,
                "supplementalEvidenceTool": (continuing_workers > 0).then_some("observe_subagent_batch"),
                "cancelRemaining": cancel_remaining,
                "completedRuns": completed_runs,
                "failedRuns": failed_runs,
                "workflowOutcome": workflow_outcome,
                "blockedWorkers": blocked_workers,
                "budgetBefore": budget_before,
                "budgetAfter": budget_after,
                "runs": runs,
            })),
        })
    }
}
#[async_trait]
impl Tool for ObserveSubagentBatchTool {
    fn name(&self) -> &str {
        "observe_subagent_batch"
    }
    fn description(&self) -> &str {
        "Wait for supplemental batch results using batchId and afterSeq=the last returned cursor. Returns only newly settled workers; unchanged waits do not replay results. Omit afterSeq for a complete snapshot, or cancel residual workers."
    }
    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "batchId": {
                    "type": "string",
                    "description": "batchId returned by spawn_subagent_batch"
                },
                "waitMs": {
                    "type": "integer",
                    "minimum": 0,
                    "maximum": 60000,
                    "description": "Event-driven wait for new results; defaults to 30000 with afterSeq, otherwise an immediate full snapshot"
                },
                "afterSeq": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "Last returned cursor. Only newer settled results are returned. Omit for a full snapshot; a future cursor returns reset=true plus the full snapshot."
                },
                "cancelRemaining": {
                    "type": "boolean",
                    "default": false,
                    "description": "Cancel workers that have not yet settled"
                }
            },
            "required": ["batchId"],
            "additionalProperties": false
        })
    }
    fn categories(&self) -> &'static [ToolCategory] {
        &[ToolCategory::SubAgent]
    }
    async fn execute(
        &self,
        context: nexa_core::tools::ToolExecutionContext<'_>,
    ) -> Result<ToolResult, CoreError> {
        let args: ObserveSubagentBatchArgs =
            serde_json::from_str(context.arguments).map_err(|error| {
                CoreError::InvalidInput(format!(
                    "Invalid observe_subagent_batch arguments: {error}"
                ))
            })?;
        let batch_id = args.batch_id.trim();
        if batch_id.is_empty() {
            return Err(CoreError::InvalidInput(
                "observe_subagent_batch requires batchId".into(),
            ));
        }
        if args.cancel_remaining {
            self.runtime.cancel_batch(batch_id);
        }
        let wait_ms = args
            .wait_ms
            .unwrap_or(if args.after_seq.is_some() { 30_000 } else { 0 })
            .min(60_000);
        let changed = self
            .runtime
            .batch_notification(batch_id)
            .ok_or_else(|| CoreError::NotFound(format!("Delegated batch {batch_id}")))?;
        let baseline_cursor = self
            .runtime
            .batch_progress(batch_id)
            .ok_or_else(|| CoreError::NotFound(format!("Delegated batch {batch_id}")))?
            .1;
        let started = tokio::time::Instant::now();
        let deadline = started + Duration::from_millis(wait_ms);
        let after = args.after_seq.unwrap_or(baseline_cursor);
        let mut wait_interrupted = false;
        let mut waited = Duration::ZERO;
        let mut timed_out = false;
        loop {
            let notified = changed.notified();
            tokio::pin!(notified);
            // Register before reading the snapshot so a completion between
            // the read and the await cannot be lost by notify_waiters().
            notified.as_mut().enable();
            let Some((expected, cursor)) = self.runtime.batch_progress(batch_id) else {
                return Err(CoreError::NotFound(format!("Delegated batch {batch_id}")));
            };
            if cursor as usize >= expected || cursor != after || wait_ms == 0 {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                timed_out = !waited.is_zero();
                break;
            }
            let wait_started = tokio::time::Instant::now();
            let should_stop = tokio::select! {
                biased;
                _ = self.runtime.cancel_token.cancelled() => {
                    wait_interrupted = true;
                    true
                }
                result = tokio::time::timeout_at(deadline, &mut notified) => {
                    timed_out = result.is_err();
                    timed_out
                }
            };
            waited = waited.saturating_add(wait_started.elapsed());
            if should_stop {
                break;
            }
        }
        // Snapshot creation and formatting do not count as productive waiting.
        let waited_ms = waited.as_millis().min(u128::from(wait_ms)) as u64;
        let snapshot = self
            .runtime
            .batch_snapshot(batch_id, args.after_seq)
            .ok_or_else(|| CoreError::NotFound(format!("Delegated batch {batch_id}")))?;
        let DelegationBatchSnapshot {
            agent_ids,
            expected_workers,
            completed_workers,
            cursor,
            reset,
            runs,
            outcome,
            blocked_workers,
        } = snapshot;
        let pending_workers = expected_workers.saturating_sub(completed_workers);
        let mut content = format!(
            "Delegated batch {batch_id}: {completed_workers}/{expected_workers} worker(s) settled"
        );
        if pending_workers > 0 {
            content.push_str(&format!("; {pending_workers} pending"));
        }
        content.push_str(".\n\n");
        for run in &runs {
            content.push_str("- ");
            content.push_str(&summarize_subagent_run(run));
            content.push('\n');
        }
        self.runtime.worker_handles.delivered(&agent_ids);
        Ok(ToolResult {
            call_id: context.call_id.to_string(),
            content,
            is_error: false,
            artifacts: Some(serde_json::json!({
                "kind": "subagent_batch_observation",
                "batchId": batch_id,
                "cursor": cursor,
                "reset": reset,
                "incremental": args.after_seq.is_some(),
                "timedOut": timed_out && !wait_interrupted && pending_workers > 0 && cursor == after && !reset,
                "waitInterrupted": wait_interrupted,
                "waitedMs": waited_ms,
                "expectedWorkers": expected_workers,
                "completedWorkers": completed_workers,
                "pendingWorkers": pending_workers,
                "workflowOutcome": outcome,
                "blockedWorkers": blocked_workers,
                "cancelRequested": args.cancel_remaining,
                "runs": runs,
            })),
        })
    }
}
#[async_trait]
impl Tool for SubagentLifecycleTool {
    fn name(&self) -> &str {
        match self.action {
            SubagentLifecycleAction::Observe => "observe_subagent",
            SubagentLifecycleAction::Wait => "wait_subagent",
            SubagentLifecycleAction::SendInput => "send_subagent_input",
            SubagentLifecycleAction::Cancel => "cancel_subagent",
            SubagentLifecycleAction::Close => "close_subagent",
        }
    }
    fn description(&self) -> &str {
        match self.action {
            SubagentLifecycleAction::Observe => {
                "Inspect new progress since afterSeq while you continue other work. Optional waitMs long-polls for new events for at most 2500ms; it does NOT wait for completion. Use wait_subagent when you need the final result."
            }
            SubagentLifecycleAction::Wait => {
                "Wait for a spawned subagent to settle and return its authoritative result. Defaults to 30 seconds, up to 60 seconds; UI progress and cancellation remain live. Continue waiting when timedOut is true and the worker remains active; do not restart its build."
            }
            SubagentLifecycleAction::SendInput => {
                "Steer an active spawned subagent with additional user-authored input."
            }
            SubagentLifecycleAction::Cancel => {
                "Request cooperative cancellation of an active spawned subagent."
            }
            SubagentLifecycleAction::Close => {
                "Release a terminal subagent handle after its result has been consumed."
            }
        }
    }
    fn parameters_schema(&self) -> serde_json::Value {
        let mut properties = serde_json::json!({
            "agentId": {
                "type": "string",
                "description": "Stable agent id returned by spawn_subagent"
            }
        });
        let required = if matches!(self.action, SubagentLifecycleAction::SendInput) {
            properties["input"] = serde_json::json!({
                "type": "string",
                "description": "Additional instruction to inject at the next safe model boundary"
            });
            vec!["agentId", "input"]
        } else {
            if matches!(self.action, SubagentLifecycleAction::Observe) {
                properties["afterSeq"] = serde_json::json!({
                    "type": "integer",
                    "minimum": 0,
                    "description": "Return only lifecycle events after this cursor"
                });
                properties["waitMs"] = serde_json::json!({
                    "type": "integer",
                    "minimum": 0,
                    "maximum": 2500,
                    "description": "Optional long-poll duration for new events"
                });
            } else if matches!(self.action, SubagentLifecycleAction::Wait) {
                properties["waitMs"] = serde_json::json!({
                    "type": "integer",
                    "minimum": 0,
                    "maximum": 60000,
                    "default": 30000,
                    "description": "Cancellable wait for terminal state; progress remains visible"
                });
            }
            vec!["agentId"]
        };
        serde_json::json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        })
    }
    fn categories(&self) -> &'static [ToolCategory] {
        &[ToolCategory::SubAgent]
    }
    async fn execute(
        &self,
        context: nexa_core::tools::ToolExecutionContext<'_>,
    ) -> Result<ToolResult, CoreError> {
        let args: SubagentLifecycleArgs =
            serde_json::from_str(context.arguments).map_err(|error| {
                CoreError::InvalidInput(format!("Invalid {} arguments: {error}", self.name()))
            })?;
        let agent_id = args.agent_id.trim();
        if agent_id.is_empty() {
            return Err(CoreError::InvalidInput(format!(
                "{} requires agentId",
                self.name()
            )));
        }
        self.runtime
            .lifecycle
            .ensure_conversation(agent_id, self.runtime.parent_conversation_id.as_deref())?;
        let (content, artifacts) = match self.action {
            SubagentLifecycleAction::Observe => {
                let observation = self
                    .runtime
                    .lifecycle
                    .observe(
                        agent_id,
                        args.after_seq.unwrap_or(0),
                        Duration::from_millis(args.wait_ms.unwrap_or(0).min(2_500)),
                    )
                    .await?;
                let mut content = format!(
                    "Subagent {agent_id} is {:?}; received {} lifecycle event(s), cursor {}.",
                    observation.worker.status,
                    observation.events.len(),
                    observation.cursor,
                );
                if observation
                    .worker
                    .result
                    .as_ref()
                    .and_then(|result| result.pointer("/recoveryRequired/actionReconciliation"))
                    .and_then(serde_json::Value::as_bool)
                    == Some(true)
                {
                    content.push_str("\nAction reconciliation is required before retry: inspect the worker's retained receipts and external state; do not replay its request blindly.");
                }
                (
                    content,
                    serde_json::json!({
                        "kind": "subagent_observation",
                        "observation": observation,
                    }),
                )
            }
            SubagentLifecycleAction::Wait => {
                let started = std::time::Instant::now();
                let wait_result = self
                    .runtime
                    .lifecycle
                    .wait(
                        agent_id,
                        Duration::from_millis(args.wait_ms.unwrap_or(30_000).min(60_000)),
                    )
                    .await?;
                let result_text = wait_result
                    .worker
                    .result
                    .as_ref()
                    .and_then(|value| value.get("result"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                let mut content = format!(
                    "Subagent {agent_id} is {:?}{}.",
                    wait_result.worker.status,
                    if wait_result.timed_out {
                        " (wait timed out; worker remains active)"
                    } else {
                        ""
                    }
                );
                if !result_text.is_empty() {
                    content.push_str("\n\n");
                    content.push_str(result_text);
                }
                if wait_result.worker.status.is_terminal() {
                    if let Some(error) = wait_result.worker.error_message.as_deref() {
                        content.push_str(&format!("\n{error}"));
                    }
                    self.runtime
                        .worker_handles
                        .delivered(std::slice::from_ref(&wait_result.worker.agent_id));
                }
                (
                    content,
                    serde_json::json!({
                        "kind": "subagent_wait_result",
                        "worker": wait_result.worker,
                        "timedOut": wait_result.timed_out,
                        "waitedMs": started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64,
                    }),
                )
            }
            SubagentLifecycleAction::SendInput => {
                let input = args
                    .input
                    .as_deref()
                    .map(str::trim)
                    .filter(|input| !input.is_empty())
                    .ok_or_else(|| {
                        CoreError::InvalidInput("send_subagent_input requires input".into())
                    })?;
                let bridge = self
                    .runtime
                    .lifecycle
                    .send_input(agent_id, input.to_string())?;
                bridge
                    .emit(
                        SubagentLifecycleEventKind::InputQueued,
                        serde_json::json!({
                            "bytes": input.len(),
                            "content": input,
                            "state": "queued",
                            "acknowledgement": "channel_enqueue_only",
                        }),
                    )
                    .await?;
                (
                    format!("Input queued for subagent {agent_id}; wait for an inputApplied lifecycle event to confirm it reached a model boundary."),
                    serde_json::json!({
                        "kind": "subagent_input_queued",
                        "agentId": agent_id,
                        "state": "queued",
                    }),
                )
            }
            SubagentLifecycleAction::Cancel => {
                let bridge = self.runtime.lifecycle.cancel(agent_id)?;
                bridge
                    .emit(
                        SubagentLifecycleEventKind::Progress,
                        serde_json::json!({ "status": "cancelling" }),
                    )
                    .await?;
                (
                    format!("Cancellation requested for subagent {agent_id}."),
                    serde_json::json!({
                        "kind": "subagent_cancellation",
                        "agentId": agent_id,
                        "status": "cancelling",
                    }),
                )
            }
            SubagentLifecycleAction::Close => {
                let snapshot = self.runtime.lifecycle.close(agent_id)?;
                self.runtime
                    .worker_handles
                    .delivered(std::slice::from_ref(&snapshot.agent_id));
                let receipt = completion::receipt(&snapshot, 4096);
                (
                    format!("Closed terminal subagent handle {agent_id}.\n{receipt}"),
                    serde_json::json!({
                        "kind": "subagent_closed",
                        "worker": snapshot,
                    }),
                )
            }
        };
        Ok(ToolResult {
            call_id: context.call_id.to_string(),
            content,
            is_error: false,
            artifacts: Some(artifacts),
        })
    }
}
