//! Host credentials and subscription discovery; shared core owns cloud choices.
use super::{db_config_to_provider_config, list_subscription_models_cmd, AppState};
pub use nexa_core::model_choices::ModelChoices;
use nexa_core::model_choices::{cloud_model_choices, ModelChoice};
use nexa_core::provider_catalog::ReasoningCapability;
use tauri::{AppHandle, Manager};

#[tauri::command]
pub(crate) async fn worker_route_catalog_cmd(
    app: AppHandle,
) -> Result<Vec<crate::subagent_tool::assignments::WorkerProfile>, String> {
    app.state::<AppState>()
        .db_executor
        .read(|db| crate::subagent_tool::assignments::catalog(db))
        .await
        .map(|r| r.value)
        .map_err(|_| "Worker connections could not be loaded".to_owned())
}

#[tauri::command]
pub(crate) async fn worker_isolation_check_cmd(
    app: AppHandle,
    connection_id: String,
    binding: String,
) -> &'static str {
    #[cfg(not(windows))]
    {
        let _ = (app, connection_id, binding);
        "ok"
    }
    #[cfg(windows)]
    {
        let result = app
            .state::<AppState>()
            .db_executor
            .read(move |db| {
                let config = db.get_agent_config(&connection_id)?;
                let profile =
                    crate::subagent_tool::assignments::WorkerProfile::inspect(db, &config);
                if profile.runtime != "acp" || profile.binding.as_ref() != Some(&binding) {
                    return Ok(None);
                }
                db.external_agent_launch(&connection_id).map(Some)
            })
            .await;
        let Some(profile) = result.ok().and_then(|r| r.value) else {
            return "changed";
        };
        match crate::agent_runtime::acp::check_wsl_worker(&profile).await {
            Ok(true) => "ok",
            Ok(false) => "program",
            Err(_) => "sandbox",
        }
    }
}

pub async fn model_choices(
    app: &AppHandle,
    connection_id: String,
    model: Option<String>,
) -> Result<ModelChoices, String> {
    let id = connection_id.clone();
    let config = app
        .state::<AppState>()
        .db_executor
        .read(move |db| db.get_agent_config(&id))
        .await
        .map_err(|e| e.to_string())?
        .value;
    if crate::agent_runtime::AgentRuntimeKind::from_provider(&config.provider).is_none() {
        return cloud_model_choices(
            connection_id,
            &config.provider,
            model.as_deref().unwrap_or(&config.model),
            db_config_to_provider_config(&config, Some(12)),
        )
        .await
        .map_err(|e| e.to_string());
    }
    let discovered = list_subscription_models_cmd(
        app.state(),
        config.provider.clone(),
        Some(config.id.clone()),
        model,
    )
    .await
    .ok();
    let succeeded = discovered.is_some();
    let acp = nexa_core::external_agent::preset(&config.provider).is_some();
    let choices = ModelChoices {
        connection_id,
        model_scoped_options: acp,
        models: discovered
            .unwrap_or_default()
            .into_iter()
            .map(|model| ModelChoice {
                service_tiers: model.service_tiers,
                id: model.id,
                name: model.name,
                vision: None,
                available: true,
                replacement_model_id: None,
                reasoning: (!model.reasoning_efforts.is_empty()).then_some(ReasoningCapability {
                    mode: Some("optional".into()),
                    disabled_mode: (acp
                        && model.reasoning_efforts.iter().any(|level| level == "none"))
                    .then(|| "effort".into()),
                    effort_levels: model.reasoning_efforts,
                    default_effort: None,
                    default_enabled: None,
                    effort_budget_exclusive: true,
                    thinking_budget: None,
                }),
            })
            .collect(),
        discovery_succeeded: succeeded,
        error: (!succeeded).then_some("discovery_unavailable"),
    };
    // Runtime discovery is account-scoped. Re-inserting a saved ID after a
    // successful read would advertise a hidden or policy-disabled model.
    Ok(if succeeded {
        choices
    } else {
        choices.retain_selected(&config.provider, config.base_url.as_deref(), &config.model)
    })
}

#[tauri::command]
pub async fn model_choices_cmd(
    app: AppHandle,
    connection_id: String,
    model: Option<String>,
) -> Result<ModelChoices, String> {
    model_choices(&app, connection_id, model).await
}
