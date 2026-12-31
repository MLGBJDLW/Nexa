//! Explicit conversation routing for executing workers. Advisors are
//! tool-free and use a separate contract. Neither can change the actor.
use super::*;
use crate::agent_runtime::AgentRuntimeKind;
use nexa_core::{
    conversation::AgentConfig as Connection,
    external_agent::{self, ExternalAgentLaunch},
    runtime::{WorkerRoute, WorkerRoutes},
};

/// Local discovery only. Opening the menu cannot start an external agent,
/// sign into a provider, or issue requests to every configured account.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkerProfile {
    pub connection_id: String,
    pub provider: String,
    pub provider_endpoint_id: Option<String>,
    pub runtime: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binding: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub models: Option<Vec<String>>,
}

impl WorkerProfile {
    pub(crate) fn inspect(db: &Database, config: &Connection) -> Self {
        let kind = AgentRuntimeKind::from_provider(&config.provider);
        let mut result = Self {
            connection_id: config.id.clone(),
            provider: config.provider.clone(),
            provider_endpoint_id: config.provider_endpoint_id.clone(),
            runtime: match kind {
                Some(AgentRuntimeKind::Acp(_)) => "acp",
                Some(_) => "subscription",
                None => "api",
            },
            models: None,
            binding: None,
            reason: None,
        };
        if let Err(reason) = result.check(db, config) {
            result.reason = Some(reason);
        }
        result
    }

    // Bind a route to its saved endpoint even when a custom URL has no
    // catalog endpoint ID. Secret rotation is covered by the ACP discovery
    // check. Never project the command, environment or credentials.
    pub(super) fn stamp(
        config: &Connection,
        revision: Option<&str>,
    ) -> Result<String, &'static str> {
        let adapter = external_agent::preset(&config.provider)
            .map(|preset| external_agent::registry::launch_identity(&preset));
        let identity = serde_json::to_vec(&(
            &config.id,
            &config.provider,
            &config.provider_endpoint_id,
            &config.base_url,
            adapter,
            revision,
        ))
        .map_err(|_| "profile")?;
        Ok(blake3::hash(&identity).to_hex().to_string())
    }

    fn check(&mut self, db: &Database, config: &Connection) -> Result<(), &'static str> {
        if external_agent::registry::is_retired(&config.provider) {
            return Err("retired");
        }
        if config.provider == "github_copilot_api"
            && create_provider(crate::desktop_agent_session::desktop_provider_config(
                config,
            ))
            .is_err()
        {
            return Err("copilot");
        }
        let mut revision = None;
        if self.runtime == "acp" {
            let (launch, stamp) = db
                .external_agent_launch_snapshot(&config.id)
                .map_err(|_| "profile")?;
            if !crate::agent_runtime::acp::worker_sandbox_available(&launch) {
                return Err("sandbox");
            }
            let models = db
                .verified_acp_models(&config.provider, &launch)
                .map_err(|_| "profile")?
                .filter(|v| !v.is_empty())
                .ok_or("unchecked")?;
            self.models = Some(models);
            revision = Some(stamp);
        }
        self.binding = Some(Self::stamp(config, revision.as_deref())?);
        Ok(())
    }
}

pub(crate) fn catalog(db: &Database) -> Result<Vec<WorkerProfile>, CoreError> {
    Ok(db
        .list_agent_configs()?
        .iter()
        .map(|c| WorkerProfile::inspect(db, c))
        .collect())
}

fn invalid() -> CoreError {
    CoreError::InvalidInput("Worker connection or model changed. Re-select the worker under Orchestrate → Subagent roles.".into())
}

pub(super) fn validate_target(
    db: &Database,
    config: &Connection,
    launch: Option<&(ExternalAgentLaunch, String)>,
    pin: &WorkerRoute,
) -> Result<(), CoreError> {
    if pin.connection_id != config.id
        || pin.provider != config.provider
        || pin.provider_endpoint_id != config.provider_endpoint_id
        || WorkerProfile::stamp(config, launch.map(|(_, revision)| revision.as_str()))
            .map_err(|_| invalid())?
            != pin.binding
        || external_agent::registry::is_retired(&config.provider)
        || nexa_core::provider_catalog::retired_model_for_endpoint(
            &config.provider,
            config.base_url.as_deref(),
            &pin.model,
        )
        .is_some()
    {
        return Err(invalid());
    }
    if let Some((launch, _)) = launch {
        check_acp(db, &config.provider, launch, &pin.model)?;
    }
    Ok(())
}

pub(super) fn check_acp(
    db: &Database,
    provider: &str,
    launch: &ExternalAgentLaunch,
    model: &str,
) -> Result<(), CoreError> {
    if !crate::agent_runtime::acp::worker_sandbox_available(launch) {
        return Err(CoreError::InvalidInput(
            "ACP workers require an available OS sandbox".into(),
        ));
    }
    let models = db.verified_acp_models(provider, launch)?.ok_or_else(|| {
        CoreError::InvalidInput(
            "Check this ACP profile's connection in Settings before delegation".into(),
        )
    })?;
    if !models.iter().any(|id| id == model) {
        return Err(CoreError::InvalidInput(
            "The selected model was not advertised by this checked ACP profile".into(),
        ));
    }
    Ok(())
}

pub(crate) fn validate_worker_routes(
    db: &Database,
    routes: &WorkerRoutes,
) -> Result<(), CoreError> {
    if !routes.valid() {
        return Err(invalid());
    }
    for (_, pin) in routes.assigned() {
        let config = db
            .get_agent_config(&pin.connection_id)
            .map_err(|_| invalid())?;
        let external = matches!(
            AgentRuntimeKind::from_provider(&config.provider),
            Some(AgentRuntimeKind::Acp(_))
        )
        .then(|| db.external_agent_launch_snapshot(&config.id))
        .transpose()?;
        validate_target(db, &config, external.as_ref(), pin)?;
    }
    Ok(())
}

impl DelegationRuntime {
    /// Only structured roles or an explicit workflow policy can opt into
    /// a specialist route. A free-form title is never a routing instruction.
    pub(super) fn worker_assignment(
        &self,
        args: &SpawnSubagentArgs,
    ) -> Option<(&'static str, &WorkerRoute)> {
        if self.worker_lane == Some(crate::delegation_scheduler::DelegationLane::Judge) {
            return None;
        }
        let routes = self.worker_routes.as_deref()?;
        let specialist = match (args.role_id.as_deref(), args.model_policy.as_ref()) {
            (Some("verifier" | "critic"), _)
            | (None, Some(ModelRoutingClass::IndependentReviewer)) => {
                routes.review.as_ref().map(|route| ("review", route))
            }
            (Some("researcher" | "planner"), _) | (None, Some(ModelRoutingClass::Fast)) => {
                routes.research.as_ref().map(|route| ("research", route))
            }
            _ => None,
        };
        specialist.or_else(|| routes.general.as_ref().map(|route| ("general", route)))
    }
}
