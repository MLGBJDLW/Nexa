use super::*;
pub(super) fn canonical_tool_name(name: &str) -> &str {
    match name {
        "compare" => "compare_documents",
        "date_search" => "search_by_date",
        other => nexa_core::tools::canonical_tool_name(other),
    }
}
pub(super) fn normalize_allowed_tools(
    allowed_tools: Option<&[String]>,
    available_tool_names: &[String],
) -> Vec<String> {
    match allowed_tools {
        Some(names) => nexa_core::tools::unified_control::expand_allowed_names(
            &names
                .iter()
                .map(|name| canonical_tool_name(name.trim()).to_string())
                .collect::<Vec<_>>(),
            available_tool_names,
        ),
        // Absence is inheritance, not a frozen list of role recommendations.
        // The registry has already been filtered by the parent's execution mode,
        // workspace isolation and workflow scope. Explicit lists still narrow it.
        None => available_tool_names.to_vec(),
    }
}
pub(super) fn is_interactive_surface_tool(name: &str) -> bool {
    use nexa_core::tools::unified_control;
    name == "desktop_automation" || unified_control::model_name(name) == unified_control::TOOL_NAME
}

/// Shared by the parent registry, schema projection and final execution.
pub(super) fn can_delegate(name: &str) -> bool {
    !is_interactive_surface_tool(name)
        && !matches!(
            name,
            "spawn_subagent"
                | "spawn_subagent_batch"
                | "list_subagent_models"
                | "judge_subagent_results"
                | "observe_subagent_batch"
                | "observe_subagent"
                | "wait_subagent"
                | "send_subagent_input"
                | "cancel_subagent"
                | "close_subagent"
        )
}

pub(super) fn worker_isolation(
    args: &SpawnSubagentArgs,
    registry: &ToolRegistry,
    available: &[String],
) -> nexa_core::workspace::worker::WorkerIsolationMode {
    use nexa_core::workspace::worker::WorkerIsolationMode::*;
    if let Some(mode) = args.route.isolation {
        return mode;
    }
    // Never infer process or write authority from prose, a role or the full
    // inherited registry. Only explicit requests select a private workspace.
    let requested_private_tool = args.allowed_tools.as_ref().is_some_and(|names| {
        names.iter().any(|name| {
            available.contains(name)
                && matches!(
                    name.as_str(),
                    "run_shell" | "create_file" | "edit_file" | "office_artifact"
                )
        })
    });
    if !requested_private_tool
        && args.route.required_checks.is_empty()
        && args.route.staged_files.is_empty()
    {
        return Inherit;
    }
    let Some(root) = registry.workspace().and_then(|workspace| workspace.cwd()) else {
        return Inherit;
    };
    if args.route.staged_files.is_empty() && std::path::Path::new(root).join(".git").exists() {
        GitWorktree
    } else {
        ArtifactStaging
    }
}

/// Only explicit task budgets constrain delegated execution. Tool timeouts
/// describe individual tool operations, not the lifetime of a worker.
pub(super) fn resolve_delegation_run_deadline_ms(
    config: &AgentConfig,
    requested_timeout_secs: Option<u32>,
    configured_run_deadline_ms: Option<u64>,
) -> Option<u64> {
    [
        config
            .agent_timeout_secs
            .filter(|value| *value > 0)
            .map(|secs| u64::from(secs) * 1_000),
        requested_timeout_secs.map(|secs| u64::from(secs) * 1_000),
        configured_run_deadline_ms,
    ]
    .into_iter()
    .flatten()
    .min()
}
pub(super) fn delegated_failure_status(error_text: &str) -> &'static str {
    if error_text.contains("timed out")
        || error_text.contains("provider-connect deadline")
        || error_text.contains("first-token deadline")
        || error_text.contains("queue deadline")
    {
        "timed_out"
    } else if error_text.contains("cancelled") {
        "cancelled"
    } else {
        "failed"
    }
}
pub(super) fn estimate_reserved_tokens(
    config: &AgentConfig,
    request_text: &str,
    tools: &ToolRegistry,
    inherited_context_tokens: u32,
    inherited_skill_tokens: u32,
    initial_output_credit: u32,
) -> u32 {
    let model = config.model.as_deref().unwrap_or("gpt-4o-mini");
    estimate_tokens_for_model(model, &config.system_prompt)
        .saturating_add(
            config
                .volatile_system_sections
                .iter()
                .fold(0_u32, |total, section| {
                    total.saturating_add(estimate_tokens_for_model(model, section))
                }),
        )
        .saturating_add(estimate_tokens_for_model(model, request_text))
        .saturating_add(estimate_tool_tokens_for_model(model, &tools.definitions()))
        .saturating_add(inherited_context_tokens)
        .saturating_add(inherited_skill_tokens)
        .saturating_add(initial_output_credit)
}
pub(super) fn resolve_delegated_max_output(
    config: &AgentConfig,
    catalog_limit: Option<u64>,
) -> Option<u32> {
    let requested = u64::from(config.max_tokens?);
    Some(
        requested
            .min(catalog_limit.unwrap_or(u64::MAX))
            .min(u64::from(u32::MAX)) as u32,
    )
}
pub(super) fn apply_delegated_model_limits(
    config: &mut AgentConfig,
    input_context_policy: DelegationLimitPolicy,
    max_output_policy: DelegationLimitPolicy,
    resolved_context: ResolvedContextWindow,
    catalog_output_limit: Option<u64>,
    independent_v2_limits: bool,
) -> ContextWindowAuthority {
    let existing_context_window = config.context_window;
    let context_authority = match input_context_policy {
        DelegationLimitPolicy::Explicit(_) => ContextWindowAuthority::UserOverride,
        DelegationLimitPolicy::Auto
            if !independent_v2_limits && existing_context_window.is_some() =>
        {
            ContextWindowAuthority::UserOverride
        }
        DelegationLimitPolicy::Auto => resolved_context.authority,
    };
    config.context_window = match input_context_policy {
        // An explicit delegated window is authoritative. In particular, never
        // clamp it to an endpoint-agnostic model-name fallback.
        DelegationLimitPolicy::Explicit(limit) => u32::try_from(limit).ok(),
        DelegationLimitPolicy::Auto if independent_v2_limits => resolved_context.capacity_tokens,
        DelegationLimitPolicy::Auto => config.context_window.or(resolved_context.capacity_tokens),
    };
    match max_output_policy {
        DelegationLimitPolicy::Explicit(limit) => {
            config.max_tokens = u32::try_from(limit).ok();
        }
        DelegationLimitPolicy::Auto => {
            // Preserve automatic provenance. The executor resolves model
            // capability and prompt headroom together; copying a catalog cap
            // into this field would masquerade as an explicit override and
            // could reserve the entire context window for output.
            config.max_tokens = None;
        }
    }
    let mut resolved_output = resolve_delegated_max_output(config, catalog_output_limit);
    if let Some(context_window) = config.context_window {
        resolved_output = resolved_output.map(|output| output.min(context_window));
    }
    config.max_tokens = resolved_output;
    context_authority
}
pub(super) fn initial_output_credit(
    role_profile: Option<&SubagentRoleProfile>,
    args: &SpawnSubagentArgs,
    config: &AgentConfig,
) -> u32 {
    let role_credit = match role_profile.map(|profile| profile.id) {
        Some("critic" | "verifier") => 4_096,
        Some("writer") => 16_384,
        Some("researcher" | "planner") => INITIAL_SUBAGENT_OUTPUT_CREDIT,
        _ => INITIAL_SUBAGENT_OUTPUT_CREDIT,
    };
    let explicit_long_form = args.deliverable_style.as_deref().is_some_and(|style| {
        let style = style.to_ascii_lowercase();
        style.contains("long") || style.contains("comprehensive")
    });
    let requested_credit = if explicit_long_form {
        32_768
    } else {
        role_credit
    };
    requested_credit.min(config.max_tokens.unwrap_or(requested_credit))
}
pub(super) fn build_subagent_executor_tools(
    runtime: &DelegationRuntime,
    allowed_tool_names: &[String],
) -> Result<ToolRegistry, CoreError> {
    let delegated: Vec<_> = allowed_tool_names
        .iter()
        .filter(|name| can_delegate(name))
        .cloned()
        .collect();
    Ok(runtime
        .get_tool_registry()?
        .filtered_for_execution(&delegated))
}
