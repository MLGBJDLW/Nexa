//! Authentication is explicit setup work owned by the external runtime. Native
//! terminal methods launch that same adapter; they never call `authenticate`.
use super::{
    catalog::{Initialization, Session},
    error,
    transport::Wire,
    Catalog, Result,
};
use nexa_core::external_agent::{launch::LaunchPlan, preset, ExternalAgentLaunch};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AuthMethod {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub kind: String,
    #[serde(skip)]
    args: Vec<String>,
    #[serde(skip)]
    env: BTreeMap<String, String>,
}

pub(super) fn retain_reconnect_ids(methods: &mut Vec<AuthMethod>) {
    methods.retain(|method| method.kind == "agent");
    for method in methods {
        method.args = Vec::new();
        method.env.clear();
        method.description = None;
        method.name.clear();
    }
}

pub(super) fn methods(initialized: &Value) -> Result<Vec<AuthMethod>> {
    let Some(values) = initialized.get("authMethods").and_then(Value::as_array) else {
        return Ok(vec![]);
    };
    if values.len() > 64 {
        return Err(error("ACP authentication method list is too large"));
    }
    let mut methods = Vec::new();
    for value in values {
        let kind = value["type"].as_str().unwrap_or("agent");
        if !matches!(kind, "agent" | "terminal") {
            continue;
        }
        let id = value["id"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 256 && !id.chars().any(char::is_control))
            .ok_or_else(|| error("Invalid ACP authentication method id"))?;
        let args: Vec<String> = value
            .get("args")
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()
            .map_err(error)?
            .unwrap_or_default();
        let env: BTreeMap<String, String> = value
            .get("env")
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()
            .map_err(error)?
            .unwrap_or_default();
        ExternalAgentLaunch {
            args: Some(args.clone()),
            env: env.clone(),
            ..Default::default()
        }
        .validate()?;
        if args.len() > 128 || env.len() > 128 {
            return Err(error("ACP authentication invocation is too large"));
        }
        if methods.iter().any(|method: &AuthMethod| method.id == id) {
            return Err(error("Duplicate ACP authentication method"));
        }
        methods.push(AuthMethod {
            id: id.into(),
            name: value["name"]
                .as_str()
                .unwrap_or(id)
                .chars()
                .filter(|c| !c.is_control())
                .take(120)
                .collect(),
            description: value["description"]
                .as_str()
                .map(|text| text.chars().filter(|c| !c.is_control()).take(400).collect()),
            kind: kind.into(),
            args,
            env,
        });
    }
    Ok(methods)
}

pub(crate) enum Authentication {
    Connected(Catalog, String),
    Terminal {
        plan: LaunchPlan,
        cwd: String,
        label: String,
        login: nexa_core::external_agent::AcpSignIn,
    },
}

pub(crate) async fn authenticate(
    provider: &str,
    preferences: &ExternalAgentLaunch,
    db: &nexa_core::db::Database,
    model: Option<&str>,
    method_id: &str,
) -> Result<Authentication> {
    let preset = preset(provider).ok_or_else(|| error("Unknown external agent"))?;
    let mut resolved = preferences.resolve(db, None, None)?;
    nexa_core::external_agent::credentials::validate_launch_credentials(&preset, &resolved)?;
    // Prepare the requested mode before spawning the runtime. A stale saved
    // API-key mode must not govern a newly selected Google OAuth flow.
    resolved.authentication_method = Some(method_id.to_owned());
    let mut plan = super::transport::prepare_plan(
        &preset,
        &resolved,
        super::adapter_cache_root(db).as_deref(),
    )
    .await?;
    let mut wire = Wire::spawn(super::transport::command_from_plan(&plan, &resolved)?)?;
    let initialized = Session::initialize(&mut wire).await?;
    let method = initialized
        .auth_methods
        .iter()
        .find(|method| method.id == method_id)
        .ok_or_else(|| {
            error("This sign-in method is no longer offered; check the connection again")
        })?
        .clone();
    if method.kind == "terminal" {
        drop(wire);
        plan.args.extend(method.args);
        for (key, value) in method.env {
            if cfg!(windows) {
                plan.env.retain(|name, _| !name.eq_ignore_ascii_case(&key));
            }
            plan.env.insert(key, value);
        }
        // Share Windows command-shim validation with the protocol transport.
        let _ = super::transport::command_from_plan(&plan, &resolved)?;
        return Ok(Authentication::Terminal {
            plan,
            cwd: resolved.working_directory,
            label: preset.name.clone(),
            login: db.begin_acp_sign_in(provider)?,
        });
    }
    let login = db.begin_acp_sign_in(provider)?;
    wire.request("authenticate", json!({"methodId":method.id}))
        .await?;
    // The RPC changed the CLI identity even if the following discovery
    // fails. A failed initialize or a rejected RPC did not acknowledge it.
    let revision = login.rotate()?;
    // This was an explicit choice. A successful RPC is not yet a session, and
    // discovery must not replay either this method or the old saved method.
    resolved.authentication_method = None;
    let servers = super::mcp::selected(db, &resolved.mcp_server_ids)?;
    catalog(&mut wire, &resolved, model, &servers, initialized)
        .await
        .map(|catalog| Authentication::Connected(catalog, revision))
}

/// Returns None only when a real session is necessary. An authentication
/// challenge or an explicitly empty list never falls through to new sessions.
pub(super) async fn picker_snapshot(
    wire: &mut Wire,
    launch: &ExternalAgentLaunch,
    model: Option<&str>,
    initialized: &Initialization,
) -> Result<Option<Vec<super::catalog::Model>>> {
    if !initialized.session_options {
        return Ok(None);
    }
    let guest_cwd = super::worker::protocol_cwd(launch)?;
    let cwd = guest_cwd.as_str();
    let mut options = initialized.options(wire, cwd).await?;
    if options.is_none() {
        if let Some(method) = launch.authentication_method.as_deref().and_then(|id| {
            initialized
                .auth_methods
                .iter()
                .find(|method| method.kind == "agent" && method.id == id)
        }) {
            wire.request("authenticate", json!({"methodId":method.id}))
                .await?;
            options = initialized.options(wire, cwd).await?;
        }
    }
    let options = options.ok_or_else(|| {
        error("Sign in to this external agent from Settings, then refresh the model list.")
    })?;
    if super::config::needs_session(&options, launch) {
        return Ok(None);
    }
    let (current, mut models) = match super::config::models(&options) {
        Some((_, current, models)) => (current, models),
        // An options snapshot cannot attest to any unlisted model, even
        // when the adapter lets new sessions use an implicit default.
        None => return Ok(Some(vec![])),
    };
    if let Some(thought) = options.iter().find(|o| super::config::is_thought(o)) {
        if let Some(active) = models.iter_mut().find(|m| m.id == current) {
            active.reasoning_efforts = thought.options.iter().map(|o| o.value.clone()).collect();
        }
    }
    // Keep a valid user selection first without assigning another model's
    // reasoning levels or reviving a formerly available model.
    if let Some(index) = model
        .and_then(|id| models.iter().position(|m| m.id == id))
        .or_else(|| models.iter().position(|m| m.id == current))
    {
        models[..=index].rotate_right(1);
    }
    Ok(Some(models))
}

pub(super) async fn catalog(
    wire: &mut Wire,
    launch: &ExternalAgentLaunch,
    model: Option<&str>,
    servers: &[nexa_core::mcp::McpServer],
    initialized: Initialization,
) -> Result<Catalog> {
    let auth_methods = initialized.auth_methods.clone();
    let result = Session::create_authenticated(
        wire,
        &super::worker::protocol_cwd(launch)?,
        servers,
        initialized,
        launch.authentication_method.as_deref(),
        None,
    )
    .await;
    let mut session = match result {
        Ok(Some(session)) => session,
        Ok(None) => {
            return Ok(Catalog {
                models: vec![],
                config_options: vec![],
                commands: vec![],
                auth_methods,
                requires_authentication: true,
                setup_error: None,
            })
        }
        Err(cause @ nexa_core::error::CoreError::Cancelled(_)) => return Err(cause),
        Err(cause) if !auth_methods.is_empty() => {
            return Ok(Catalog {
                models: vec![],
                config_options: vec![],
                commands: vec![],
                auth_methods,
                // A session error is not evidence that authentication caused it.
                // Preserve the diagnostic and explicit native recovery choices.
                requires_authentication: false,
                setup_error: Some(cause.to_string()),
            });
        }
        Err(cause) => return Err(cause),
    };
    session
        .configure(
            wire,
            model,
            &launch.config_options,
            None,
            launch.config_options_model.as_deref(),
            super::catalog::ConfigurationUse::Discovery,
        )
        .await?;
    // Thought controls can accompany either a model selector, legacy models,
    // or a single implicit agent default. Only the active model owns them.
    if let Some(thought) = session
        .config_options
        .iter()
        .find(|o| super::config::is_thought(o))
    {
        let active = session
            .current_model()
            .unwrap_or(super::catalog::DEFAULT_MODEL);
        if let Some(index) = session.models.iter().position(|model| model.id == active) {
            session.models[index].reasoning_efforts = thought
                .options
                .iter()
                .map(|choice| choice.value.clone())
                .collect();
        }
    }
    if auth_methods
        .iter()
        .any(|method| method.id == "cursor_login")
    {
        // Cursor can enumerate per-model controls without switching the active runtime
        // model or starting one discovery process per row in the picker.
        let response = wire
            .request_response("cursor/list_available_models", json!({}))
            .await
            .ok();
        if let Some(models) = response
            .as_ref()
            .and_then(|r| r.pointer("/result/models"))
            .and_then(Value::as_array)
        {
            let by_id: std::collections::HashMap<_, _> = models
                .iter()
                .filter_map(|entry| Some((entry["value"].as_str()?, entry)))
                .collect();
            for model in &mut session.models {
                if let Some(entry) = by_id.get(model.id.as_str()) {
                    if let Some(thought) = super::config::parse(entry)
                        .unwrap_or_default()
                        .into_iter()
                        .find(super::config::is_thought)
                    {
                        model.reasoning_efforts = thought
                            .options
                            .iter()
                            .map(|choice| choice.value.clone())
                            .collect();
                    }
                }
            }
        }
    }
    Ok(Catalog {
        models: session.models,
        config_options: session.config_options,
        commands: session.commands,
        auth_methods: vec![],
        requires_authentication: false,
        setup_error: None,
    })
}
