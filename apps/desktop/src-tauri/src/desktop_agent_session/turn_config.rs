use super::*;

fn stable_instruction(
    id: &'static str,
    source: &'static str,
    reason: &'static str,
    trust: ContextTrustLevel,
    priority: i32,
    text: String,
) -> ContextPackItem {
    ContextPackItem::text(
        id,
        ContextItemRole::Instruction,
        source,
        reason,
        trust,
        priority,
        ContextItemStability::StablePrefix,
        text,
    )
}

fn volatile_instruction(
    id: &'static str,
    source: &'static str,
    reason: &'static str,
    trust: ContextTrustLevel,
    priority: i32,
    text: String,
) -> ContextPackItem {
    ContextPackItem::text(
        id,
        ContextItemRole::Instruction,
        source,
        reason,
        trust,
        priority,
        ContextItemStability::VolatileSuffix,
        text,
    )
}

fn source_context_section(
    id: &'static str,
    source: &'static str,
    reason: &'static str,
    priority: i32,
    text: String,
) -> ContextPackItem {
    ContextPackItem::text(
        id,
        ContextItemRole::SourceScope,
        source,
        reason,
        ContextTrustLevel::UserSelected,
        priority,
        ContextItemStability::VolatileSuffix,
        text,
    )
}

fn evidence_context_section(
    id: &'static str,
    source: &'static str,
    reason: &'static str,
    priority: i32,
    text: String,
) -> ContextPackItem {
    ContextPackItem::text(
        id,
        ContextItemRole::Evidence,
        source,
        reason,
        ContextTrustLevel::RetrievedEvidence,
        priority,
        ContextItemStability::VolatileSuffix,
        text,
    )
}

fn memory_context_section(
    id: &'static str,
    source: &'static str,
    reason: &'static str,
    priority: i32,
    text: String,
) -> ContextPackItem {
    ContextPackItem::text(
        id,
        ContextItemRole::Memory,
        source,
        reason,
        ContextTrustLevel::AgentMemory,
        priority,
        ContextItemStability::VolatileSuffix,
        text,
    )
}

pub async fn build_desktop_agent_turn_config(
    request: DesktopAgentTurnConfigRequest<'_>,
) -> DesktopAgentTurnConfig {
    let DesktopAgentTurnConfigRequest {
        request_kind,
        live_limits,
        source_scope_override,
        db,
        conversation,
        message,
        persona_id,
        explicit_skill_ids,
        db_config,
        app_cfg,
        execution_mode,
        power_mode,
        collaboration_mode,
        moa_preset,
        orchestration_profile,
        custom_orchestration,
    } = request;

    let fast_control = request_kind.is_fast_computer_use();
    let source_scope_ids = if fast_control {
        Vec::new()
    } else {
        source_scope_override
            .map(<[String]>::to_vec)
            .unwrap_or_else(|| {
                db.get_effective_conversation_source_scope(&conversation.id)
                    .unwrap_or_default()
            })
    };
    let mut source_scope_section =
        nexa_core::conversation::build_source_scope_prompt_section(db, &source_scope_ids)
            .unwrap_or_default();
    let workspace = db
        .conversation_workspace(&conversation.id)
        .unwrap_or_else(|error| {
            warn!(
                "Could not resolve project workspace; refusing ambient filesystem scope: {error}"
            );
            Some(nexa_core::workspace::Workspace { roots: vec![] })
        });
    if let Some(workspace) = &workspace {
        source_scope_section.push_str("\n\n");
        source_scope_section.push_str(&workspace.prompt());
    }
    let workspace_rule_section = workspace.as_ref().map(|workspace| {
        if nexa_core::external_agent::preset(&db_config.provider).is_some() {
            "The external ACP runtime owns loading workspace instruction files. Follow its native AGENTS.md or equivalent discovery within the selected workspace; Nexa does not duplicate those files into this prompt.".to_string()
        } else {
            nexa_core::workspace_rules::load(workspace, &[]).prompt()
        }
    }).unwrap_or_default();
    let collection_context_section =
        nexa_core::conversation::build_collection_context_prompt_section(
            conversation.collection_context.as_ref(),
        );
    let memory_section = if app_cfg.personal_memory_reads {
        nexa_core::personalization::build_memory_summary_for_project(
            db,
            conversation.project_id.as_deref(),
            message,
        )
        .unwrap_or_default()
    } else {
        String::new()
    };
    let project_memory_section = if fast_control {
        String::new()
    } else {
        nexa_core::project_memory::build_project_memory_summary_for_query(
            db,
            conversation.project_id.as_deref(),
            Some(message),
        )
        .unwrap_or_default()
    };
    let project_workspace = conversation.project_id.as_deref().and_then(|project_id| {
        db.get_project_workspace_snapshot(project_id, Some(message))
            .ok()
    });
    let project_instruction_section = project_workspace
        .as_ref()
        .map(nexa_core::project_runtime::build_project_instruction_section)
        .unwrap_or_default();
    let project_evidence_section = project_workspace
        .as_ref()
        .map(nexa_core::project_runtime::build_project_evidence_section)
        .unwrap_or_default();
    let narrative_evidence_section = if fast_control {
        String::new()
    } else {
        conversation
            .project_id
            .as_deref()
            .and_then(|project_id| db.build_project_narrative_plan(project_id, message, 8).ok())
            .map(|plan| nexa_core::event_claim_graph::build_narrative_evidence_section(&plan))
            .unwrap_or_default()
    };
    let procedural_memories = if fast_control {
        Vec::new()
    } else {
        nexa_core::evolution::procedural_memories_for_prompt(db, &conversation.id, Some(message))
            .unwrap_or_default()
    };
    let agent_memory_section =
        nexa_core::evolution::render_procedural_memory_summary(&procedural_memories);
    let preference_section = if app_cfg.personal_memory_reads {
        nexa_core::personalization::build_preference_summary_for_query(
            db,
            &source_scope_ids,
            message,
        )
        .unwrap_or_default()
    } else {
        String::new()
    };
    let learned_section = if app_cfg.personal_memory_reads && app_cfg.feedback_learning {
        nexa_core::learning::retrieve_similar_successes(
            db,
            conversation.project_id.as_deref(),
            message,
            3,
        )
        .await
        .map(|hits| nexa_core::learning::build_learned_successes_section(&hits))
        .unwrap_or_default()
    } else {
        String::new()
    };
    let scratchpad_section = if fast_control || app_cfg.context_management_mode.uses_history() {
        // History handoffs must not reinject the old reasoning through notes.
        // The same scratchpad is archived and remains readable on demand.
        String::new()
    } else {
        nexa_core::agent::scratchpad::build_agent_scratchpad_prompt_section(
            db,
            Some(&conversation.id),
        )
    };
    let requested_persona_id = persona_id
        .or(conversation.persona_id.as_deref())
        .unwrap_or("default");
    let persona_profile = match nexa_core::persona::enabled_persona_by_id(db, requested_persona_id)
    {
        Ok(persona) => persona,
        Err(err) => {
            warn!("Failed to load persona '{requested_persona_id}': {err}");
            None
        }
    };
    let effective_persona_id = persona_profile
        .as_ref()
        .map(|persona| persona.id.as_str())
        .unwrap_or("default");
    let persona_update = (conversation.persona_id.as_deref().unwrap_or("default")
        != effective_persona_id)
        .then(|| DesktopPersonaUpdateEffect {
            conversation_id: conversation.id.clone(),
            persona_id: (effective_persona_id != "default")
                .then(|| effective_persona_id.to_string()),
        });
    let persona_default_skill_ids = persona_profile
        .as_ref()
        .map(|persona| persona.default_skill_ids.clone())
        .unwrap_or_default();
    let mut pinned_skill_ids = persona_default_skill_ids;
    for id in explicit_skill_ids {
        let trimmed = id.trim();
        if !trimmed.is_empty() && !pinned_skill_ids.iter().any(|existing| existing == trimmed) {
            pinned_skill_ids.push(trimmed.to_string());
        }
    }
    let persona_section =
        nexa_core::persona::build_persona_prompt_section(persona_profile.as_ref());
    let current_turn_time_section = build_current_turn_time_section();
    let plan_mode_section = if execution_mode.is_plan() {
        nexa_core::agent::read_only_prompt_section(request_kind)
    } else {
        ""
    };
    let context_policy = db
        .load_model_context_policy(
            &db_config.provider,
            db_config.base_url.as_deref(),
            &db_config.model,
        )
        .unwrap_or_else(|error| {
            log::warn!("Unable to load model context policy: {error}");
            None
        });
    let mut effective_config = db_config.clone();
    if let Some(policy) = &context_policy {
        effective_config.context_window = policy.context_window.map(i64::from);
    }
    let db_config = &effective_config;
    let provider_type = provider_type_for_config(db_config);
    let live_limits =
        live_limits.filter(|limits| limits.matches(Some(provider_type), &db_config.model));
    let context_window = db_config
        .context_window
        .and_then(|value| u32::try_from(value).ok());
    let context_window_resolution = live_limits
        .as_ref()
        .and_then(|limits| limits.context_window(context_window))
        .unwrap_or_else(|| resolve_desktop_context_window(db_config));
    let catalog_limits_authoritative =
        nexa_core::provider_catalog::endpoint_model_catalog_limits_are_authoritative(
            &db_config.provider,
            db_config.base_url.as_deref(),
            &db_config.model,
        );
    let configured_reasoning_effort = db_config
        .reasoning_effort
        .as_deref()
        .and_then(|value| {
            ReasoningEffort::from_provider_wire(provider_type, db_config.base_url.as_deref(), value)
        })
        .or_else(|| {
            context_policy.as_ref()?.reasoning_fallback(
                provider_type,
                db_config.base_url.as_deref(),
                &db_config.model,
            )
        });
    let goal_section = if request_kind == nexa_core::agent::AgentRequestKind::MainAgentStep {
        nexa_core::conversation::goal::build_conversation_goal_prompt_section(
            db,
            &conversation.id,
            !execution_mode.is_plan(),
        )
    } else {
        String::new()
    };
    // A durable goal can span turns, but it cannot silently erase a tool-round
    // cap the user explicitly saved for each turn.
    let configured_max_iterations = db_config
        .max_iterations
        .and_then(|value| u32::try_from(value).ok())
        .unwrap_or(u32::MAX);
    let power_policy = resolve_agent_power_policy(AgentPowerPolicyInput {
        mode: power_mode,
        provider_type,
        model: &db_config.model,
        max_iterations: configured_max_iterations,
        reasoning_enabled: db_config.reasoning_enabled,
        thinking_budget: db_config
            .thinking_budget
            .and_then(|value| u32::try_from(value).ok()),
        reasoning_effort: configured_reasoning_effort,
        subagent_max_parallel: match &db_config.delegation_limits_v2 {
            Some(limits) => limits.max_parallel,
            None => db_config
                .subagent_max_parallel
                .and_then(|v| v.try_into().ok()),
        },
        subagent_max_calls_per_turn: match &db_config.delegation_limits_v2 {
            Some(limits) => limits.max_calls_per_turn,
            None => db_config
                .subagent_max_calls_per_turn
                .and_then(|v| v.try_into().ok()),
        },
        subagent_token_budget: match &db_config.delegation_limits_v2 {
            Some(limits) => limits
                .total_actual_tokens_soft_limit
                .map(|v| v.min(u64::from(u32::MAX)) as u32),
            None => db_config
                .subagent_token_budget
                .and_then(|v| v.try_into().ok()),
        },
    });
    let power_mode_section = if !fast_control
        && nexa_core::intelligence::worker_preference(message) == Some(false)
    {
        "The user opted out of worker delegation on this task. Complete the work in the parent with the available tools.".to_string()
    } else {
        power_policy.prompt_section().to_string()
    };
    let orchestration_policy = resolve_orchestration_profile(OrchestrationProfileInput {
        profile: orchestration_profile,
        custom: custom_orchestration.clone(),
        max_iterations: power_policy.max_iterations,
        max_parallel: power_policy.subagent_max_parallel,
        max_calls_per_turn: power_policy.subagent_max_calls_per_turn,
        delegated_token_budget: power_policy.subagent_token_budget,
        verification_reserve_percent: power_policy.verification_reserve_percent,
    });
    let profile_overrides_persisted_delegation =
        orchestration_profile != OrchestrationProfile::Balanced;
    let subagent_max_parallel = if orchestration_profile == OrchestrationProfile::Balanced {
        power_policy.subagent_max_parallel
    } else {
        Some(orchestration_policy.max_parallel)
    };
    let subagent_max_calls_per_turn = if orchestration_profile == OrchestrationProfile::Balanced {
        power_policy.subagent_max_calls_per_turn
    } else {
        orchestration_policy.max_calls_per_turn
    };
    let subagent_token_budget = if orchestration_profile == OrchestrationProfile::Balanced {
        power_policy.subagent_token_budget
    } else {
        orchestration_policy.delegated_token_budget
    };
    let had_saved_v2_limits = db_config.delegation_limits_v2.is_some();
    let delegation_limits_v2 = {
        let mut limits = db_config.delegation_limits_v2.clone().unwrap_or_default();
        if profile_overrides_persisted_delegation || !had_saved_v2_limits {
            limits.max_parallel = subagent_max_parallel;
            limits.max_calls_per_turn = subagent_max_calls_per_turn;
        }
        if !had_saved_v2_limits {
            limits.total_actual_tokens_soft_limit = subagent_token_budget.map(u64::from);
        } else if orchestration_profile == OrchestrationProfile::Custom {
            if let Some(budget) = custom_orchestration
                .as_ref()
                .and_then(|options| options.delegated_token_budget)
            {
                limits.total_actual_tokens_soft_limit = Some(u64::from(budget));
            }
        }
        // Every runtime uses the independent V2 contract. Auto context resolves
        // the selected model's capacity; output uses actual prompt headroom.
        // Aggregate budgets never synthesize a per-worker hard cap.
        Some(limits)
    };
    let orchestration_profile_section = orchestration_policy.prompt_section();
    let collaboration_mode_section = if collaboration_mode.is_moa() {
        format!(
            "## Mixture-of-Agents Collaboration\n\nThe user explicitly selected the `{}` virtual-provider preset for this turn. Private tool-free advisors may inform model calls, but only the aggregator may answer or call tools. Use the selected orchestration quality policy to turn unresolved advisor disagreements into specific checks. Delegate independent work where available with scoped inputs and outputs. Reconcile the actual worker receipts before synthesis. A suggestion never counts as execution or independent verification. Do not recursively enable MoA inside delegated workers.",
            moa_preset.as_str()
        )
    } else {
        String::new()
    };
    let conversation_system_prompt = db
        .get_effective_conversation_system_prompt(conversation)
        .unwrap_or_else(|error| {
            warn!(
                "Failed to resolve conversation instruction provenance for {}: {}",
                conversation.id, error
            );
            if conversation.project_id.is_some() {
                String::new()
            } else {
                conversation.system_prompt.clone()
            }
        });
    let base_system_prompt = if fast_control {
        pinned_skill_ids.clear();
        format!(
            "{}\n\n{}",
            nexa_core::agent::FAST_COMPUTER_USE_PROMPT,
            conversation_system_prompt
        )
    } else {
        build_system_prompt(Some(&conversation_system_prompt), &[])
    };
    let context_budget = context_window_resolution
        .capacity_tokens
        .map(|window| window.saturating_mul(3) / 5);
    let mut context_assembler = ContextAssembler::new("agent_turn", context_budget);
    let context_items = vec![
        stable_instruction(
            "system-instructions",
            "runtime",
            "stable runtime and conversation instructions",
            ContextTrustLevel::System,
            1_000,
            base_system_prompt,
        ),
        volatile_instruction(
            "current-turn-time",
            "runtime.clock",
            "current turn time",
            ContextTrustLevel::System,
            130,
            current_turn_time_section,
        ),
        stable_instruction(
            "project-instructions",
            "project.instructions",
            "live user-maintained project instructions",
            ContextTrustLevel::UserSelected,
            950,
            project_instruction_section,
        ),
        stable_instruction(
            "workspace-file-instructions",
            "workspace.rules",
            "directory-scoped user-owned workspace instructions",
            ContextTrustLevel::UserSelected,
            940,
            workspace_rule_section,
        ),
        volatile_instruction(
            "execution-mode",
            "runtime.execution_mode",
            "selected execution mode",
            ContextTrustLevel::System,
            120,
            plan_mode_section.to_string(),
        ),
        volatile_instruction(
            "power-policy",
            "runtime.power_policy",
            "resolved power policy",
            ContextTrustLevel::System,
            110,
            power_mode_section,
        ),
        volatile_instruction(
            "command-environment",
            "runtime.default_shell",
            "selected command environment",
            ContextTrustLevel::System,
            109,
            nexa_core::shell_environment::agent_guidance(
                &app_cfg.default_shell,
                app_cfg.shell_access_mode.is_restricted(),
            ),
        ),
        volatile_instruction(
            "quality-policy",
            "runtime.orchestration_profile",
            "resolved orchestration quality profile",
            ContextTrustLevel::System,
            108,
            orchestration_profile_section,
        ),
        volatile_instruction(
            "collaboration-policy",
            "runtime.collaboration_mode",
            "selected LLM collaboration policy",
            ContextTrustLevel::System,
            106,
            collaboration_mode_section,
        ),
        volatile_instruction(
            "active-goal",
            "conversation.goal",
            "active user goal",
            ContextTrustLevel::UserSelected,
            100,
            goal_section,
        ),
        volatile_instruction(
            "persona",
            "persona",
            "selected persona",
            ContextTrustLevel::UserSelected,
            90,
            persona_section,
        ),
        source_context_section(
            "collection-context",
            "conversation.collection",
            "selected collection context",
            80,
            collection_context_section,
        ),
        source_context_section(
            "source-scope",
            "conversation.sources",
            "effective source scope",
            70,
            source_scope_section,
        ),
        memory_context_section(
            "user-memory",
            "memory.user",
            "query-relevant user memory",
            60,
            memory_section,
        ),
        memory_context_section(
            "project-memory",
            "memory.project",
            "query-relevant project memory",
            50,
            project_memory_section,
        ),
        evidence_context_section(
            "project-workspace-evidence",
            "project.workspace",
            "query-relevant project episodes and observed events",
            55,
            project_evidence_section,
        ),
        evidence_context_section(
            "event-claim-narrative",
            "knowledge.event_claim_graph",
            "query-classified event and claim narrative with review state",
            54,
            narrative_evidence_section,
        ),
        memory_context_section(
            "procedural-memory",
            "memory.procedural",
            "query-relevant procedural memory",
            40,
            agent_memory_section,
        ),
        memory_context_section(
            "preferences",
            "memory.preferences",
            "query-relevant preferences",
            30,
            preference_section,
        ),
        memory_context_section(
            "learned-successes",
            "memory.learned_successes",
            "similar successful trajectories",
            20,
            learned_section,
        ),
        memory_context_section(
            "scratchpad",
            "memory.scratchpad",
            "conversation scratchpad",
            10,
            scratchpad_section,
        ),
    ];
    for item in context_items {
        if fast_control
            && !matches!(
                item.id.as_str(),
                "system-instructions"
                    | "project-instructions"
                    | "workspace-file-instructions"
                    | "current-turn-time"
                    | "execution-mode"
            )
        {
            continue;
        }
        context_assembler
            .add(item)
            .expect("desktop context contributors use stable unique ids");
    }
    let context_pack = context_assembler.assemble_for_model(&db_config.model);
    let system_prompt = context_pack
        .prompt_sections_for_stability(ContextItemStability::StablePrefix)
        .join("\n\n");
    let volatile_system_sections =
        context_pack.prompt_sections_for_stability(ContextItemStability::VolatileSuffix);

    let executor_config = AgentConfig {
        voice_correction: None,
        fast_instruction_only: false,
        panel_plan: None,
        native_vision: None,
        native_image_policy: None,
        max_iterations: orchestration_policy.max_iterations,
        system_prompt,
        volatile_system_sections,
        procedural_memory_ids: procedural_memories.into_iter().map(|m| m.id).collect(),
        delegated_task: None,
        model: Some(db_config.model.clone()),
        temperature: db_config.temperature.map(|t| t as f32),
        max_tokens: None,
        max_actual_tokens_per_run: None,
        context_window,
        context_window_resolution: Some(context_window_resolution),
        auto_compact_percent: context_policy
            .as_ref()
            .and_then(|policy| policy.auto_compact_percent),
        catalog_limits_authoritative: Some(live_limits.is_some() || catalog_limits_authoritative),
        resolved_catalog_limits: live_limits.or_else(|| {
            nexa_core::llm::model_contract::resolve_configured_model_contract(
                provider_type,
                db_config.base_url.as_deref(),
                &db_config.model,
            )
            .catalog_limits()
        }),
        reasoning_enabled: power_policy.reasoning_enabled,
        thinking_budget: power_policy.thinking_budget,
        service_tier: db_config.service_tier,
        reasoning_effort: power_policy.reasoning_effort,
        provider_type: Some(provider_type),
        native_search_plan: nexa_core::llm::native_search::NativeSearchPlan::resolve_with_engine(
            app_cfg.web_search.execution_mode,
            provider_type,
            db_config.base_url.as_deref(),
            &db_config.model,
            app_cfg.web_search.provider_native_engine,
        ),
        request_kind,
        summarization_model: db_config.summarization_model.clone(),
        summarization_provider_type: db_config
            .summarization_provider
            .as_deref()
            .map(|provider| provider_type_for_parts(provider, None)),
        subagent_max_parallel,
        subagent_max_calls_per_turn,
        subagent_token_budget,
        subagent_verification_reserve_percent: if orchestration_profile
            == OrchestrationProfile::Balanced
        {
            power_policy.verification_reserve_percent
        } else {
            Some(orchestration_policy.verification_reserve_percent)
        },
        delegation_limits_v2,
        // Preserve the saved liveness policy. `0` remains an explicit user
        // choice for unlimited execution; missing or invalid values fall back
        // to the core runtime defaults instead of silently forcing unlimited.
        tool_timeout_secs: db_config
            .tool_timeout_secs
            .and_then(|value| u32::try_from(value).ok()),
        agent_timeout_secs: db_config
            .agent_timeout_secs
            .and_then(|value| u32::try_from(value).ok()),
        dynamic_tool_visibility: app_cfg.dynamic_tool_visibility,
        context_management_mode: app_cfg.context_management_mode,
        trace_enabled: app_cfg.trace_enabled,
        require_tool_confirmation: app_cfg.confirm_destructive,
        shell_access_mode: app_cfg.shell_access_mode,
        tool_approval_mode: app_cfg.tool_approval_mode,
        execution_mode,
        power_mode,
        collaboration_mode,
        moa_preset,
        assigned_workers: Default::default(),
        orchestration_profile,
        custom_orchestration,
    };

    DesktopAgentTurnConfig {
        workspace,
        executor_config,
        context_window_resolution,
        source_scope_ids,
        pinned_skill_ids,
        context_pack,
        effects: DesktopAgentTurnConfigEffects { persona_update },
    }
}

pub fn apply_desktop_agent_turn_config_effects(
    db: &Database,
    effects: &DesktopAgentTurnConfigEffects,
) {
    if let Some(effect) = &effects.persona_update {
        if let Err(error) =
            db.update_conversation_persona(&effect.conversation_id, effect.persona_id.as_deref())
        {
            warn!("Failed to persist the resolved conversation persona: {error}");
        }
    }
}

pub fn build_desktop_agent_session_config(
    input: DesktopAgentSessionConfigInput<'_>,
) -> nexa_core::runtime::AgentSessionConfig {
    let mut config = nexa_core::runtime::AgentSessionConfig {
        session_id: input.conversation_id.to_string(),
        conversation_id: Some(input.conversation_id.to_string()),
        task_run_id: Some(input.task_run_id.to_string()),
        host_surface: nexa_core::runtime::RuntimeHostSurface::Desktop,
        provider: Some(input.db_config.provider.clone()),
        model: Some(input.db_config.model.clone()),
        reasoning_enabled: input.db_config.reasoning_enabled,
        thinking_budget: input
            .db_config
            .thinking_budget
            .and_then(|value| u32::try_from(value).ok()),
        reasoning_effort: input.db_config.reasoning_effort.clone(),
        source_scope: nexa_core::runtime::RuntimeSourceScope {
            source_ids: input.source_scope_ids.to_vec(),
            collection_id: None,
            working_directory: input
                .workspace
                .and_then(|workspace| workspace.cwd().map(str::to_string)),
        },
        approval_mode: input.app_cfg.tool_approval_mode,
        shell_access_mode: input.app_cfg.shell_access_mode,
        execution_mode: input.execution_mode,
        collaboration_mode: input.collaboration_mode,
        moa_preset: input.moa_preset,
        orchestration_profile: input.orchestration_profile,
        custom_orchestration: input.custom_orchestration.clone(),
        trace_enabled: input.app_cfg.trace_enabled,
        skill_context: nexa_core::runtime::RuntimeSkillContext {
            available_skill_ids: input
                .selected_skills
                .iter()
                .map(|skill| skill.id.clone())
                .collect(),
            loaded_skill_ids: input
                .auto_loaded_skills
                .iter()
                .map(|skill| skill.id.clone())
                .collect(),
            trust_state: None,
        },
        package_context: desktop_runtime_package_context(input.db),
        metadata: serde_json::json!({
            "kind": "desktopAgentSessionConfig",
            "agentConfigId": input.db_config.id,
            "agentConfigName": input.db_config.name,
        }),
        ..Default::default()
    };
    config.apply_protocol_defaults();
    config
}

pub fn desktop_runtime_package_context(db: &Database) -> nexa_core::runtime::RuntimePackageContext {
    nexa_core::package_host::database_backed_builtin_runtime_package_context(db)
        .expect("database-backed builtin Package Host snapshot is valid")
}

pub fn filter_desktop_tool_names_by_package_host(
    db: &Database,
    names: Vec<String>,
) -> Result<Vec<String>, String> {
    PackageRuntimeAssembler::database_builtin(db)
        .and_then(|assembler| assembler.visible_tool_names(names))
        .map_err(|error| error.to_string())
}

pub fn runtime_session_config_artifact(
    config: &nexa_core::runtime::AgentSessionConfig,
) -> serde_json::Value {
    serde_json::json!({
        "kind": "agentSessionConfig",
        "version": 1,
        "config": config,
    })
}

pub fn build_desktop_agent_initial_task_artifacts(
    selected_skills: &[Skill],
    runtime_session_config: &nexa_core::runtime::AgentSessionConfig,
    context_pack: &ContextPack,
    execution_mode: AgentExecutionMode,
    executor_config: &AgentConfig,
) -> serde_json::Value {
    let mut artifacts = serde_json::json!({
        "kind": "agentTaskArtifacts",
        "version": 1,
        "selectedSkills": build_selected_skills_artifact(selected_skills),
        "runtimeSession": runtime_session_config_artifact(runtime_session_config),
        "contextPack": context_pack,
    });
    if execution_mode.is_plan() {
        artifacts["executionMode"] = execution_mode_artifact(execution_mode);
    }
    if executor_config.power_mode.is_nexus() {
        artifacts["powerMode"] = power_mode_artifact(executor_config);
    }
    if executor_config.collaboration_mode.is_moa() {
        artifacts["collaborationMode"] = collaboration_mode_artifact(executor_config);
    }
    artifacts["orchestrationProfile"] = orchestration_profile_artifact(executor_config);
    artifacts
}
