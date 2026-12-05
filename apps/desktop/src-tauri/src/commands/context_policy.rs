use super::*;
use nexa_core::context_policy::{policy_snapshot, ModelContextPolicy, ModelContextPolicySnapshot};

pub(super) async fn current_context_policy(
    config: &nexa_core::conversation::AgentConfig,
    snapshot: ModelContextPolicySnapshot,
    mode: nexa_core::context_history::ContextManagementMode,
) -> ModelContextPolicySnapshot {
    let kind = provider_type_for_config(config);
    if kind.is_local_runtime() || kind == ProviderType::Custom {
        if let Ok(provider) = create_provider(db_config_to_provider_config(config, None)) {
            if let Ok(Some(limits)) = provider.model_limits(&config.model, false).await {
                return nexa_core::context_policy::project_policy(
                    config,
                    snapshot.policy,
                    Some(limits),
                )
                .with_mode(mode);
            }
        }
    }
    snapshot.with_mode(mode)
}

#[tauri::command]
pub async fn get_model_context_policy_cmd(
    state: tauri::State<'_, AppState>,
    agent_config_id: String,
    model: String,
) -> Result<ModelContextPolicySnapshot, String> {
    load_context_policy(state, agent_config_id, model, None)
        .await
        .map(|(_, snapshot)| snapshot)
}

async fn load_context_policy(
    state: tauri::State<'_, AppState>,
    agent_config_id: String,
    model: String,
    proposed: Option<ModelContextPolicy>,
) -> Result<(DbAgentConfig, ModelContextPolicySnapshot), String> {
    let (config, snapshot, mode) = state
        .db_executor
        .read(move |db| {
            let mut config = db.get_agent_config(&agent_config_id)?;
            config.model = model;
            let snapshot = match proposed {
                Some(policy) => nexa_core::context_policy::project_policy(&config, policy, None),
                None => policy_snapshot(db, &config)?,
            };
            Ok((
                config,
                snapshot,
                db.load_app_config()?.context_management_mode,
            ))
        })
        .await
        .map(|result| result.value)
        .map_err(|error| error.to_string())?;
    let mut snapshot = current_context_policy(&config, snapshot, mode).await;
    if config.provider == "github_copilot" {
        let models = super::subscription_accounts::list_subscription_models_cmd(
            state,
            config.provider.clone(),
            None,
            None,
        )
        .await?;
        snapshot.context_tiers = models
            .into_iter()
            .find(|model| model.id == snapshot.model)
            .ok_or_else(|| {
                "This model is no longer available to the Copilot account. Refresh models."
                    .to_string()
            })?
            .context_tiers;
    }
    Ok((config, snapshot))
}

#[tauri::command]
pub async fn save_model_context_policy_cmd(
    state: tauri::State<'_, AppState>,
    agent_config_id: String,
    model: String,
    policy: ModelContextPolicy,
) -> Result<ModelContextPolicySnapshot, String> {
    let (config, snapshot) = load_context_policy(
        state.clone(),
        agent_config_id.clone(),
        model,
        Some(policy.clone()),
    )
    .await?;
    if snapshot.managed_by_provider
        && (snapshot.context_tiers.is_empty()
            || policy.context_window.is_some()
            || policy.auto_compact_percent.is_some()
            || !snapshot
                .context_tiers
                .iter()
                .any(|tier| tier.id == policy.context_tier.as_deref().unwrap_or("default")))
    {
        return Err("Select a context tier advertised by this Copilot account; the runtime owns compaction.".into());
    }
    policy
        .validate(snapshot.model_limit)
        .map_err(|error| error.to_string())?;
    state
        .db_executor
        .write(move |db| {
            let current = db.get_agent_config(&agent_config_id)?;
            if current.provider != config.provider
                || current.base_url != config.base_url
                || current.api_key != config.api_key
            {
                return Err(nexa_core::error::CoreError::Conflict(
                    "The model connection changed while saving. Reopen the context settings."
                        .into(),
                ));
            }
            db.save_model_context_policy(
                &config.provider,
                config.base_url.as_deref(),
                &config.model,
                &policy,
            )
        })
        .await
        .map_err(|error| error.to_string())?;
    Ok(snapshot)
}
