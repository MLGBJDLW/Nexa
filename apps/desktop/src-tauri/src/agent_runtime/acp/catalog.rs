use super::{config, error, transport::Wire, Result};
use serde::Serialize;
use serde_json::{json, Value};

pub(super) const DEFAULT_MODEL: &str = "@nexa/agent-default";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ConfigurationUse {
    Discovery,
    Inference,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Model {
    pub id: String,
    pub name: String,
    pub reasoning_efforts: Vec<String>,
}

fn model_catalog(mut models: Vec<Model>, current: Option<&str>, advertised: bool) -> Vec<Model> {
    // Hermes can identify the current model while withholding every account-
    // gated choice. An explicit empty catalog must stay empty in that case.
    // Agents with no selector or model identity still own an implicit default.
    if models.is_empty() && (!advertised || current.is_none()) {
        models.push(Model {
            id: DEFAULT_MODEL.into(),
            name: "Agent default".into(),
            reasoning_efforts: vec![],
        });
    }
    if let Some(index) = current.and_then(|id| models.iter().position(|item| item.id == id)) {
        models[..=index].rotate_right(1);
    }
    models
}

#[derive(Clone)]
pub(super) struct Initialization {
    pub auth_methods: Vec<super::auth::AuthMethod>,
    pub session_options: bool,
    images: bool,
    mcp_capabilities: Value,
    steering: bool,
    append_host_guidance: bool,
    can_close: bool,
    // Only a confirmed selection for this exact connection identity. The
    // next session still has to confirm every value before inference.
    confirmed_initial: Option<Vec<Value>>,
}

/// Only preferences already selected for this profile and turn. No screen,
/// terminal, file, authentication or MCP capabilities are inferred here.
#[derive(Clone, Copy)]
pub(super) struct Setup<'a> {
    pub launch: &'a nexa_core::external_agent::ExternalAgentLaunch,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
}

impl Initialization {
    pub(super) async fn options(
        &self,
        wire: &mut Wire,
        cwd: &str,
    ) -> Result<Option<Vec<config::ConfigOption>>> {
        if !self.session_options
            || !(std::path::Path::new(cwd).is_absolute() || cwd.starts_with('/'))
        {
            return Err(error("ACP session/options requires a negotiated capability and an absolute workspace path"));
        }
        let response = wire
            .request_response("session/options", json!({"cwd":cwd}))
            .await?;
        if response["error"]["code"] == -32000 {
            return Ok(None);
        }
        let snapshot = wire.rpc_result(response, "session/options")?;
        if !snapshot.is_object() || !snapshot["sessionId"].is_null() {
            return Err(error("Invalid ACP session options response"));
        }
        Ok(Some(config::parse(&snapshot)?))
    }
}

pub(super) struct Session {
    pub usage: super::usage::SessionUsage,
    pub id: String,
    pub cwd: String,
    pub terminals: std::sync::Arc<super::terminals::Terminals>,
    pub models: Vec<Model>,
    pub config_options: Vec<config::ConfigOption>,
    pub commands: Vec<String>,
    model_option: Option<String>,
    current_model: Option<String>,
    pub images: bool,
    pub steering: bool,
    pub host_guidance_applied: bool,
    restart: Option<Initialization>,
}

impl Session {
    pub(super) fn current_model(&self) -> Option<&str> {
        self.current_model.as_deref()
    }
    pub(super) fn parse(value: &Value, images: bool) -> Result<Self> {
        let id = value["sessionId"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 1024)
            .ok_or_else(|| error("ACP session/new returned no session id"))?
            .to_string();
        let config_options = config::parse(value)?;
        let mut models = Vec::new();
        let (model_option, current_model) =
            if let Some((id, current, choices)) = config::models(&config_options) {
                models = choices;
                (Some(id), Some(current))
            } else {
                let mut seen = std::collections::HashSet::new();
                for model in value
                    .pointer("/models/availableModels")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let id = model["modelId"]
                        .as_str()
                        .filter(|id| !id.is_empty() && id.len() <= 1024)
                        .ok_or_else(|| error("Invalid ACP model id"))?;
                    if !seen.insert(id) {
                        continue;
                    }
                    models.push(Model {
                        id: id.into(),
                        name: model["name"]
                            .as_str()
                            .unwrap_or(id)
                            .chars()
                            .take(200)
                            .collect(),
                        reasoning_efforts: vec![],
                    });
                }
                (
                    None,
                    value
                        .pointer("/models/currentModelId")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                )
            };
        let advertised = model_option.is_some()
            || value
                .pointer("/models/availableModels")
                .is_some_and(Value::is_array);
        let models = model_catalog(models, current_model.as_deref(), advertised);
        Ok(Self {
            usage: Default::default(),
            id,
            cwd: String::new(),
            steering: false,
            host_guidance_applied: false,
            restart: None,
            terminals: std::sync::Arc::new(super::terminals::Terminals::default()),
            models,
            config_options,
            commands: vec![],
            model_option,
            current_model,
            images,
        })
    }

    #[cfg(test)]
    pub(super) async fn connect(wire: &mut Wire, cwd: &str) -> Result<Self> {
        Self::connect_with_mcp(wire, cwd, &[], None).await
    }

    #[cfg(test)]
    pub(super) async fn connect_with_mcp(
        wire: &mut Wire,
        cwd: &str,
        servers: &[nexa_core::mcp::McpServer],
        authentication_method: Option<&str>,
    ) -> Result<Self> {
        Self::connect_for_turn(wire, cwd, servers, authentication_method, None).await
    }

    pub(super) async fn connect_for_turn(
        wire: &mut Wire,
        cwd: &str,
        servers: &[nexa_core::mcp::McpServer],
        authentication_method: Option<&str>,
        setup: Option<Setup<'_>>,
    ) -> Result<Self> {
        let initialized = Self::initialize_with_services(
            wire,
            wire.allows_host_services(),
            ConfigurationUse::Inference,
        )
        .await?;
        Self::create_authenticated(wire, cwd, servers, initialized, authentication_method, setup).await?
            .ok_or_else(|| error("The external agent requires authentication. Open its Settings profile and choose a sign-in method."))
    }

    pub(super) async fn initialize(wire: &mut Wire) -> Result<Initialization> {
        Self::initialize_with_services(wire, false, ConfigurationUse::Discovery).await
    }

    async fn initialize_with_services(
        wire: &mut Wire,
        native_services: bool,
        usage: ConfigurationUse,
    ) -> Result<Initialization> {
        let parameterized_models = wire.parameterized_models;
        let initialized = wire.request("initialize", json!({
            "protocolVersion":1,
            "clientInfo":{"name":"nexa","version":env!("CARGO_PKG_VERSION")},
            "clientCapabilities":{"_meta":{"parameterizedModelPicker":parameterized_models},"fs":{"readTextFile":native_services,"writeTextFile":native_services},"terminal":native_services,"auth":{"terminal":wire.allows_host_services()},"session":{"compaction":{},"notices":{}}}
        })).await?;
        if initialized["protocolVersion"] != 1 {
            return Err(error(
                "This agent did not negotiate ACP version 1. Disable experimental ACP v2 in its launch environment or use a compatible ACP adapter.",
            ));
        }
        let images = initialized
            .pointer("/agentCapabilities/promptCapabilities/image")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(Initialization {
            auth_methods: super::auth::methods(&initialized)?,
            session_options: initialized
                .pointer("/agentCapabilities/sessionCapabilities/options")
                .is_some_and(Value::is_object),
            can_close: usage == ConfigurationUse::Inference
                && initialized
                    .pointer("/agentCapabilities/sessionCapabilities/close")
                    .is_some_and(Value::is_object),
            confirmed_initial: None,
            images,
            append_host_guidance: usage == ConfigurationUse::Inference
                && initialized
                    .pointer("/agentCapabilities/sessionCapabilities/systemPrompt")
                    .is_some_and(Value::is_object),
            steering: initialized
                .pointer("/_meta/steering/supported")
                .and_then(Value::as_bool)
                == Some(true),
            mcp_capabilities: initialized["agentCapabilities"]["mcpCapabilities"].clone(),
        })
    }

    pub(super) async fn create_authenticated(
        wire: &mut Wire,
        cwd: &str,
        servers: &[nexa_core::mcp::McpServer],
        initialized: Initialization,
        authentication_method: Option<&str>,
        setup: Option<Setup<'_>>,
    ) -> Result<Option<Self>> {
        let session = Self::create(wire, cwd, servers, initialized.clone(), setup).await?;
        if session.is_some() {
            return Ok(session);
        }
        let Some(method) = authentication_method.and_then(|id| {
            initialized
                .auth_methods
                .iter()
                .find(|method| method.id == id && method.kind == "agent")
        }) else {
            return Ok(None);
        };
        // Only the user's saved choice can authorize authentication on a new
        // connection. Never auto-select a method or run terminal login here.
        match wire
            .request("authenticate", json!({"methodId":method.id}))
            .await
        {
            Ok(_) => {}
            Err(cause @ nexa_core::error::CoreError::Cancelled(_)) => return Err(cause),
            // Revoked credentials, timeout or a failed auth process must not
            // hide the advertised choices. Explicit sign-in starts a new wire
            // and reports its own failure; no other method is tried here.
            Err(_) => return Ok(None),
        }
        let mut initialized = initialized;
        // Authentication may replace the account's available options.
        initialized.confirmed_initial = None;
        Self::create(wire, cwd, servers, initialized, setup).await
    }

    async fn create(
        wire: &mut Wire,
        cwd: &str,
        servers: &[nexa_core::mcp::McpServer],
        mut initialized: Initialization,
        setup: Option<Setup<'_>>,
    ) -> Result<Option<Self>> {
        let initial = if let Some(values) = initialized.confirmed_initial.take() {
            values
        } else if let Some(setup) = setup.filter(|setup| {
            initialized.session_options
                && (setup.model.is_some_and(|model| model != DEFAULT_MODEL)
                    || setup.effort.is_some()
                    || !setup.launch.config_options.is_empty())
        }) {
            let Some(options) = initialized.options(wire, cwd).await? else {
                return Ok(None);
            };
            config::initial_values(&options, setup)
        } else {
            Vec::new()
        };
        let servers = if wire.allows_host_services() {
            super::mcp::project(servers, &initialized.mcp_capabilities)?
        } else {
            super::mcp::project_worker(servers, &initialized.mcp_capabilities)?
        };
        let mut params = json!({"cwd":cwd,"mcpServers":servers});
        if !initial.is_empty() {
            params["configOptions"] = Value::Array(initial.clone());
        }
        if initialized.append_host_guidance {
            params["systemPrompt"] = json!({
                "mode":"append",
                "content":[{"type":"text","text":super::HOST_GUIDANCE}]
            });
        }
        let response = wire.request_response("session/new", params).await?;
        if response["error"]["code"] == -32000 {
            return Ok(None);
        }
        let value = wire.rpc_result(response, "session/new")?;
        let mut session = Self::parse(&value, initialized.images)?;
        session.steering = initialized.steering;
        session.host_guidance_applied = initialized.append_host_guidance;
        session.cwd = cwd.to_string();
        session.sync(wire)?;
        // The protocol permits ignoring stale or unsupported values. Never
        // start a prompt under a different selection, or retry session/new.
        for requested in &initial {
            if !session.config_options.iter().any(|option| {
                requested["configId"] == option.id && requested["value"] == option.current_value
            }) {
                return Err(error("The external agent did not confirm the initial configuration. Refresh the profile and review the selected model and options."));
            }
        }
        if initialized.can_close {
            // Only explicit agent authentication can run here. Do not retain
            // terminal login commands, environment or method descriptions.
            super::auth::retain_reconnect_ids(&mut initialized.auth_methods);
            initialized.confirmed_initial = Some(initial);
            session.restart = Some(initialized);
        }
        Ok(Some(session))
    }

    /// Revoke the turn's bridge before calling this. The answer is already
    /// durable. If the optional close handshake stalls, forfeit reuse and
    /// tear down the process instead of keeping a hung peer in the pool.
    pub(super) async fn retire(&mut self, wire: &mut Wire) -> bool {
        if self.restart.is_none() || !wire.is_alive() {
            return false;
        }
        let close = wire.request_response("session/close", json!({"sessionId":self.id}));
        let Ok(Ok(response)) =
            tokio::time::timeout(std::time::Duration::from_millis(250), close).await
        else {
            return false;
        };
        let closed = match response.get("error") {
            Some(e) => e["code"] == -32002 && response.get("result").is_none(),
            None => response["result"].is_object(),
        };
        if !closed || !wire.take_pending().is_ok_and(|pending| pending.is_empty()) {
            return false;
        }
        self.models = Vec::new();
        self.config_options = Vec::new();
        self.commands = Vec::new();
        self.terminals = Default::default();
        true
    }

    /// A missed, failed, unrelated or late close response only forfeits the
    /// optimization. Never promote an old session to a new capability grant.
    pub(super) fn retired_transport(&mut self, wire: &mut Wire) -> Option<Initialization> {
        if !wire.take_pending().ok()?.is_empty() {
            return None;
        }
        self.restart.take()
    }

    pub(super) async fn select_model(&mut self, wire: &mut Wire, model: &str) -> Result<()> {
        self.sync(wire)?;
        if !self.models.iter().any(|item| item.id == model) {
            return Err(error("The selected external-agent model is no longer available. Refresh the model list and select an available model."));
        }
        if model == DEFAULT_MODEL || self.current_model.as_deref() == Some(model) {
            return Ok(());
        }
        if let Some(option) = self.model_option.clone() {
            self.set_option(wire, &option, model).await?;
        } else {
            wire.request(
                "session/set_model",
                json!({"sessionId":self.id,"modelId":model}),
            )
            .await?;
        }
        self.set_current_model(model);
        Ok(())
    }

    fn set_current_model(&mut self, model: &str) {
        if self.current_model.as_deref() != Some(model) {
            self.current_model = Some(model.to_owned());
            // A legacy model-only update carries no replacement selectors.
            // Keep dependent choices unavailable until the agent supplies them.
            self.config_options
                .retain(|option| !config::model_scoped(option));
            if let Some(option) = self.config_options.iter_mut().find(|o| config::is_model(o)) {
                option.current_value = model.into();
            }
            if let Some(index) = self.models.iter().position(|item| item.id == model) {
                self.models[..=index].rotate_right(1);
            }
        }
    }

    pub(super) async fn set_option(
        &mut self,
        wire: &mut Wire,
        id: &str,
        value: &str,
    ) -> Result<()> {
        let option = self
            .config_options
            .iter()
            .find(|option| option.id == id)
            .ok_or_else(|| {
                error(format!(
                    "Native option '{id}' is unavailable; check the connection again"
                ))
            })?;
        if !option.options.iter().any(|choice| choice.value == value) {
            return Err(error(format!(
                "Native option '{id}' does not support the saved value; refresh its options"
            )));
        }
        if option.current_value == value {
            return Ok(());
        }
        let is_model = config::is_model(option);
        if id == config::LEGACY_MODE {
            wire.request(
                "session/set_mode",
                json!({"sessionId":self.id,"modeId":value}),
            )
            .await?;
            if let Some(option) = self
                .config_options
                .iter_mut()
                .find(|option| option.id == id)
            {
                option.current_value = value.into();
            }
        } else {
            let response = wire
                .request(
                    "session/set_config_option",
                    json!({"sessionId":self.id,"configId":id,"value":value}),
                )
                .await?;
            self.replace_options(&response)?;
            // Non-model values may normalize (Qwen's reasoning "default"
            // becomes the model's effective level). The successful response
            // and complete replacement own that state; model identity is exact.
            if is_model
                && !self
                    .config_options
                    .iter()
                    .any(|option| option.id == id && option.current_value == value)
            {
                return Err(error(
                    "The external agent did not confirm the selected configuration",
                ));
            }
        }
        self.sync(wire)?;
        Ok(())
    }

    fn replace_options(&mut self, value: &Value) -> Result<()> {
        let options = config::parse(value)?;
        if options == self.config_options {
            return Ok(());
        }
        if let Some((id, current, models)) = config::models(&options) {
            self.models = model_catalog(models, Some(&current), true);
            self.model_option = Some(id);
            self.current_model = Some(current);
        } else if self.model_option.take().is_some() {
            self.current_model = None;
            self.models = model_catalog(Vec::new(), None, false);
        }
        self.config_options = options;
        Ok(())
    }

    pub(super) fn update(&mut self, update: &Value) -> Result<bool> {
        match update["sessionUpdate"].as_str() {
            Some("current_model_update") => {
                if let Some(model) = update["currentModelId"]
                    .as_str()
                    .filter(|id| !id.is_empty() && id.len() <= 1024)
                {
                    self.set_current_model(model);
                }
            }
            Some("config_option_update") => self.replace_options(update)?,
            Some("current_mode_update") => {
                if let Some(mode) = update["currentModeId"].as_str() {
                    if let Some(option) = self
                        .config_options
                        .iter_mut()
                        .find(|option| option.id == config::LEGACY_MODE)
                    {
                        option.current_value = mode.into();
                    }
                }
            }
            Some("available_commands_update") => {
                self.commands = update["availableCommands"]
                    .as_array()
                    .ok_or_else(|| error("Invalid ACP command catalog"))?
                    .iter()
                    .take(256)
                    .filter_map(|command| {
                        command["name"]
                            .as_str()
                            .filter(|name| name.len() <= 128)
                            .map(str::to_owned)
                    })
                    .collect();
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub(super) fn sync(&mut self, wire: &mut Wire) -> Result<()> {
        let mut retained = std::collections::VecDeque::new();
        for message in wire.take_pending()? {
            if message["method"] == "session/update"
                && message["params"]["sessionId"] == self.id
                && self.update(&message["params"]["update"])?
            {
                continue;
            }
            retained.push_back(message);
        }
        wire.requeue(retained);
        Ok(())
    }

    pub(super) async fn configure(
        &mut self,
        wire: &mut Wire,
        model: Option<&str>,
        preferences: &std::collections::BTreeMap<String, String>,
        effort: Option<&str>,
        saved_model: Option<&str>,
        purpose: ConfigurationUse,
    ) -> Result<()> {
        self.sync(wire)?;
        let mut remaining = preferences.clone();
        // Provider and mode can replace the entire model catalog (e.g. Goose).
        // Resolve them in advertised order before validating the chat model.
        while let Some(id) = self
            .config_options
            .iter()
            .find(|option| {
                remaining.contains_key(&option.id)
                    && !config::is_model(option)
                    && !config::is_thought(option)
                    && option.category.as_deref() != Some("model_config")
            })
            .map(|option| option.id.clone())
        {
            let value = remaining.remove(&id).expect("selected preference");
            if purpose == ConfigurationUse::Discovery
                && !self.config_options.iter().any(|option| {
                    option.id == id && option.options.iter().any(|choice| choice.value == value)
                })
            {
                continue;
            }
            self.set_option(wire, &id, &value).await?;
        }
        // Discovery must still return alternatives after a saved model retires.
        // Inference keeps its strict identity check and never switches silently.
        let model = model.filter(|selected| {
            purpose == ConfigurationUse::Inference
                || self.models.iter().any(|model| model.id == *selected)
        });
        let reuse_model_options = saved_model.is_none_or(|saved| Some(saved) == model);
        if let Some(model) = model {
            self.select_model(wire, model).await?;
        }
        for (id, value) in remaining {
            if !reuse_model_options {
                continue;
            }
            // Chat reasoning exclusively owns thought options, including
            // Default. Ignore legacy hidden preferences even for opaque IDs.
            // Respect an explicitly different category on a same-named option.
            let thought_preference = self
                .config_options
                .iter()
                .find(|option| option.id == id)
                .map(config::is_thought)
                .unwrap_or_else(|| {
                    matches!(id.as_str(), "reasoning_effort" | "effort" | "thought_level")
                });
            if self.model_option.as_deref() == Some(id.as_str()) || thought_preference {
                continue;
            }
            if purpose == ConfigurationUse::Discovery
                && !self.config_options.iter().any(|option| {
                    option.id == id && option.options.iter().any(|choice| choice.value == value)
                })
            {
                continue;
            }
            self.set_option(wire, &id, &value).await?;
        }
        if let Some(effort) = effort {
            let option = self.config_options.iter().find(|option| config::is_thought(option)).map(|option| option.id.clone())
                .ok_or_else(|| error("The external agent does not advertise reasoning configuration for this model"))?;
            self.set_option(wire, &option, effort).await?;
        }
        if model.is_some_and(|model| {
            model != DEFAULT_MODEL && self.current_model.as_deref() != Some(model)
        }) {
            return Err(error("Native configuration changed the selected model; refresh its options before inference"));
        }
        Ok(())
    }
}

#[test]
fn an_empty_explicit_account_catalog_does_not_expose_an_implicit_model() {
    let mut session = Session::parse(
        &json!({"sessionId":"a","models":{"currentModelId":"openai-codex:gated","availableModels":[]}}),
        false,
    )
    .unwrap();
    assert!(session.models.is_empty());
    session
        .replace_options(&json!({"configOptions":[{"id":"model","type":"select",
        "currentValue":"","options":[]}]}))
        .unwrap();
    assert!(session.models.is_empty());
    session
        .replace_options(&json!({"configOptions":[{"id":"model","type":"select",
            "currentValue":"gated","options":[]}]}))
        .unwrap();
    assert!(session.models.is_empty());
    session
        .replace_options(&json!({"configOptions":[]}))
        .unwrap();
    assert_eq!(session.models[0].id, DEFAULT_MODEL);
    let implicit = Session::parse(
        &json!({"sessionId":"b","models":{"availableModels":[]}}),
        false,
    )
    .unwrap();
    assert_eq!(implicit.models[0].id, DEFAULT_MODEL);
}
