use super::*;

pub(super) struct WorkerStageMetrics {
    pub(super) history_load_ms: u64,
    pub(super) context_build_ms: u64,
    pub(super) skill_select_ms: u64,
    pub(super) tool_registry_ms: u64,
    pub(super) request_build_ms: u64,
}

pub(super) struct PreparedSubagentWorker {
    pub(super) isolation: nexa_core::workspace::worker::WorkerIsolationMode,
    pub(super) worker_cancel_token: CancellationToken,
    pub(super) role_profile: Option<&'static SubagentRoleProfile>,
    pub(super) requested_task_id: Option<String>,
    pub(super) session_id: String,
    pub(super) previous_session: Option<SubagentSessionSnapshot>,
    pub(super) config: AgentConfig,
    pub(super) provider: crate::desktop_agent_session::DesktopAgentBackend,
    pub(super) effective_provider_type: ProviderType,
    pub(super) effective_model: Option<String>,
    pub(super) model_route_fallback: bool,
    pub(super) delegation_limits: DelegationLimitsV2,
    pub(super) context_snapshot: Arc<DelegationContextSnapshot>,
    pub(super) run_deadline_ms: Option<u64>,
    pub(super) effective_allowed_tools: Vec<String>,
    pub(super) effective_source_scope: Vec<String>,
    pub(super) preflight: SubagentPreflightReport,
    pub(super) evidence_handoff: Vec<EvidenceHandoffItem>,
    pub(super) enabled_skills: Vec<Skill>,
    pub(super) applied_skill_refs: Vec<AppliedSkillRef>,
    pub(super) tools: ToolRegistry,
    pub(super) request_text: String,
    pub(super) reserved_tokens: u32,
    pub(super) context_snapshot_artifact: serde_json::Value,
    pub(super) effective_model_budgets: serde_json::Value,
    pub(super) subtask_input: serde_json::Value,
    pub(super) source_scope_applied: bool,
    pub(super) metrics: WorkerStageMetrics,
}

pub(super) async fn prepare_subagent_worker(
    runtime: &DelegationRuntime,
    db: &Database,
    inherited_source_scope: Vec<String>,
    args: &SpawnSubagentArgs,
    call_label: &str,
    worker_id: Option<&str>,
) -> Result<PreparedSubagentWorker, CoreError> {
    let worker_cancel_token = runtime.cancel_token.child_token();
    let is_judge = runtime.worker_lane == Some(crate::delegation_scheduler::DelegationLane::Judge);
    let role_profile = resolve_role_profile(args.role_id.as_deref(), args.role.as_deref())?;
    let requested_task_id = args.task_id.clone();
    let session_id = requested_task_id.clone().unwrap_or_else(|| {
        worker_id
            .map(str::to_string)
            .unwrap_or_else(|| call_label.to_string())
    });
    let history_load_started = Instant::now();
    let previous_session = requested_task_id
        .as_deref()
        .and_then(|task_id| runtime.restore_session_snapshot(db, task_id));
    let history_load_ms = instant_elapsed_ms(history_load_started);
    let context_build_started = Instant::now();
    let assignment = runtime.worker_assignment(args);
    let ResolvedWorker {
        mut config,
        provider: provider_config,
        native: native_runtime,
        external,
        connection,
        binding,
    } = resolve_subagent_route(runtime, db, &args.route, assignment.map(|(_, pin)| pin))?;
    let model_route_fallback = false;
    let provider = if let Some(kind) = native_runtime.clone() {
        crate::desktop_agent_session::DesktopAgentBackend::Runtime { kind, external }
    } else {
        crate::desktop_agent_session::DesktopAgentBackend::Nexa(
            create_provider(provider_config.clone()).map_err(|error| {
                subagent_preflight_failure(
                    SubagentPreflightStage::Provider,
                    "provider_configuration_invalid",
                    false,
                    error.to_string(),
                )
            })?,
        )
    };
    let preflight = if let crate::desktop_agent_session::DesktopAgentBackend::Nexa(provider) =
        &provider
    {
        tokio::select! {
            biased;
            _ = worker_cancel_token.cancelled() => return Err(CoreError::Cancelled("Worker initialization cancelled".into())),
            result = provider.model_preflight(config.model.as_deref().unwrap_or_default(), true) => result?,
        }
    } else {
        Default::default()
    };
    let live_model = preflight.limits.as_ref();
    let catalog_authoritative = live_model.is_some()
        || native_runtime.is_none()
            && config.model.as_deref().is_some_and(|model| {
                nexa_core::provider_catalog::endpoint_model_catalog_limits_are_authoritative(
                    provider_catalog_key(provider_config.provider_type),
                    provider_config.base_url.as_deref(),
                    model,
                )
            });
    config.catalog_limits_authoritative = Some(catalog_authoritative);
    // A worker may select a different model from the parent's image-capable
    // route. Keep exact inherited eligibility only while its identity matches.
    let changed_route = connection.is_some()
        || native_runtime != runtime.parent_runtime
        || config.model != runtime.base_config.model
        || provider_config.provider_type != runtime.provider_config.provider_type
        || provider_config.base_url != runtime.provider_config.base_url;
    if changed_route || catalog_authoritative || preflight.native_images.is_some() {
        let selected_image_support = connection
            .as_ref()
            .and_then(|id| {
                db.resolve_runtime_capability(
                    &nexa_core::capability_registry::RegistryScope {
                        agent_id: Some(id.clone()),
                        ..Default::default()
                    },
                    "text_generation",
                )
                .ok()
                .flatten()
            })
            .filter(|route| {
                Some(route.model_id.as_str()) == config.model.as_deref()
                    && route.provider_config.provider_type == provider_config.provider_type
                    && route.provider_config.base_url == provider_config.base_url
            })
            .map(|route| route.snapshot.native_image_input);
        // Workers instantiate a direct provider, so the selected descriptor
        // applies independently of any fallback plan on the parent or preset.
        config.native_vision = Some(
            preflight
                .native_images
                .or(selected_image_support)
                .unwrap_or_else(|| {
                    catalog_authoritative
                        && config.model.as_deref().is_some_and(|model| {
                            nexa_core::llm::model_declares_vision_support(
                                &provider_config.provider_type,
                                model,
                            )
                        })
                }),
        );
    }
    if let Some(policy) = &config.native_image_policy {
        config.native_vision = Some(policy.allows(
            config.native_vision.unwrap_or(false),
            crate::desktop_agent_session::provider_config_is_local(&provider_config)
                && !preflight.requires_remote_policy,
        ));
    }
    if native_runtime.is_none() {
        apply_explicit_worker_reasoning(&mut config, &provider_config, &args.route)?;
    } else if let Some(effort) = args.route.reasoning_effort.clone() {
        config.reasoning_enabled = Some(effort != ReasoningEffort::None);
        config.reasoning_effort = Some(effort);
        config.thinking_budget = None;
    }
    // Workers execute a handoff; the parent's fan-out and final-synthesis
    // policies must not become recursive worker completion requirements.
    config.power_mode = Default::default();
    config.collaboration_mode = Default::default();
    config.orchestration_profile = Default::default();
    config.custom_orchestration = None;
    let effective_model = config.model.clone();
    let effective_model_id = effective_model
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .ok_or_else(|| {
            subagent_preflight_failure(
                SubagentPreflightStage::Provider,
                "model_unresolved",
                false,
                "No effective model was resolved.",
            )
        })?
        .to_string();
    let effective_provider_type = config
        .provider_type
        .unwrap_or(provider_config.provider_type);
    // The adapter name is "openai" for many compatible vendors. Artifacts
    // must identify the selected provider, not that shared wire adapter.
    let provider_id = native_runtime
        .as_ref()
        .map(|kind| kind.provider())
        .unwrap_or_else(|| provider_catalog_key(effective_provider_type))
        .to_string();
    let catalog_limits = live_model.map(|model| model.limits.clone()).or_else(|| {
        effective_model
            .as_deref()
            .filter(|_| catalog_authoritative)
            .and_then(|model| model_limits_from_catalog(effective_provider_type, model))
    });
    if let Some(model) = live_model {
        config.resolved_catalog_limits = Some(model.clone());
    }
    let mut delegation_limits = runtime.budget.limits().await;
    if runtime.base_config.delegation_limits_v2.is_none()
        && (connection.is_some()
            || effective_model != runtime.base_config.model
            || provider_config.provider_type != runtime.provider_config.provider_type
            || provider_config.base_url != runtime.provider_config.base_url)
    {
        // Legacy parent model limits are not explicit worker limits. Resolve
        // those defaults from the selected route while keeping shared budgets.
        delegation_limits.input_context_policy = config
            .context_window
            .map(|limit| DelegationLimitPolicy::Explicit(u64::from(limit)))
            .unwrap_or(DelegationLimitPolicy::Auto);
        delegation_limits.max_output_tokens_per_worker = config
            .max_tokens
            .map(|limit| DelegationLimitPolicy::Explicit(u64::from(limit)))
            .unwrap_or(DelegationLimitPolicy::Auto);
    }
    config.max_iterations = args.max_iterations.unwrap_or(config.max_iterations);
    let resolved_model_context = if native_runtime.is_some() {
        ResolvedContextWindow {
            capacity_tokens: None,
            authority: ContextWindowAuthority::ProviderManaged,
        }
    } else if let Some(capacity) = live_model
        .and_then(|model| model.limits.context_tokens)
        .and_then(|n| u32::try_from(n).ok())
    {
        ResolvedContextWindow {
            capacity_tokens: Some(capacity),
            authority: ContextWindowAuthority::Catalog,
        }
    } else {
        resolve_endpoint_model_context_window(
            provider_catalog_key(provider_config.provider_type),
            provider_config.base_url.as_deref(),
            &effective_model_id,
            None,
        )
    };
    if native_runtime.is_some()
        && matches!(
            delegation_limits.input_context_policy,
            DelegationLimitPolicy::Explicit(_)
        )
    {
        return Err(subagent_preflight_failure(SubagentPreflightStage::Policy,
            "native_input_limit_unsupported", false,
            "This subscription runtime manages its full input context. Use an automatic input limit or an API worker route; handoff-context budgets remain available."));
    }
    if native_runtime.is_some()
        && matches!(
            delegation_limits.max_output_tokens_per_worker,
            DelegationLimitPolicy::Explicit(_)
        )
    {
        return Err(subagent_preflight_failure(SubagentPreflightStage::Policy,
            "native_output_limit_unsupported", false,
            "This subscription runtime does not expose an output-token cap. Use automatic output limits or an API worker route; the explicit limit was not ignored."));
    }
    let context_authority = apply_delegated_model_limits(
        &mut config,
        delegation_limits.input_context_policy,
        delegation_limits.max_output_tokens_per_worker,
        resolved_model_context,
        catalog_limits
            .as_ref()
            .and_then(|limits| limits.max_output_tokens),
        runtime.base_config.delegation_limits_v2.is_some(),
    );
    config.context_window_resolution = Some(ResolvedContextWindow {
        capacity_tokens: config.context_window,
        authority: context_authority,
    });
    if let Some(worker_limit) = delegation_limits
        .max_actual_tokens_per_worker
        .and_then(|limit| u32::try_from(limit).ok())
    {
        if native_runtime.is_none() {
            config.max_tokens = Some(config.max_tokens.unwrap_or(worker_limit).min(worker_limit));
        }
        config.max_actual_tokens_per_run = Some(worker_limit);
    }
    let model_context_limit = config.context_window;
    let handoff_budget_snapshot = runtime.budget.snapshot().await;
    let fair_share_divisor = handoff_budget_snapshot
        .max_parallel
        .min(handoff_budget_snapshot.remaining_calls.unwrap_or(u32::MAX))
        .max(1);
    let fair_share = handoff_budget_snapshot.remaining_tokens / fair_share_divisor;
    let control_lane_role = matches!(
        role_profile.map(|profile| profile.id),
        Some("verifier" | "critic")
    );
    let automatic_handoff_budget = if control_lane_role {
        delegation_limits
            .max_actual_tokens_per_worker
            .and_then(|limit| u32::try_from(limit).ok())
            .unwrap_or(fair_share)
            .saturating_mul(3)
            / 5
    } else {
        fair_share.saturating_mul(3) / 5
    };
    let mut handoff_token_budget = delegation_limits
        .handoff_context_tokens_per_worker
        .and_then(|value| u32::try_from(value).ok())
        .unwrap_or(automatic_handoff_budget);
    if let Some(model_context_limit) = model_context_limit {
        handoff_token_budget = handoff_token_budget
            .min(model_context_limit.saturating_mul(3) / 5)
            .max(1.min(model_context_limit));
    } else {
        // Cumulative execution spending can be unlimited while the request
        // input must stay finite. Reuse the external runtime history envelope
        // (four bytes per estimated token), without inventing model capacity.
        handoff_token_budget = handoff_token_budget
            .min((crate::agent_runtime::EXTERNAL_HISTORY_MAX_BYTES / 4) as u32)
            .max(1);
    }
    // A handoff restricted to specific sources cannot carry an older parent
    // transcript containing summaries from a wider set of sources.
    let restricted_context = changed_route || args.source_ids.is_some();
    let context_snapshot = if restricted_context || is_judge {
        // Do not load the parent transcript, including compacted private
        // context, just to discard it before dispatch.
        Arc::new(load_delegation_context_snapshot(
            db,
            None,
            &effective_model_id,
            model_context_limit,
            0,
        ))
    } else {
        runtime.context_snapshot(
            db,
            &effective_model_id,
            model_context_limit,
            handoff_token_budget,
        )
    };
    let context_build_ms = instant_elapsed_ms(context_build_started);
    let run_deadline_ms = resolve_delegation_run_deadline_ms(
        &runtime.base_config,
        args.timeout_secs,
        delegation_limits.run_deadline_ms,
    );
    config.agent_timeout_secs =
        run_deadline_ms.map(|ms| u32::try_from(ms.div_ceil(1_000)).unwrap_or(u32::MAX).max(1));
    config.request_kind = AgentRequestKind::SubagentWorker;
    config.delegated_task = Some(args.task.trim().to_string());
    if !is_judge {
        // Keep the inherited policy byte-for-byte stable. Role-specific worker
        // instructions belong to the existing runtime tail, which both API and
        // subscription executors consume without granting additional tools.
        config
            .volatile_system_sections
            .push(build_subagent_instructions(
                args.role.as_deref(),
                role_profile,
            ));
    }
    let parent_registry = runtime.get_tool_registry().map_err(|error| {
        subagent_preflight_failure(
            SubagentPreflightStage::Policy,
            "tool_registry_unavailable",
            false,
            error.to_string(),
        )
    })?;
    let available_tool_names = parent_registry.tool_names();
    let baseline_allowed_tools =
        normalize_allowed_tools(runtime.allowed_tools.as_deref(), &available_tool_names);
    let mut effective_allowed_tools = resolve_allowed_tools_for_role(
        &baseline_allowed_tools,
        args.allowed_tools.as_deref(),
        role_profile,
    );
    effective_allowed_tools.retain(|name| can_delegate(name));
    if restricted_context {
        effective_allowed_tools.retain(|name| {
            !matches!(
                name.as_str(),
                "manage_user_memory"
                    | "manage_project_memory"
                    | "manage_agent_memory"
                    | "update_scratchpad"
                    | "search_sessions"
                    | "context_history"
            )
        });
    }
    let mut effective_source_scope =
        resolve_source_scope(&inherited_source_scope, args.source_ids.as_deref());
    use nexa_core::workspace::worker::WorkerIsolationMode;
    let isolation = worker_isolation(args, &parent_registry, &baseline_allowed_tools);
    let inherit = isolation == WorkerIsolationMode::Inherit;
    if !args.route.staged_files.is_empty() && isolation != WorkerIsolationMode::ArtifactStaging {
        return Err(subagent_preflight_failure(
            SubagentPreflightStage::Policy,
            "invalid_staged_files",
            false,
            "Staged files require artifact_staging and a workspace folder.",
        ));
    }
    if !inherit && !effective_source_scope.is_empty() {
        let parent = runtime.parent_conversation_id.as_deref().ok_or_else(|| {
            CoreError::InvalidInput("An isolated worker requires a parent conversation".into())
        })?;
        let linked = db.get_effective_conversation_source_scope(parent)?;
        effective_source_scope.retain(|id| linked.contains(id));
    }
    if (!args.route.required_checks.is_empty() && inherit)
        || args.route.required_checks.iter().any(|name| {
            !matches!(
                name.as_str(),
                "tests" | "lint" | "typecheck" | "build" | "office"
            )
        })
    {
        return Err(subagent_preflight_failure(SubagentPreflightStage::Policy,"invalid_candidate_checks",false,
            "Select an isolated workspace and choose required_checks from tests, lint, typecheck, build or office."));
    }
    if inherit {
        let read_only = parent_registry.read_only_worker().tool_names();
        if let Some(names) = &args.allowed_tools {
            if let Some(denied) = names
                .iter()
                .find(|n| effective_allowed_tools.contains(n) && !read_only.contains(n))
            {
                return Err(subagent_preflight_failure(
                    SubagentPreflightStage::Policy,
                    "worker_isolation_required",
                    false,
                    if args.route.isolation.is_some() {
                        format!("Explicit inherit is read-only. Omit isolation for an automatic private checkout, or keep {denied} with the parent.")
                    } else {
                        format!("A private checkout for {denied} needs a project workspace folder. Keep this check with the parent and delegate only reads.")
                    },
                ));
            }
        }
        effective_allowed_tools.retain(|name| read_only.contains(name));
    } else {
        // A verifier's general recommendations omit processes, but a
        // requested host check needs an actual checkout receipt. Never add
        // tools to an explicit selection, including an empty one.
        if args.allowed_tools.is_none() {
            for check in &args.route.required_checks {
                let tool = if check == "office" {
                    "office_artifact"
                } else {
                    "run_shell"
                };
                if baseline_allowed_tools.iter().any(|name| name == tool)
                    && !effective_allowed_tools.iter().any(|name| name == tool)
                {
                    effective_allowed_tools.push(tool.into());
                }
            }
        }
        let references = !effective_source_scope.is_empty();
        effective_allowed_tools.retain(|name| {
            nexa_core::workspace::worker::supports_tool(name)
                || (references && nexa_core::workspace::worker::is_reference_query(name))
        });
    }
    let mut preflight = validate_subagent_preflight(
        args,
        &effective_model_id,
        &provider_id,
        &baseline_allowed_tools,
        &effective_allowed_tools,
        &inherited_source_scope,
        &effective_source_scope,
        &context_snapshot,
    )?;
    let interaction = nexa_core::tool_visibility_policy::resolve_turn_capability_requirements(
        nexa_core::tool_visibility_policy::ToolVisibilityInput {
            query: args.task.trim(),
            system_prompt: &config.system_prompt,
            has_sources: !effective_source_scope.is_empty(),
        },
    )
    .interaction;
    if interaction.requires_desktop_observation() {
        preflight.pending_parent_verification.push("desktop".into());
    }
    if interaction.requires_visual_observation_after_mutation() || interaction.browser_observation {
        preflight.pending_parent_verification.push("browser".into());
    }
    let evidence_handoff = build_evidence_handoff(
        db,
        args.evidence_chunk_ids.as_deref(),
        (!inherit || !inherited_source_scope.is_empty() || args.source_ids.is_some())
            .then_some(effective_source_scope.as_slice()),
    )?;
    let skill_select_started = Instant::now();
    let selected_skill_query = format!(
        "{}\n{}",
        args.task,
        args.context.as_deref().unwrap_or_default()
    );
    let skill_index = runtime
        .skill_index
        .get_or_init(|| load_skill_index_snapshot(db));
    let enabled_skills = if is_judge {
        Vec::new()
    } else {
        let allowed =
            filter_enabled_skills(&skill_index.skills, runtime.allowed_skill_ids.as_deref());
        if native_runtime.is_some() {
            // Isolated workers cannot activate a catalog entry with manage_skill.
            // Rank before the handoff packet lists skill names as metadata.
            nexa_core::skills::select_skills_from_pool(allowed, &selected_skill_query, 3)
        } else {
            nexa_core::skills::select_available_skills_from_pool(allowed, &selected_skill_query)
        }
    };
    let applied_skill_refs = applied_skills(&enabled_skills);
    // Reuse a task only within its original route and access scope. A
    // narration can retain old file contents even after tools are removed.
    // Never persist endpoint URLs, profile arguments or credentials here.
    let route_fingerprint = blake3::hash(&serde_json::to_vec(&(
        &provider_id,
        &effective_model_id,
        &provider_config.base_url,
        connection
            .as_ref()
            .or(runtime.parent_connection_id.as_ref()),
        &binding,
        effective_source_scope.iter().collect::<BTreeSet<_>>(),
        effective_allowed_tools.iter().collect::<BTreeSet<_>>(),
        &runtime.allowed_skill_ids,
        parent_registry.workspace(),
        isolation,
        &args.route.staged_files,
        &args.route.owned_paths,
        db.privacy_revision()?,
    ))?)
    .to_hex()
    .to_string();
    let previous_session = previous_session
        .filter(|session| session.route_fingerprint.as_deref() == Some(route_fingerprint.as_str()));
    let skill_select_ms = instant_elapsed_ms(skill_select_started);
    let tool_registry_started = Instant::now();
    let tools =
        build_subagent_executor_tools(runtime, &effective_allowed_tools).map_err(|error| {
            subagent_preflight_failure(
                SubagentPreflightStage::Policy,
                "tool_registry_construction_failed",
                false,
                error.to_string(),
            )
        })?;
    let tools = if inherit {
        tools.read_only_worker()
    } else {
        tools
    };
    let tool_registry_ms = instant_elapsed_ms(tool_registry_started);
    let request_build_started = Instant::now();
    // Adjudication shares worker ownership/budgets, not its prose response
    // contract. This lane is host-owned and cannot be selected in tool input.
    let request_text = if is_judge {
        args.context
            .clone()
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| CoreError::Internal("The native judge request is missing".into()))?
    } else {
        build_subagent_request(
            args,
            role_profile,
            &effective_source_scope,
            &effective_allowed_tools,
            &applied_skill_refs,
            &evidence_handoff,
            previous_session.as_ref(),
        )
    };
    let request_build_ms = instant_elapsed_ms(request_build_started);
    let initial_output_credit = initial_output_credit(role_profile, args, &config);
    let inherited_skill_tokens = enabled_skills.iter().fold(0_u32, |total, skill| {
        total.saturating_add(estimate_tokens_for_model(
            &effective_model_id,
            &skill.content,
        ))
    });
    let reserved_tokens = estimate_reserved_tokens(
        &config,
        &request_text,
        &tools,
        context_snapshot.token_estimate,
        inherited_skill_tokens,
        initial_output_credit,
    );
    let budget_snapshot = runtime.budget.snapshot().await;
    finalize_subagent_preflight(
        &mut preflight,
        &budget_snapshot,
        reserved_tokens,
        run_deadline_ms,
    )?;
    let mut subtask_input = subtask_input_payload(
        "subagent_run",
        call_label,
        worker_id,
        args,
        role_profile,
        &effective_source_scope,
        &effective_allowed_tools,
        &applied_skill_refs,
        reserved_tokens,
        run_deadline_ms.map(|ms| ms.div_ceil(1_000)),
    );
    subtask_input["isolation"] = serde_json::json!(isolation);
    subtask_input["delegationLimitsV2"] =
        serde_json::to_value(&delegation_limits).unwrap_or_else(|_| serde_json::json!({}));
    if runtime.worker_lane == Some(crate::delegation_scheduler::DelegationLane::Judge) {
        subtask_input["kind"] = serde_json::json!("subagent_judgement");
    }
    subtask_input["initialOutputCredit"] = serde_json::json!(initial_output_credit);
    subtask_input["inheritedSkillTokens"] = serde_json::json!(inherited_skill_tokens);
    subtask_input["skillIndexGeneration"] = serde_json::json!(&skill_index.generation);
    subtask_input["preflight"] =
        serde_json::to_value(&preflight).unwrap_or_else(|_| serde_json::json!({}));
    let context_snapshot_artifact = serde_json::json!({
        "id": &context_snapshot.id,
        "routeFingerprint": route_fingerprint,
        "selectedMessageIds": &context_snapshot.selected_message_ids,
        "tokenEstimate": context_snapshot.token_estimate,
        "contextCapacity": context_snapshot.context_limit,
        "contextAuthority": context_authority,
        "handoffTokenBudget": context_snapshot.handoff_token_budget,
        "droppedInvalidMessages": context_snapshot.dropped_invalid_messages,
    });
    let output_authority = if native_runtime.is_some() {
        "provider_managed"
    } else {
        match delegation_limits.max_output_tokens_per_worker {
            DelegationLimitPolicy::Explicit(_) => "user_override",
            DelegationLimitPolicy::Auto
                if catalog_limits
                    .as_ref()
                    .and_then(|limits| limits.max_output_tokens)
                    .is_some() =>
            {
                "catalog_ceiling"
            }
            DelegationLimitPolicy::Auto => "safe_default",
        }
    };
    let effective_model_budgets = serde_json::json!({
        "provider": &provider_id,
        "model": config.model,
        "assignment": assignment.map(|(job,_)| job),
        "runtime": match native_runtime.as_ref() {
            Some(crate::agent_runtime::AgentRuntimeKind::Acp(_)) => "acp",
            Some(_) => "subscription",
            None => "api",
        },
        "reasoningEffort": config.reasoning_effort,
        "maxIterations": config.max_iterations,
        "runDeadlineMs": run_deadline_ms,
        "contextCapacity": config.context_window,
        "parentHistoryHandoff": context_snapshot.handoff_token_budget,
        "maxOutputPerStep": config.max_tokens,
        "maxActualTokensPerWorker": config.max_actual_tokens_per_run,
        "contextAuthority": context_authority,
        "outputAuthority": output_authority,
    });
    subtask_input["contextSnapshot"] = context_snapshot_artifact.clone();
    subtask_input["effectiveModelBudgets"] = effective_model_budgets.clone();
    Ok(PreparedSubagentWorker {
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
        reserved_tokens,
        context_snapshot_artifact,
        effective_model_budgets,
        subtask_input,
        source_scope_applied: !inherit
            || !inherited_source_scope.is_empty()
            || args
                .source_ids
                .as_deref()
                .is_some_and(|ids| !ids.is_empty()),
        metrics: WorkerStageMetrics {
            history_load_ms,
            context_build_ms,
            skill_select_ms,
            tool_registry_ms,
            request_build_ms,
        },
    })
}

pub(super) struct AdmittedSubagentWorker {
    pub(super) subtask: SubtaskRecorder,
    pub(super) subtask_run_id: Option<String>,
    pub(super) _lane_permit: tokio::sync::OwnedSemaphorePermit,
    pub(super) _batch_permit: Option<tokio::sync::OwnedSemaphorePermit>,
    pub(super) reservation: crate::delegation_scheduler::WorkerBudgetReservation,
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn admit_subagent_worker(
    runtime: &DelegationRuntime,
    db: &Database,
    call_label: &str,
    args: &SpawnSubagentArgs,
    execution_slots: WorkerExecutionSlots,
    launch_started: Instant,
    prepared: &PreparedSubagentWorker,
) -> Result<AdmittedSubagentWorker, CoreError> {
    let role_profile = prepared.role_profile;
    let reserved_tokens = prepared.reserved_tokens;
    let effective_model = &prepared.effective_model;
    let model_route_fallback = prepared.model_route_fallback;
    let worker_cancel_token = &prepared.worker_cancel_token;
    let subtask_input = &prepared.subtask_input;
    let WorkerStageMetrics {
        history_load_ms,
        context_build_ms,
        skill_select_ms,
        tool_registry_ms,
        request_build_ms,
    } = prepared.metrics;
    let parent_task_run_id = runtime.parent_task_run_id.clone();
    let role_label = subtask_role_label(args, role_profile, "Subagent");
    let mut subtask = SubtaskRecorder::create(
        db,
        parent_task_run_id.as_deref(),
        call_label,
        &role_label,
        subtask_input,
        reserved_tokens,
        format!("Subagent queued: {call_label}"),
        serde_json::json!({
            "callLabel": &call_label,
            "role": role_label,
            "task": &args.task,
            "modelPolicy": &args.model_policy,
            "effectiveModel": &effective_model,
            "modelRouteFallback": model_route_fallback,
            "reservedTokens": reserved_tokens,
        }),
    )?;
    subtask.record_launch_metrics(&[
        (
            "launch_ack_ms",
            Some(instant_elapsed_ms(launch_started)),
            None,
            "measured",
        ),
        ("history_load_ms", Some(history_load_ms), None, "measured"),
        ("context_build_ms", Some(context_build_ms), None, "measured"),
        ("skill_select_ms", Some(skill_select_ms), None, "measured"),
        ("mcp_sync_ms", Some(0), None, "shared_snapshot"),
        ("tool_registry_ms", Some(tool_registry_ms), None, "measured"),
        ("attachment_prepare_ms", Some(0), None, "not_applicable"),
        ("request_build_ms", Some(request_build_ms), None, "measured"),
    ]);
    let subtask_run_id = subtask.id().map(str::to_string);
    let is_verification = role_profile.is_some_and(|profile| profile.id == "verifier");
    let reservation = match runtime
        .budget
        .commit_lane_call(
            call_label,
            reserved_tokens,
            runtime.worker_lane.unwrap_or(if is_verification {
                crate::delegation_scheduler::DelegationLane::Verification
            } else {
                crate::delegation_scheduler::DelegationLane::Exploration
            }),
            worker_cancel_token,
        )
        .await
    {
        Ok(reservation) => reservation,
        Err(err) => {
            let err = subagent_admission_failure(&err);
            let output = serde_json::json!({
                "kind": "subagent_run_error",
                "callLabel": &call_label,
                "error": err.to_string(),
                "preflight": subagent_preflight_failure_from_error(&err),
            });
            subtask.finish(
                "failed",
                Some(&output),
                Some(&err.to_string()),
                Some(format!("Subagent failed: {call_label}")),
            );
            return Err(err);
        }
    };
    if let Err(err) = subtask.mark_started(
        "running",
        format!("Subagent started: {call_label}"),
        serde_json::json!({
            "subtaskRunId": &subtask_run_id,
            "callLabel": &call_label,
            "reservedTokens": reserved_tokens,
            "queueWaitMs": execution_slots.queue_wait_ms,
        }),
    ) {
        subtask.finish("failed", None, Some(&err.to_string()), None);
        return Err(err);
    }
    subtask.emit(
        format!("Subagent connecting: {call_label}"),
        "connecting",
        &serde_json::json!({
            "subtaskRunId": &subtask_run_id,
            "callLabel": &call_label,
        }),
    );
    Ok(AdmittedSubagentWorker {
        subtask,
        subtask_run_id,
        _lane_permit: execution_slots.lane,
        _batch_permit: execution_slots.batch,
        reservation,
    })
}

pub(super) struct SubagentSettlementInput {
    pub(super) candidate: Option<nexa_core::workspace::worker::WorkerCandidate>,
    pub(super) verification_source:
        Option<nexa_core::workflow_verification::VerificationSourceState>,
    pub(super) worker_id: Option<String>,
    pub(super) call_label: String,
    pub(super) args: SpawnSubagentArgs,
    pub(super) role_profile: Option<&'static SubagentRoleProfile>,
    pub(super) requested_task_id: Option<String>,
    pub(super) session_id: String,
    pub(super) previous_session: Option<SubagentSessionSnapshot>,
    pub(super) effective_model: Option<String>,
    pub(super) model_route_fallback: bool,
    pub(super) evidence_handoff: Vec<EvidenceHandoffItem>,
    pub(super) effective_source_scope: Vec<String>,
    pub(super) effective_allowed_tools: Vec<String>,
    pub(super) applied_skill_refs: Vec<AppliedSkillRef>,
    pub(super) preflight: SubagentPreflightReport,
    pub(super) context_snapshot_artifact: serde_json::Value,
    pub(super) effective_model_budgets: serde_json::Value,
    pub(super) source_scope_applied: bool,
}

pub(super) struct SubagentExecutionInput<'a> {
    pub(super) runtime: &'a DelegationRuntime,
    pub(super) db: &'a Database,
    pub(super) call_label: &'a str,
    pub(super) launch_started: Instant,
    pub(super) parent_task_run_id: Option<String>,
    pub(super) subtask_run_id: Option<String>,
    pub(super) session_id: String,
    pub(super) worker_cancel_token: CancellationToken,
    pub(super) effective_provider_type: ProviderType,
    pub(super) effective_model: Option<String>,
    pub(super) worker_actual_token_limit: Option<u32>,
    pub(super) run_deadline_ms: Option<u64>,
    pub(super) context_messages: Vec<Message>,
    pub(super) effective_source_scope: Vec<String>,
    pub(super) provider: crate::desktop_agent_session::DesktopAgentBackend,
    pub(super) tools: ToolRegistry,
    pub(super) config: AgentConfig,
    pub(super) enabled_skills: Vec<Skill>,
    pub(super) request_text: String,
    pub(super) steering_rx: Option<mpsc::UnboundedReceiver<AgentSteeringMessage>>,
    pub(super) lifecycle_events: Option<SubagentEventBridge>,
}

/// Async cancellation can drop a native runtime before its normal return path.
/// The transcript remains durable and must never retain a phantom running turn.
struct NativeWorkerTurnOwner {
    db: Database,
    turn_id: String,
    settled: bool,
}

impl NativeWorkerTurnOwner {
    fn finish(&mut self, status: &str) -> Result<(), CoreError> {
        self.db
            .finalize_conversation_turn(&self.turn_id, status, None, None)?;
        self.settled = true;
        Ok(())
    }
}

impl Drop for NativeWorkerTurnOwner {
    fn drop(&mut self) {
        if !self.settled {
            if let Err(error) = self.finish("interrupted") {
                warn!("Failed to settle abandoned delegated native transcript: {error}");
            }
        }
    }
}

pub(super) fn native_worker_dependencies(
    tools: ToolRegistry,
    active_skills: Vec<Skill>,
) -> crate::desktop_agent_session::DesktopAgentSessionDependencies {
    crate::desktop_agent_session::DesktopAgentSessionDependencies {
        delegation_runtime: None,
        tools,
        selected_skills: Vec::new(),
        auto_loaded_skills: active_skills,
        metrics: Default::default(),
    }
}

pub(super) async fn execute_subagent_worker(
    input: SubagentExecutionInput<'_>,
    reservation: &mut crate::delegation_scheduler::WorkerBudgetReservation,
) -> Result<(Result<Message, CoreError>, EventCapture), CoreError> {
    let SubagentExecutionInput {
        runtime,
        db,
        call_label,
        launch_started,
        parent_task_run_id,
        subtask_run_id,
        session_id,
        worker_cancel_token,
        effective_provider_type,
        effective_model,
        worker_actual_token_limit,
        run_deadline_ms,
        context_messages,
        effective_source_scope,
        provider,
        tools,
        config,
        enabled_skills,
        request_text,
        steering_rx,
        lifecycle_events,
    } = input;
    let native = matches!(
        &provider,
        crate::desktop_agent_session::DesktopAgentBackend::Runtime { .. }
    );
    let estimated_cost_micros = if native {
        None
    } else {
        nexa_core::usage_analytics::usage_cost_metadata(Some(effective_provider_type)).0
    };
    let non_streaming_completion = !native
        && (llm_streaming_disabled_by_env()
            || provider_uses_non_streaming_fallback(
                effective_provider_type,
                effective_model.as_deref().unwrap_or_default(),
            ));
    // Mutation attribution uses the parent's durable run identity while the
    // child still owns an isolated message stream and conversation context.
    let tools = if let Some(run_id) = parent_task_run_id.as_deref() {
        let parent = db.get_agent_task_run(run_id)?;
        tools.with_file_change_owner(nexa_core::turn_file_changes::FileChangeOwner {
            conversation_id: parent.conversation_id,
            turn_id: parent.turn_id,
            mutation_namespace: Some(subtask_run_id.as_deref().unwrap_or(&session_id).to_string()),
        })
    } else {
        tools
    };
    let steering_readiness = lifecycle_events
        .as_ref()
        .map(SubagentEventBridge::steering_readiness)
        .unwrap_or_default();
    let activity_runtime = match lifecycle_events.as_ref() {
        Some(events) => events.activity_runtime(),
        None => nexa_core::activity::ActivityRuntime::with_database(db.clone())?,
    };
    let (tx, event_rx) = mpsc::channel::<AgentEvent>(64);
    let services = runtime
        .execution_services
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let pump = SubagentEventPump::spawn(
        event_rx,
        SubagentEventPumpConfig {
            cancel_token: worker_cancel_token.clone(),
            worker_actual_token_limit,
            telemetry_db: db.clone(),
            telemetry_identity: parent_task_run_id.clone().zip(subtask_run_id.clone()),
            telemetry_call_label: call_label.to_string(),
            lifecycle: lifecycle_events,
            parent_events: services.as_ref().map(|services| services.events.clone()),
            launch_started,
            non_streaming_completion,
        },
    );
    let mut fatal_error_rx = pump.fatal_error_rx;
    let event_task = pump.task;
    let execution_cancel = worker_cancel_token.clone();
    let run_future: futures::future::BoxFuture<'_, Result<Message, CoreError>> = match provider {
        crate::desktop_agent_session::DesktopAgentBackend::Nexa(provider) => Box::pin(async move {
            let mut executor = AgentExecutor::new(provider, tools, config)
                .with_usage_identity(
                    format!(
                        "subagent:{}",
                        subtask_run_id.as_deref().unwrap_or(&session_id)
                    ),
                    parent_task_run_id.clone(),
                    subtask_run_id,
                )
                .with_cancel_token(execution_cancel.clone())
                .with_skills_override(enabled_skills)
                .with_activity_runtime(activity_runtime);
            if let Some(WorkerExecutionServices {
                approval, visual, ..
            }) = services
            {
                executor = executor
                    .with_approval_callback(approval)
                    .with_tool_visual_interpreter(visual);
            }
            if let Some(conversation) = runtime.parent_conversation_id.clone() {
                let turn = parent_task_run_id
                    .as_deref()
                    .map(|id| db.get_agent_task_run(id).map(|run| run.turn_id))
                    .transpose()?;
                executor = executor.with_tool_scope(conversation, turn);
            }
            if let Some(steering) = steering_rx {
                executor = executor.with_steering_receiver(steering);
            }
            executor
                .run_with_source_scope(
                    context_messages,
                    vec![ContentPart::Text { text: request_text }],
                    db,
                    None,
                    None,
                    Some(effective_source_scope),
                    tx,
                    0,
                )
                .await
        }),
        crate::desktop_agent_session::DesktopAgentBackend::Runtime { kind, external } => {
            Box::pin(async move {
                let WorkerExecutionServices {
                    approval,
                    visual: visual_interpreter,
                    ..
                } = services.ok_or_else(|| {
                    CoreError::Internal("Native worker execution services are unavailable".into())
                })?;
                let parent = runtime.parent_conversation_id.as_deref().ok_or_else(|| {
                    CoreError::InvalidInput("Native workers require a parent conversation".into())
                })?;
                let child = db.delegated_conversation(
                    parent,
                    &session_id,
                    kind.provider(),
                    effective_model.as_deref().unwrap_or_default(),
                )?;
                db.set_conversation_sources(&child.id, &effective_source_scope)?;
                let order = db.next_message_sort_order(&child.id)?;
                let user_id = uuid::Uuid::new_v4().to_string();
                db.add_message(&nexa_core::conversation::ConversationMessage {
                    id: user_id.clone(),
                    conversation_id: child.id.clone(),
                    role: nexa_core::llm::Role::User,
                    content: request_text.clone(),
                    tool_call_id: None,
                    tool_calls: vec![],
                    artifacts: None,
                    token_count: 0,
                    created_at: String::new(),
                    sort_order: order,
                    thinking: None,
                    image_attachments: None,
                })?;
                let child_turn =
                    db.create_conversation_turn(&child.id, &user_id, Some("SubagentWorker"))?;
                let mut owner = NativeWorkerTurnOwner {
                    db: db.clone(),
                    turn_id: child_turn.id.clone(),
                    settled: false,
                };
                let steering = steering_rx.unwrap_or_else(|| {
                    let (_, rx) = mpsc::unbounded_channel();
                    rx
                });
                let result =
                    crate::agent_runtime::run(crate::agent_runtime::AgentRuntimeTurnRequest {
                        advisors: None,
                        kind,
                        external,
                        config,
                        dependencies: native_worker_dependencies(tools, enabled_skills),
                        db: Arc::new(db.clone()),
                        conversation_id: child.id,
                        turn_id: child_turn.id.clone(),
                        tool_scope: Some((
                            parent.to_string(),
                            parent_task_run_id
                                .as_deref()
                                .map(|id| db.get_agent_task_run(id).map(|run| run.turn_id))
                                .transpose()?,
                        )),
                        usage_owner: parent_task_run_id.clone().zip(subtask_run_id.clone()),
                        next_sort_order: order + 1,
                        history: context_messages,
                        user_parts: vec![ContentPart::Text { text: request_text }],
                        events: tx,
                        cancellation: execution_cancel,
                        steering,
                        steering_readiness,
                        approval,
                        visual_interpreter,
                    })
                    .await;
                let status = match &result {
                    Ok(_) => "success",
                    Err(error) if error.recovery_requirement().is_some() => "interrupted",
                    Err(_) => "error",
                };
                owner.finish(status)?;
                result
            })
        }
    };
    reservation.mark_started();
    let final_result = await_subagent_worker_completion(
        call_label,
        &worker_cancel_token,
        &mut fatal_error_rx,
        run_future,
        run_deadline_ms,
    )
    .await;
    // The executor has returned and dropped its sender. Drain every accepted
    // event before publishing the terminal result; a slow durable write must
    // not cut off the last tool result or answer snapshot.
    let capture = match event_task.await {
        Ok(capture) => capture,
        Err(error) => {
            warn!("Subagent event collector failed for {call_label}: {error}");
            EventCapture::default()
        }
    };
    // Reservations plan concurrency; they are not evidence of billed usage.
    // A local protocol rejection or failed request may report no usage at all.
    // Charging the reservation here poisoned every subsequent worker admission.
    reservation.settle(&capture.usage_total, estimated_cost_micros);
    // Settlement owns both outcomes. Returning an error here used to discard
    // the accepted answer, usage and tool receipts before the parent saw them.
    Ok((final_result, capture))
}

pub(super) fn settle_subagent_artifact(
    runtime: &DelegationRuntime,
    input: SubagentSettlementInput,
    final_message: Result<Message, CoreError>,
    capture: EventCapture,
    subtask: &mut SubtaskRecorder,
) -> SubagentRunArtifact {
    let error = final_message.as_ref().err();
    let provider = capture
        .runtime_identity
        .as_ref()
        .map(|identity| identity.provider.as_str())
        .unwrap_or(&input.preflight.provider_id);
    let model = capture
        .runtime_identity
        .as_ref()
        .map(|identity| identity.model.as_str())
        .unwrap_or(&input.preflight.effective_model);
    let failure_message = error.map(ToString::to_string).or_else(|| {
        (capture.finish_reason.as_deref() == Some("max_iterations")).then(|| {
            "Explicit tool budget reached. Partial results were preserved; the task is unfinished. Omit max_iterations for normal continuation unless the user requires a cap.".to_string()
        })
    });
    let failure_status = failure_message.as_deref().map(delegated_failure_status);
    let error_message = failure_message.map(|message| format!("{provider} / {model}: {message}"));
    let recovery_required = error.and_then(CoreError::recovery_requirement);
    let result_text = final_message
        .as_ref()
        .map(|message| message.text_content())
        .unwrap_or_else(|_| interrupted_subagent_result(&capture, error_message.as_deref()))
        .trim()
        .to_string();
    let result_text = if result_text.is_empty() {
        error_message
            .as_ref()
            .map(|error| format!("Subagent interrupted: {error}"))
            .unwrap_or_else(|| "(Subagent returned no text.)".to_string())
    } else {
        result_text
    };
    let args = input.args;
    let run = SubagentRunArtifact {
        candidate: input.candidate,
        runtime_identity: capture.runtime_identity,
        recovery_required,
        verification_source: if failure_status.is_none() {
            input.verification_source
        } else {
            None
        },
        name: args.name.clone(),
        id: input.worker_id.unwrap_or_else(|| input.call_label.clone()),
        session_id: input.session_id.clone(),
        resumed_from_task_id: input
            .requested_task_id
            .clone()
            .filter(|_| input.previous_session.is_some()),
        previous_session: input.previous_session,
        status: failure_status.unwrap_or("done").to_string(),
        depends_on: args.stage_handoff.depends_on.clone(),
        predecessor_results: args.stage_handoff.evidence(),
        task: args.task,
        role_id: input.role_profile.map(|profile| profile.id.to_string()),
        role_name: input.role_profile.map(|profile| profile.label.to_string()),
        role: args.role,
        model_policy: args.model_policy,
        effective_model: input.effective_model,
        model_route_fallback: input.model_route_fallback,
        expected_output: args.expected_output,
        acceptance_criteria: args.acceptance_criteria,
        evidence_chunk_ids: args.evidence_chunk_ids,
        evidence_handoff: input.evidence_handoff,
        requested_source_scope: args.source_ids,
        effective_source_scope: input.effective_source_scope,
        requested_allowed_tools: args.allowed_tools,
        allowed_tools: input.effective_allowed_tools,
        allowed_skills: input.applied_skill_refs,
        parallel_group: args.parallel_group,
        deliverable_style: args.deliverable_style,
        return_sections: args.return_sections,
        result: result_text,
        finish_reason: capture.finish_reason,
        usage_total: capture.usage_total,
        tool_events: capture.tool_events,
        thinking: if capture.thinking.is_empty() {
            None
        } else {
            // Preserve the public array contract, but redact complete text at
            // the durable boundary rather than disconnected token fragments.
            Some(vec![capture.thinking.join("")])
        },
        source_scope_applied: input.source_scope_applied,
        is_error: failure_status.is_some(),
        error_message,
        preflight_failure: None,
        preflight: Some(input.preflight),
        context_snapshot: Some(input.context_snapshot_artifact),
        effective_model_budgets: Some(input.effective_model_budgets),
    };
    runtime.save_session_snapshot(SubagentSessionSnapshot {
        route_fingerprint: run
            .context_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.get("routeFingerprint"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string),
        name: run.name.clone(),
        task_id: input.session_id,
        last_run_id: run.id.clone(),
        task: run.task.clone(),
        role_id: run.role_id.clone(),
        role_name: run.role_name.clone(),
        result: resumable_worker_result(
            &run.result,
            &run.status,
            run.error_message.as_deref(),
            run.is_error,
        ),
        finish_reason: run.finish_reason.clone(),
        usage_total: run.usage_total.clone(),
        tool_event_count: run.tool_events.len(),
    });
    let output = serde_json::json!({
        "kind": "subagent_run",
        "summary": truncate_excerpt(&run.result, 1_600),
        "run": &run,
    });
    subtask.finish(
        failure_status.unwrap_or("completed"),
        Some(&output),
        run.error_message.as_deref(),
        Some(format!(
            "Subagent {}: {}",
            failure_status.unwrap_or("completed"),
            run.id
        )),
    );
    run
}
