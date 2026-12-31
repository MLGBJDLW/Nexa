use super::*;

#[derive(Clone)]
pub(crate) struct DesktopToolRegistrySnapshot {
    // Keep the allocation identity alive, even if the last strong owner goes away.
    manager: std::sync::Weak<McpManager>,
    generation: String,
    tools: ToolRegistry,
}

static DESKTOP_TOOL_REGISTRY_SNAPSHOT: OnceLock<TokioMutex<Option<DesktopToolRegistrySnapshot>>> =
    OnceLock::new();

#[derive(Clone)]
pub(crate) struct DesktopPackageRegistrySnapshot {
    generation: String,
    allowed_tool_names: Vec<String>,
}

pub(crate) struct DesktopPackageRegistryResolution {
    pub(crate) tools: ToolRegistry,
    pub(crate) successful_snapshot: Option<DesktopPackageRegistrySnapshot>,
    pub(crate) used_last_known_good: bool,
    error: Option<String>,
}

impl DesktopPackageRegistryResolution {
    pub(super) fn ensure_ready(&self) -> Result<(), String> {
        if let Some(error) = self.error.as_ref().filter(|_| !self.used_last_known_good) {
            return Err(format!("Desktop tools could not be initialized: {error}. No model request was sent. Check the capability package configuration and retry."));
        }
        Ok(())
    }
}

static DESKTOP_PACKAGE_REGISTRY_SNAPSHOT: OnceLock<
    TokioMutex<Option<DesktopPackageRegistrySnapshot>>,
> = OnceLock::new();

/// Applies Package Host policy to the final per-turn desktop registry.
///
/// A failed assembly may reuse only the allowed-name projection from the
/// previous successful pass for the same package/MCP generation. Reusing the
/// current pre-filter registry would bypass disabled packages and ownership
/// validation, so a missing or stale projection fails closed.
pub(crate) fn resolve_desktop_package_registry(
    current_prefilter: &ToolRegistry,
    assembled: Result<RuntimeCapabilitySet, PackageHostContractError>,
    generation: Option<&str>,
    last_known_good: Option<&DesktopPackageRegistrySnapshot>,
) -> DesktopPackageRegistryResolution {
    match assembled {
        Ok(capabilities) => {
            let successful_snapshot = generation.map(|generation| DesktopPackageRegistrySnapshot {
                generation: generation.to_string(),
                allowed_tool_names: capabilities.tools.tool_names(),
            });
            DesktopPackageRegistryResolution {
                tools: capabilities.tools,
                successful_snapshot,
                used_last_known_good: false,
                error: None,
            }
        }
        Err(error) => {
            let fallback = generation.and_then(|generation| {
                last_known_good.filter(|snapshot| snapshot.generation == generation)
            });
            DesktopPackageRegistryResolution {
                tools: fallback
                    .map(|snapshot| current_prefilter.filtered(&snapshot.allowed_tool_names))
                    .unwrap_or_default(),
                successful_snapshot: None,
                used_last_known_good: fallback.is_some(),
                error: Some(error.to_string()),
            }
        }
    }
}

pub(crate) fn registry_cache_key(manager: &Arc<McpManager>, config: &str, revision: u64) -> String {
    // The address of the Arc variable changes on every spawned turn.
    format!("{:p}:{config}:{revision}", Arc::as_ptr(manager))
}

pub(crate) fn desktop_tool_registry_generation(
    assembler: &PackageRuntimeAssembler,
    enabled_servers: &[McpServer],
) -> Result<String, String> {
    let snapshot = serde_json::to_vec(&(assembler.snapshot(), enabled_servers))
        .map_err(|error| format!("Failed to serialize tool registry generation: {error}"))?;
    Ok(blake3::hash(&snapshot).to_hex().to_string())
}

/// Keep the product registry and its package-policy tests on the same assembly
/// path. Copilot/Codex support the native judge; ACP owns its tool registry.
pub(crate) fn register_delegation_tools(tools: &mut ToolRegistry, runtime: &DelegationRuntime) {
    tools.register(Box::new(SubagentTool::from_runtime(runtime.clone())));
    tools.register(Box::new(SubagentModelsTool::from_runtime(runtime)));
    tools.register(Box::new(SubagentBatchTool::from_runtime(runtime.clone())));
    tools.register(Box::new(JudgeSubagentResultsTool::from_runtime(
        runtime.clone(),
    )));
    tools.register(Box::new(ObserveSubagentBatchTool::from_runtime(
        runtime.clone(),
    )));
    for lifecycle_tool in SubagentLifecycleTool::all(runtime.clone()) {
        tools.register(Box::new(lifecycle_tool));
    }
}

pub async fn build_desktop_agent_session_dependencies(
    request: DesktopAgentSessionDependencyRequest<'_>,
) -> Result<DesktopAgentSessionDependencies, String> {
    let DesktopAgentSessionDependencyRequest {
        worker_routes,
        workers_disabled,
        parent_connection_id,
        app_handle,
        app_cfg,
        phone_host,
        media_generation,
        workspace,
        preview_host,
        agent_runtime,
        db,
        mcp_manager,
        event_seq,
        conversation_id,
        task_run_id,
        turn_id,
        message,
        pinned_skill_ids,
        provider_config,
        executor_config,
        root_allowed_tools,
        subagent_allowed_tools,
        subagent_allowed_skill_ids,
        subagent_lifecycle,
        cancel_token,
        plan_mode,
        mcp_call_timeout_secs,
        terminal_state,
        browser_state,
    } = request;
    let parent_runtime = agent_runtime.clone();
    let image_subscription = agent_runtime.clone();
    let image_model = executor_config.model.clone();
    let image_source = app_cfg.image_generation.source;
    let fast_control = executor_config.request_kind.is_fast_computer_use();
    let panel_tools = executor_config.panel_plan.as_ref().map(|plan| plan.tools());
    let code_mode = !fast_control && app_cfg.experimental_code_mode;

    let skill_select_started = Instant::now();
    let (selected_skills, auto_loaded_skills) = if fast_control {
        Default::default()
    } else {
        nexa_core::skills::get_turn_skills(
            db,
            message,
            3usize.max(pinned_skill_ids.len()),
            pinned_skill_ids,
        )
        .unwrap_or_else(|err| {
            warn!("Failed to select skills for task run {task_run_id}: {err}");
            Default::default()
        })
    };
    let skill_select_ms = elapsed_ms(skill_select_started);

    let tool_registry_started = Instant::now();
    let package_assembler = PackageRuntimeAssembler::database_builtin(db);
    emit_agent_frontend_event_with_presentation(
        event_seq,
        conversation_id,
        task_run_id,
        Some(turn_id),
        AgentEvent::Status {
            content: "Loading tools and MCP servers".to_string(),
            tone: None,
        },
        AgentRunEventVisibility::Internal,
        AgentRunDisplayKind::Status,
        AgentRunEventImportance::Low,
    )
    .await;
    let enabled_servers = (!fast_control).then(|| {
        db.get_enabled_mcp_servers().map_err(|error| {
            warn!("Failed to load enabled MCP servers: {error}");
            error
        })
    });
    let configuration_generation = package_assembler
        .as_ref()
        .ok()
        .zip(enabled_servers.as_ref().and_then(|r| r.as_ref().ok()))
        .and_then(|(assembler, servers)| {
            desktop_tool_registry_generation(assembler, servers)
                .map_err(|error| warn!("{error}"))
                .ok()
        });
    let manager = mcp_manager.as_ref();
    let generation = configuration_generation.as_ref().map(|generation| {
        registry_cache_key(mcp_manager, generation, manager.registry_generation())
    });
    let snapshot_cache = DESKTOP_TOOL_REGISTRY_SNAPSHOT.get_or_init(|| TokioMutex::new(None));
    let cached_tools = if fast_control {
        None
    } else {
        let snapshot = snapshot_cache.lock().await;
        generation.as_ref().and_then(|generation| {
            snapshot
                .as_ref()
                .filter(|snapshot| {
                    snapshot.generation == *generation
                        && snapshot.manager.ptr_eq(&Arc::downgrade(mcp_manager))
                })
                .map(|snapshot| snapshot.tools.clone())
        })
    };
    let mut active_generation = cached_tools.as_ref().and(generation.clone());
    let (mut tools, mcp_sync_ms) = if fast_control {
        // Build from the same package authority without starting connectors,
        // populating the chat cache or waiting for another session's MCP sync.
        active_generation = None;
        (
            package_assembler
                .as_ref()
                .map(PackageRuntimeAssembler::builtin_tool_registry)
                .unwrap_or_else(|_| canonical_builtin_tool_registry()),
            0,
        )
    } else if let Some(tools) = cached_tools {
        (tools, 0)
    } else {
        let mut tools = package_assembler
            .as_ref()
            .map(PackageRuntimeAssembler::builtin_tool_registry)
            .unwrap_or_else(|error| {
                warn!("Failed to initialize Package Runtime Assembler: {error}");
                canonical_builtin_tool_registry()
            });
        let mcp_sync_started = Instant::now();
        let mut registry_snapshot_complete = matches!(enabled_servers, Some(Ok(_)));
        let conversational = executor_config.request_kind == AgentRequestKind::MainAgentStep
            && parent_runtime.is_none()
            && !plan_mode
            && root_allowed_tools.is_none()
            && pinned_skill_ids.is_empty()
            && auto_loaded_skills.is_empty()
            && !executor_config.assigned_workers.any()
            && nexa_core::agent::route::independent_question(message);
        if registry_snapshot_complete && conversational {
            // Reconcile permissions synchronously. An incomplete projection
            // never becomes the cached registry for a subsequent tool task.
            registry_snapshot_complete = manager
                .schedule_catalog_refresh(db, Some(mcp_call_timeout_secs))
                .unwrap_or_else(|error| {
                    warn!("Failed to schedule enabled MCP servers: {error}");
                    false
                });
        } else if registry_snapshot_complete {
            match manager
                .sync_from_database(db, Some(mcp_call_timeout_secs))
                .await
            {
                Ok(errors) => {
                    registry_snapshot_complete = errors.is_empty();
                    for (server_id, error) in errors {
                        warn!("Failed to sync MCP server {server_id}: {error}");
                    }
                }
                Err(error) => {
                    registry_snapshot_complete = false;
                    warn!("Failed to sync enabled MCP servers: {error}");
                }
            }
        }
        // Registration reads one immutable projection. A catalog mutation
        // during that read invalidates caching instead of labelling old tools
        // with the new generation. No cache lock is held during connector I/O.
        let registry_generation = manager.registry_generation();
        if let Err(error) = manager.register_tools(&mut tools) {
            registry_snapshot_complete = false;
            warn!("Failed to register MCP tools: {error}");
        }
        let current_configuration = PackageRuntimeAssembler::database_builtin(db)
            .ok()
            .zip(db.get_enabled_mcp_servers().ok())
            .and_then(|(assembler, servers)| {
                desktop_tool_registry_generation(&assembler, &servers).ok()
            });
        registry_snapshot_complete &= configuration_generation == current_configuration
            && registry_generation == manager.registry_generation();
        let mcp_sync_ms = elapsed_ms(mcp_sync_started);
        if registry_snapshot_complete {
            if let Some(configuration_generation) = configuration_generation {
                let generation =
                    registry_cache_key(mcp_manager, &configuration_generation, registry_generation);
                let mut snapshot = snapshot_cache.lock().await;
                if registry_generation == manager.registry_generation() {
                    active_generation = Some(generation.clone());
                    *snapshot = Some(DesktopToolRegistrySnapshot {
                        manager: Arc::downgrade(mcp_manager),
                        generation,
                        tools: tools.clone(),
                    });
                }
            }
        }
        (tools, mcp_sync_ms)
    };

    // The registry cache is shared by conversations. Bind the saved preference
    // to this turn only, after cloning the cached adapters.
    tools = tools.with_computer_use_mode(if fast_control {
        nexa_core::app_settings::ComputerUseMode::Fast
    } else {
        nexa_core::app_settings::ComputerUseMode::Standard
    });
    let delegation_runtime = if fast_control || workers_disabled {
        None
    } else {
        let mut runtime = DelegationRuntime::new(
            provider_config,
            executor_config,
            subagent_allowed_tools,
            subagent_allowed_skill_ids,
            subagent_lifecycle,
            cancel_token,
            Some(task_run_id.to_string()),
            Some(conversation_id.to_string()),
        );
        runtime.set_worker_routes(parent_connection_id, worker_routes);
        if let Some(kind) = parent_runtime {
            runtime = runtime.with_parent_runtime(kind);
        }
        runtime.restore_accounting(db);
        register_delegation_tools(&mut tools, &runtime);
        Some(runtime)
    };
    if let Some(terminal_state) = terminal_state {
        tools.register(Box::new(TerminalAgentTool::new(terminal_state)));
    }
    tools.register(Box::new(
        nexa_core::tools::phone_control_tool::PhoneControlTool(phone_host),
    ));
    if tools.get("manage_source").is_some() {
        let app = app_handle.clone();
        tools = tools.without_names(&["manage_source"]);
        tools.register(Box::new(nexa_core::tools::manage_source_tool::ManageSourceTool::with_host(
            move |id, scan| {
                use tauri::Manager;
                let event = if scan { "knowledge:source-changed" } else { "knowledge:source-removed" };
                crate::app_events::emit_app_event(&app, event, id);
                let mut status = crate::commands::sync_source_watch(&app, id)
                    .err()
                    .map(|error| format!("Watch update failed. {error} "))
                    .unwrap_or_default();
                if scan {
                    let handle = app.clone();
                    let id = id.to_owned();
                    tauri::async_runtime::spawn(async move {
                        if let Err(error) = crate::commands::scan_source(handle.state(), handle.clone(), id).await {
                            warn!("Could not index a registered source: {error}");
                        }
                    });
                    status.push_str("Scan scheduled. Check progress in Sources before relying on search results.");
                }
                status
            },
        )));
    }
    tools = tools.without_names(&["browser_session"]);
    tools.register(Box::new(NativeBrowserSessionTool::new(browser_state)));
    tools = tools.without_names(&["open_in_nexa"]);
    tools.register(Box::new(
        nexa_core::tools::open_in_nexa_tool::OpenInNexaTool::new(preview_host),
    ));
    tools.register(Box::new(
        nexa_core::tools::video_generation_tool::GenerateVideoTool(media_generation),
    ));
    let before_package_filter_count = tools.tool_names().len();
    tools = crate::image_generation_tool::install_desktop_image_tool(
        tools,
        image_source,
        image_subscription,
        image_model,
    );
    let current_prefilter = tools.clone();
    let assembled =
        package_assembler.map(|assembler| assembler.assemble_available_tool_registry(tools));
    if let Ok(capabilities) = &assembled {
        if !capabilities.quarantined_tools.is_empty() {
            let unavailable = capabilities.quarantined_tools.join(", ");
            warn!("Desktop tools quarantined because their package declarations are missing: {unavailable}");
            emit_agent_frontend_event(
                event_seq, conversation_id, task_run_id, Some(turn_id),
                AgentEvent::Status {
                    content: format!("These tools are unavailable because their capability declarations are missing: {unavailable}. Other authorized tools remain available."),
                    tone: Some("warning".to_string()),
                },
            ).await;
        }
    }
    let package_snapshot_cache =
        DESKTOP_PACKAGE_REGISTRY_SNAPSHOT.get_or_init(|| TokioMutex::new(None));
    let mut package_snapshot_guard = package_snapshot_cache.lock().await;
    let resolution = resolve_desktop_package_registry(
        &current_prefilter,
        assembled,
        active_generation.as_deref(),
        package_snapshot_guard.as_ref(),
    );
    if let Some(snapshot) = resolution.successful_snapshot.clone() {
        *package_snapshot_guard = Some(snapshot);
    }
    drop(package_snapshot_guard);
    resolution.ensure_ready()?;
    tools = resolution.tools;
    let after_package_filter_count = tools.tool_names().len();
    if before_package_filter_count != after_package_filter_count {
        info!(
            "Package Runtime Assembler resolved tool registry from {before_package_filter_count} to {after_package_filter_count} tools"
        );
    }
    let missing_core_tools = missing_core_runtime_tools(&tools);
    if let Some(error) = resolution.error {
        if resolution.used_last_known_good {
            warn!(
                "Failed to filter tool registry through Package Host for task run {task_run_id}: {error}; retaining the previous successfully filtered registry projection for this generation"
            );
        } else {
            warn!(
                "Failed to filter tool registry through Package Host for task run {task_run_id}: {error}; no matching successful projection exists, so the registry is failing closed"
            );
        }
    } else if missing_core_tools.is_empty() {
        info!(
            "RegistryHealth status=healthy tool_count={after_package_filter_count} missing_core_tools=[]"
        );
    } else {
        warn!(
            "RegistryHealth status=degraded tool_count={after_package_filter_count} missing_core_tools={missing_core_tools:?}; Package Host filtering remains authoritative"
        );
    }
    if plan_mode {
        let before_count = tools.tool_names().len();
        tools = tools.plan_mode_filtered();
        let after_count = tools.tool_names().len();
        info!(
            "Plan mode tool registry filtered from {before_count} to {after_count} read-only tools"
        );
        emit_agent_frontend_event(
            event_seq,
            conversation_id,
            task_run_id,
            Some(turn_id),
            AgentEvent::Status {
                content: "Plan mode active: write, execution, MCP, automation, and delegation tools are disabled."
                    .to_string(),
                tone: Some("info".to_string()),
            },
        ).await;
    }

    if let Some(root_allowed_tools) = root_allowed_tools.as_deref() {
        let before_count = tools.tool_names().len();
        tools = filter_root_tool_registry(tools, root_allowed_tools);
        info!(
            "Root workflow tool allowlist filtered registry from {before_count} to {} tools",
            tools.tool_names().len()
        );
    }
    if !app_cfg.personal_memory_reads && !app_cfg.personal_memory_writes {
        let names = tools
            .tool_names()
            .into_iter()
            .filter(|name| name != "manage_user_memory")
            .collect::<Vec<_>>();
        tools = tools.filtered_for_execution(&names);
    }
    if fast_control {
        tools = tools.filtered(
            &panel_tools
                .unwrap_or_else(|| vec!["computer_use".into(), "desktop_automation".into()]),
        );
    }
    tools = tools.with_workspace(workspace);
    if code_mode {
        nexa_core::tools::context_history_tool::ContextHistoryTool::enable_code_mode(&mut tools);
    }
    // Delegated workers inherit the already-filtered root registry and can
    // only narrow it further through their own role/tool policy.
    if let Some(runtime) = delegation_runtime.as_ref() {
        runtime.set_tool_registry(tools.clone());
    }

    Ok(DesktopAgentSessionDependencies {
        delegation_runtime,
        tools,
        selected_skills,
        auto_loaded_skills,
        metrics: DesktopAgentDependencyMetrics {
            skill_select_ms,
            mcp_sync_ms,
            tool_registry_ms: elapsed_ms(tool_registry_started),
        },
    })
}

pub(crate) fn filter_root_tool_registry(
    tools: ToolRegistry,
    allowed_tools: &[String],
) -> ToolRegistry {
    let normalized = allowed_tools
        .iter()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect::<Vec<_>>();
    tools.filtered_for_execution(&normalized)
}

pub(crate) fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub(crate) fn requires_explicit_desktop_approval(req: &ApprovalRequest) -> bool {
    req.tool_name == "computer_control"
        || req.is_desktop_session_grant()
        || req.target_kind == "desktop_view_action"
        || req.target_kind == "desktop_submission"
        || req.target_kind == "screen_disclosure"
        || req.target_kind == "desktop_window_task"
        || req.target_kind == "browser_action"
}

pub(crate) fn is_desktop_approval(tool: &str) -> bool {
    matches!(
        tool,
        "computer_control" | "computer_observe" | "nexa_desktop" | "desktop_review"
    )
}

// The caller may time out or cancel its own select! before our callback
// returns. Close the responder immediately and retire just this registration.
struct ApprovalWait<'a> {
    pending: &'a PendingToolApprovals,
    id: &'a str,
    receiver: tokio::sync::oneshot::Receiver<ApprovalDecision>,
    registered: bool,
}

impl Drop for ApprovalWait<'_> {
    fn drop(&mut self) {
        if !self.registered {
            return;
        }
        self.receiver.close();
        fn retire(map: &mut HashMap<String, PendingToolApproval>, id: &str) {
            // An older dropped waiter must never remove a new live response.
            if map.get(id).is_some_and(|item| item.sender.is_closed()) {
                map.remove(id);
            }
        }
        if let Ok(mut map) = self.pending.try_lock() {
            retire(&mut map, self.id);
        } else if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let pending = Arc::clone(self.pending);
            let id = self.id.to_owned();
            runtime.spawn(async move {
                let mut map = pending.lock().await;
                retire(&mut map, &id);
            });
        }
    }
}

pub(crate) fn build_desktop_approval_callback(
    input: DesktopApprovalCallbackInput,
) -> ApprovalCallback {
    let DesktopApprovalCallbackInput {
        db,
        task_run_id,
        approval_runtime,
        cancellation,
        desktop_stop,
    } = input;
    let pending = approval_runtime.pending;
    let session_store = approval_runtime.session_store;
    let approval_mode = approval_runtime.approval_mode;

    Arc::new(move |req: ApprovalRequest| {
        let db = Arc::clone(&db);
        let pending = Arc::clone(&pending);
        let store = session_store.clone();
        let task_run_id = task_run_id.clone();
        let cancellation = cancellation.clone();
        let desktop_stop = desktop_stop.clone();
        Box::pin(async move {
            let desktop = is_desktop_approval(&req.tool_name);
            if desktop && desktop_stop.is_cancelled() {
                return ApprovalDecision::Deny;
            }
            if let Some(decision) = approval_mode
                .short_circuit()
                .filter(|decision| {
                    req.target_kind != "desktop_submission" || !decision.is_allowed()
                })
                .filter(|decision| req.choices.is_empty() || !decision.is_allowed())
            {
                return decision;
            }
            let permission_key = ToolPermissionKey::from_request(&req);
            let hard_confirmation =
                !req.choices.is_empty() || requires_explicit_desktop_approval(&req);
            let nexa_session = req.is_desktop_session_grant();
            let reusable_window_grant = nexa_session
                || (req.target_kind == "desktop_window_task"
                    && matches!(
                        req.tool_name.as_str(),
                        "computer_control" | "computer_observe"
                    ));
            if let Ok(Some(policy)) = db.resolve_tool_permission_policy(&permission_key) {
                if policy == "never" {
                    return ApprovalDecision::Deny;
                }
            }

            if !hard_confirmation || reusable_window_grant {
                let decision = if nexa_session {
                    store.get(&permission_key.permission_key())
                } else {
                    store.resolve(&permission_key)
                };
                if decision == Some(ApprovalDecision::AllowSession) {
                    return ApprovalDecision::AllowOnce;
                }
            }

            let (tx, rx) = tokio::sync::oneshot::channel();
            let mut guard = pending.lock().await;
            if desktop && desktop_stop.is_cancelled() {
                return ApprovalDecision::Deny;
            }
            guard.insert(
                req.id.clone(),
                PendingToolApproval {
                    request: req.clone(),
                    task_run_id: task_run_id.clone(),
                    sender: tx,
                },
            );
            drop(guard);
            let mut wait = ApprovalWait {
                pending: &pending,
                id: &req.id,
                receiver: rx,
                registered: true,
            };
            let decision = tokio::select! {
                biased;
                _ = cancellation.cancelled() => ApprovalDecision::Deny,
                _ = desktop_stop.cancelled(), if desktop => ApprovalDecision::Deny,
                decision = &mut wait.receiver => decision.unwrap_or(ApprovalDecision::Deny),
                _ = tokio::time::sleep(req.remaining_timeout()), if req.choices.is_empty() || req.expires_at.is_some() => ApprovalDecision::Deny,
            };
            pending.lock().await.remove(&req.id);
            wait.registered = false;
            if desktop && desktop_stop.is_cancelled() {
                return ApprovalDecision::Deny;
            }
            if !req.choices.is_empty() {
                return match decision {
                    ApprovalDecision::SelectOption(index)
                        if (index as usize) < req.choices.len() =>
                    {
                        decision
                    }
                    _ => ApprovalDecision::Deny,
                };
            }
            match decision {
                ApprovalDecision::AllowSession => {
                    if hard_confirmation && !reusable_window_grant {
                        return ApprovalDecision::AllowOnce;
                    }
                    store.set(&req.permission_key, ApprovalDecision::AllowSession);
                }
                ApprovalDecision::Never => {
                    if hard_confirmation {
                        return ApprovalDecision::Deny;
                    }
                    let key = ToolPermissionKey::from_request(&req);
                    let _ = db.save_tool_permission_policy(&key, "never");
                }
                _ => {}
            }
            decision
        })
    })
}
