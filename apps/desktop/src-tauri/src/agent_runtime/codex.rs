//! The official app-server owns inference; Nexa owns effects and durable events.
use super::projection::Projection;
use super::*;
use futures::{stream::FuturesUnordered, StreamExt};
use nexa_core::agent::StreamBlockChannel;
use nexa_core::llm::ToolCallRequest;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, ChildStdin},
};

// Account discovery and inference must use the same subscription provider.
// A user's standalone CLI may default to a local model, in which case even
// account/read reports no ChatGPT account. Override only this child process.
pub(crate) const SUBSCRIPTION_SERVER_ARGS: [&str; 4] =
    ["app-server", "--stdio", "-c", r#"model_provider="openai""#];

const RPC_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_FRAME: usize = 8 * 1024 * 1024;

#[path = "codex_images.rs"]
mod image_generation;
pub(crate) use image_generation::generate_subscription_image;

fn dynamic_tool_catalog(
    definitions: Vec<nexa_core::llm::ToolDefinition>,
) -> Result<(Vec<Value>, HashMap<String, String>), CoreError> {
    let names = definitions
        .iter()
        .map(|tool| tool.name.clone())
        .collect::<HashSet<_>>();
    let mut aliases = HashMap::new();
    let mut catalog = Vec::new();
    for tool in definitions {
        // app-server reserves its own MCP namespace. Keep Nexa's authoritative
        // name in the dispatcher and alias only at this protocol boundary.
        let name = if tool.name == "mcp" || tool.name.starts_with("mcp__") {
            let alias = format!(
                "nexa_mcp_{}",
                &blake3::hash(tool.name.as_bytes()).to_hex()[..24]
            );
            if names.contains(&alias) {
                return Err(protocol_error(
                    "Codex tool alias conflicts with a registered tool",
                ));
            }
            alias
        } else {
            tool.name.clone()
        };
        if aliases.insert(name.clone(), tool.name.clone()).is_some() {
            return Err(protocol_error(
                "Codex tool catalog contains duplicate names",
            ));
        }
        catalog.push(json!({"type":"function","name":name,"description":format!("{}\nNexa tool: {}",tool.description,tool.name),"inputSchema":tool.parameters,"deferLoading":false}));
    }
    Ok((catalog, aliases))
}

const WORKSPACE_NAMESPACE: &str = "nexa";

fn is_workspace_tool(name: &str) -> bool {
    matches!(
        name,
        "list_dir"
            | "glob_files"
            | "search_files"
            | "read_file"
            | "read_files"
            | "create_file"
            | "edit_file"
            | "run_shell"
            | "computer_use"
    )
}

fn callback_name<'a>(
    params: &Value,
    aliases: &'a HashMap<String, String>,
    grouped: bool,
) -> Result<&'a str, CoreError> {
    let tool = params["tool"]
        .as_str()
        .ok_or_else(|| protocol_error("Codex tool call is missing its name"))?;
    let expected_namespace = (grouped && is_workspace_tool(tool)).then_some(WORKSPACE_NAMESPACE);
    if params["namespace"] != json!(expected_namespace) {
        return Err(protocol_error(
            "Codex requested a tool outside its registered namespace",
        ));
    }
    aliases
        .get(tool)
        .map(String::as_str)
        .ok_or_else(|| protocol_error("Codex requested an unregistered dynamic tool"))
}

// Build the wire catalog and invocation guide from the same filtered schema
// list. Code-mode models call a namespace member as tools.<namespace>__<name>.
fn workspace_catalog(tools: &[Value], grouped: bool, instructions: &str) -> (Vec<Value>, String) {
    let (workspace, mut others): (Vec<_>, Vec<_>) = tools
        .iter()
        .cloned()
        .partition(|tool| tool["name"].as_str().is_some_and(is_workspace_tool));
    if workspace.is_empty() {
        return (others, instructions.to_owned());
    }
    let prefix = if grouped { "nexa__" } else { "" };
    let names = workspace
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect::<Vec<_>>();
    let direct = if grouped {
        "in the nexa namespace"
    } else {
        "by name"
    };
    let mut guide = format!("{instructions}\n\nFor workspace actions call the registered functions {direct}. When using functions.exec, the available workspace functions on the tools object are {}.",
        names.iter().map(|name| format!("{prefix}{name}")).collect::<Vec<_>>().join(", "));
    if names.contains(&"list_dir") {
        guide.push_str(&format!(" For a first directory inspection in code mode, set path to the authorized directory and use text(await tools.{prefix}list_dir({{path}}))."));
    }
    let mut catalog = if grouped {
        vec![json!({"type":"namespace","name":WORKSPACE_NAMESPACE,
            "description":"Nexa host tools for the current workspace. Use these functions to inspect files and perform the available actions under Nexa permissions.",
            "tools":workspace})]
    } else {
        workspace
    };
    catalog.append(&mut others);
    (catalog, guide)
}

/// One reader owns stdout. A bounded mailbox prevents output from exhausting
/// memory while a tool is awaiting approval; it never blocks clock responses.
struct Wire {
    child: Child,
    stdin: ChildStdin,
    messages: mpsc::Receiver<Result<Value, CoreError>>,
    reader: tokio::task::JoinHandle<()>,
    queued: VecDeque<Value>,
    next_id: u64,
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.reader.abort();
        let _ = self.child.start_kill();
    }
}

impl Wire {
    async fn start() -> Result<Self, CoreError> {
        Self::start_for_images(false).await
    }

    async fn start_for_images(images: bool) -> Result<Self, CoreError> {
        Self::launch(images, None).await
    }

    async fn launch(
        images: bool,
        advisor_cwd: Option<&std::path::Path>,
    ) -> Result<Self, CoreError> {
        let binary = tokio::task::spawn_blocking(
            crate::commands::subscription_accounts::resolve_codex_binary,
        )
        .await
        .map_err(protocol_error)?
        .map_err(protocol_error)?;
        let mut command = tokio::process::Command::new(binary.program);
        if let Some(cwd) = advisor_cwd {
            command.current_dir(cwd);
        }
        command
            .args(SUBSCRIPTION_SERVER_ARGS)
            .arg("--strict-config");
        for (key, value) in static_config() {
            let value = if advisor_cwd.is_some() && key == "features.code_mode_host" {
                json!(false)
            } else if images && key == "features.image_generation" {
                json!(true)
            } else {
                value
            };
            command.arg("-c").arg(format!("{key}={value}"));
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x08000000);
        let mut child = command.spawn().map_err(protocol_error)?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| protocol_error("missing Codex stdin"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| protocol_error("missing Codex stdout"))?;
        let (tx, messages) = mpsc::channel(8);
        let reader = tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            let mut frame = Vec::new();
            loop {
                // fill_buf/consume bounds even a malformed unterminated frame.
                let chunk = match reader.fill_buf().await {
                    Ok(chunk) if chunk.is_empty() => break,
                    Ok(chunk) => chunk,
                    Err(error) => {
                        let _ = tx
                            .send(Err(CoreError::StreamIncomplete(error.to_string())))
                            .await;
                        break;
                    }
                };
                let length = chunk
                    .iter()
                    .position(|byte| *byte == b'\n')
                    .map(|index| index + 1)
                    .unwrap_or(chunk.len());
                let limit = if images { 48 * 1024 * 1024 } else { MAX_FRAME };
                if frame.len() + length > limit {
                    let _ = tx
                        .send(Err(protocol_error("Codex protocol frame too large")))
                        .await;
                    break;
                }
                let complete = chunk[length - 1] == b'\n';
                frame.extend_from_slice(&chunk[..length]);
                reader.consume(length);
                if complete {
                    if frame.iter().any(|byte| !byte.is_ascii_whitespace()) {
                        let parsed = serde_json::from_slice(&frame)
                            .map_err(|_| protocol_error("invalid Codex protocol JSON"));
                        let invalid = parsed.is_err();
                        if tx.send(parsed).await.is_err() || invalid {
                            break;
                        }
                    }
                    frame.clear();
                }
            }
        });
        let mut wire = Self {
            child,
            stdin,
            messages,
            reader,
            queued: VecDeque::new(),
            next_id: 1,
        };
        wire.request("initialize", json!({"clientInfo":{"name":"nexa-desktop","title":"Nexa","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}})).await?;
        wire.write(json!({"method":"initialized"})).await?;
        Ok(wire)
    }

    async fn write(&mut self, message: Value) -> Result<(), CoreError> {
        let mut bytes = serde_json::to_vec(&message).map_err(protocol_error)?;
        bytes.push(b'\n');
        write_runtime_message(&mut self.stdin, &bytes, RPC_TIMEOUT, "Codex").await
    }

    async fn send(&mut self, method: &str, params: Value) -> Result<u64, CoreError> {
        let id = self.next_id;
        self.next_id += 1;
        self.write(json!({"id":id,"method":method,"params":params}))
            .await?;
        Ok(id)
    }

    /// Bootstrap only. During inference the event pump handles responses and
    /// server requests concurrently with tool futures instead of blocking here.
    async fn request(&mut self, method: &str, params: Value) -> Result<Value, CoreError> {
        rpc_result(self.request_frame(method, params).await?, method)
    }

    async fn request_frame(&mut self, method: &str, params: Value) -> Result<Value, CoreError> {
        let id = self.send(method, params).await?;
        tokio::time::timeout(RPC_TIMEOUT, async {
            loop {
                let message = self.messages.recv().await.ok_or_else(|| {
                    CoreError::StreamIncomplete("Codex exited during startup".into())
                })??;
                if message.get("method").is_none() && message["id"].as_u64() == Some(id) {
                    return Ok(message);
                } else {
                    if self.queued.len() >= 1024 {
                        return Err(protocol_error("Codex startup event budget exceeded"));
                    }
                    self.queued.push_back(message);
                }
            }
        })
        .await
        .map_err(|_| CoreError::StreamIncomplete(format!("Codex {method} timed out")))?
    }

    async fn reject(&mut self, message: &Value) -> Result<(), CoreError> {
        let result = match message["method"].as_str().unwrap_or_default() {
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                Some(json!({"decision":"decline"}))
            }
            "item/permissions/requestApproval" => Some(json!({"permissions":{},"scope":"turn"})),
            "mcpServer/elicitation/request" => {
                Some(json!({"action":"decline","content":null,"_meta":null}))
            }
            _ => None,
        };
        self.write(match result { Some(result) => json!({"id":message["id"],"result":result}), None => json!({"id":message["id"],"error":{"code":-32601,"message":"Use the provided Nexa tools; this native request is unavailable"}}) }).await
    }

    async fn receive(&mut self) -> Result<Value, CoreError> {
        if let Some(message) = self.queued.pop_front() {
            return Ok(message);
        }
        self.messages.recv().await.ok_or_else(|| {
            CoreError::StreamIncomplete("Codex process exited before turn completion".into())
        })?
    }
}

fn rpc_result(message: Value, method: &str) -> Result<Value, CoreError> {
    if let Some(failure) = message.get("error") {
        // Config responses can contain credentials; never echo raw RPC values.
        return Err(super::runtime_failure(
            &format!(
                "Codex {method} failed ({})",
                failure["code"]
                    .as_i64()
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "invalid".into())
            ),
            failure["message"].as_str().unwrap_or("Request failed"),
            failure
                .pointer("/data/codexErrorInfo")
                .or_else(|| failure.pointer("/data/codex_error_info")),
        ));
    }
    message
        .get("result")
        .cloned()
        .ok_or_else(|| protocol_error(format!("Codex {method} returned no result")))
}

fn static_config() -> serde_json::Map<String, Value> {
    let mut config = serde_json::Map::new();
    config.insert("web_search".into(), json!("disabled"));
    // Native executors stay read-only below. Their stock permissions prompt
    // incorrectly describes host-owned edit_file callbacks as read-only too.
    // Nexa supplies the actual host-tool workspace/approval policy instead.
    config.insert("include_permissions_instructions".into(), json!(false));
    // Some models require the code-mode wrapper to call any tool, including
    // client-owned dynamic tools. Keep its host available; native effect tools
    // remain disabled and Nexa still authorizes every dynamic callback.
    config.insert("features.code_mode_host".into(), json!(true));
    for key in [
        "tools.update_plan.enabled",
        "tools.experimental_request_user_input.enabled",
        "agents.enabled",
        "orchestrator.mcp.enabled",
        "orchestrator.skills.enabled",
        "skills.include_instructions",
        "skills.bundled.enabled",
    ] {
        config.insert(key.into(), json!(false));
    }
    for feature in [
        "multi_agent_v2",
        "shell_tool",
        "view_image",
        "apps",
        "plugins",
        "hooks",
        "browser_use",
        "computer_use",
        "in_app_local_automation",
        "image_generation",
        "sleep_tool",
        "goals",
        "memories",
        "skill_search",
        "code_mode",
        "code_mode_only",
        "deferred_executor",
        "token_budget",
    ] {
        config.insert(format!("features.{feature}"), json!(false));
    }
    config
}

fn disable_ambient(
    config: &Value,
    skills: &Value,
    cwd: &str,
) -> Result<serde_json::Map<String, Value>, CoreError> {
    let servers = config
        .pointer("/config/mcp_servers")
        .and_then(Value::as_object)
        .ok_or_else(|| protocol_error("cannot inventory Codex MCP configuration"))?;
    let entries = skills["data"]
        .as_array()
        .ok_or_else(|| protocol_error("cannot inventory Codex skills"))?;
    if entries.len() != 1 || entries[0]["cwd"].as_str() != Some(cwd) {
        return Err(protocol_error(
            "Codex skill inventory did not match the requested workspace",
        ));
    }
    let entry = &entries[0];
    if !entry["errors"].as_array().is_some_and(Vec::is_empty) {
        return Err(protocol_error(
            "Codex reported a skill configuration error; repair it before using this runtime",
        ));
    }
    let skills = entry["skills"]
        .as_array()
        .ok_or_else(|| protocol_error("invalid Codex skill inventory"))?;
    let mut paths = HashSet::new();
    for skill in skills {
        let path = skill["path"]
            .as_str()
            .filter(|path| std::path::Path::new(path).is_absolute())
            .ok_or_else(|| protocol_error("invalid native skill path"))?;
        paths.insert(path.to_string());
    }
    let mut paths = paths.into_iter().collect::<Vec<_>>();
    paths.sort();
    let mut overrides = static_config();
    overrides.insert(
        "mcp_servers".into(),
        Value::Object(
            servers
                .keys()
                .map(|name| (name.clone(), json!({"enabled":false})))
                .collect(),
        ),
    );
    overrides.insert(
        "skills.config".into(),
        json!(paths
            .into_iter()
            .map(|path| json!({"path":path,"enabled":false}))
            .collect::<Vec<_>>()),
    );
    Ok(overrides)
}

/// Both Codex transports consume the same visible model pages. Some runtimes
/// paginate below the requested size, including before the default model.
#[derive(Default)]
pub(crate) struct ModelCatalogPages {
    cursor: Option<String>,
    seen: HashSet<String>,
}

impl ModelCatalogPages {
    pub(crate) const TIMEOUT: Duration = RPC_TIMEOUT;

    pub(crate) fn params(&self) -> Value {
        json!({"limit": 100, "cursor": self.cursor, "includeHidden": false})
    }

    pub(crate) fn entries<'a>(
        &mut self,
        page: &'a Value,
    ) -> Result<impl Iterator<Item = (&'a str, &'a Value)>, &'static str> {
        let rows = page["data"]
            .as_array()
            .ok_or("Invalid Codex model catalog")?;
        self.cursor = match &page["nextCursor"] {
            Value::Null => None,
            Value::String(next) if !next.is_empty() => {
                if !self.seen.insert(next.clone()) {
                    return Err("Codex model catalog repeated its cursor");
                }
                Some(next.clone())
            }
            _ => return Err("Invalid Codex model catalog cursor"),
        };
        Ok(rows
            .iter()
            .filter(|row| row["hidden"] != true)
            .filter_map(|row| {
                let id = row["model"].as_str().filter(|id| !id.is_empty())?;
                Some((id, row))
            }))
    }

    pub(crate) fn has_more(&self) -> bool {
        self.cursor.is_some()
    }
}

async fn model(wire: &mut Wire, selected_id: Option<&str>) -> Result<Value, CoreError> {
    let account = wire
        .request("account/read", json!({"refreshToken":false}))
        .await?;
    if account.pointer("/account/type").and_then(Value::as_str) != Some("chatgpt") {
        return Err(protocol_error(
            "Sign in with a ChatGPT subscription in provider settings first",
        ));
    }
    tokio::time::timeout(ModelCatalogPages::TIMEOUT, async {
        let mut pages = ModelCatalogPages::default();
        loop {
            let page = wire.request("model/list", pages.params()).await?;
            if let Some((_, model)) = pages.entries(&page).map_err(protocol_error)?.find(|(id, row)| {
                selected_id.map_or_else(|| row["isDefault"] == true, |selected| selected == *id)
            }) {
                return Ok(model.clone());
            }
            if !pages.has_more() {
                return Err(protocol_error(match selected_id {
                    Some(_) => "the selected model is unavailable to this ChatGPT account; refresh its model list",
                    None => "The Codex account has no default model; refresh its model catalog",
                }));
            }
        }
    })
    .await
    .map_err(|_| CoreError::StreamIncomplete("Codex model discovery timed out".into()))?
}

fn user_input(text: &str, images: &[(String, String)]) -> Vec<Value> {
    let mut input = Vec::new();
    if !text.trim().is_empty() {
        input.push(json!({"type":"text","text":text,"text_elements":[]}));
    }
    input.extend(
        images
            .iter()
            .map(|(mime, data)| json!({"type":"image","url":format!("data:{mime};base64,{data}")})),
    );
    input
}

fn turn_start_params(
    thread_id: &str,
    input: Vec<Value>,
    effort: Option<&Value>,
    tier: Option<&str>,
) -> Value {
    let mut params = json!({
        "threadId": thread_id, "effort": effort, "environments": [],
        "approvalPolicy": "never",
        "sandboxPolicy": {"type": "readOnly", "networkAccess": false}
    });
    params["input"] = Value::Array(input);
    if let Some(tier) = tier {
        params["serviceTier"] = tier.into();
    }
    params
}

async fn start_thread(
    wire: &mut Wire,
    model_id: &str,
    cwd: &str,
    instructions: &str,
    tools: &[Value],
) -> Result<(String, bool), CoreError> {
    let config = wire
        .request("config/read", json!({"includeLayers":false,"cwd":cwd}))
        .await?;
    let skills = wire
        .request("skills/list", json!({"cwds":[cwd],"forceReload":true}))
        .await?;
    let mut overrides = disable_ambient(&config, &skills, &cwd)?;
    if tools.is_empty() {
        overrides.insert("features.code_mode_host".into(), json!(false));
    }
    drop(config);
    drop(skills);
    let params = |grouped| {
        let (catalog, instructions) = workspace_catalog(tools, grouped, instructions);
        json!({"model":model_id,"modelProvider":"openai","allowProviderModelFallback":false,"cwd":cwd,"config":overrides,"developerInstructions":instructions,"dynamicTools":catalog,"environments":[],"selectedCapabilityRoots":[],"approvalPolicy":"never","sandbox":"read-only","ephemeral":true})
    };
    let mut grouped = tools
        .iter()
        .any(|tool| tool["name"].as_str().is_some_and(is_workspace_tool))
        && !tools.iter().any(|tool| {
            tool["name"]
                .as_str()
                .is_some_and(|name| name == WORKSPACE_NAMESPACE || name.starts_with("nexa__"))
        });
    let mut frame = wire.request_frame("thread/start", params(grouped)).await?;
    // Older app-servers accept only flat dynamic tool specs. Retry just a
    // rejected parameter shape, before any thread or model turn has started.
    if grouped && rejects_namespace_spec(&frame) {
        grouped = false;
        frame = wire.request_frame("thread/start", params(false)).await?;
    }
    let response = rpc_result(frame, "thread/start")?;
    if response["model"].as_str() != Some(model_id)
        || response["modelProvider"] != "openai"
        || response["approvalPolicy"] != "never"
        || response.pointer("/sandbox/type").and_then(Value::as_str) != Some("readOnly")
    {
        return Err(protocol_error(
            "Codex did not accept the requested model and execution policy",
        ));
    }
    let thread_id = response
        .pointer("/thread/id")
        .and_then(Value::as_str)
        .ok_or_else(|| protocol_error("Codex created no thread"))?
        .to_string();
    Ok((thread_id, grouped))
}

fn rejects_namespace_spec(frame: &Value) -> bool {
    let message = frame
        .pointer("/error/message")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match frame.pointer("/error/code").and_then(Value::as_i64) {
        Some(-32602) => true,
        // Some versions deserialize the request enum before method dispatch.
        // At that layer an unknown variant or missing function schema is -32600.
        Some(-32600) => {
            (message.contains("unknown variant") && message.contains("namespace"))
                || (message.contains("missing field") && message.contains("inputSchema"))
        }
        _ => false,
    }
}

// Use the account's published efforts for both the picker and turn validation.
// Codex advertises persistent as an effort, unlike the public Responses API.
pub(crate) fn reasoning_efforts(model: &Value) -> impl Iterator<Item = &str> {
    model["supportedReasoningEfforts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry["reasoningEffort"].as_str())
}

/// Preserve the exact request ID from the account catalog (e.g. Fast as "priority").
pub(crate) fn service_tiers(
    model: &Value,
) -> impl Iterator<Item = (nexa_core::model_catalog::ServiceTier, &str)> {
    use nexa_core::model_catalog::ServiceTier;
    let tiers = model["serviceTiers"]
        .as_array()
        .or_else(|| model["additionalSpeedTiers"].as_array());
    tiers.into_iter().flatten().filter_map(|entry| {
        let id = entry
            .get("id")
            .and_then(Value::as_str)
            .or_else(|| entry.as_str())?;
        let tier = match id {
            "priority" | "fast" => ServiceTier::Fast,
            "ultrafast" => ServiceTier::Ultrafast,
            _ => return None,
        };
        Some((tier, id))
    })
}

pub(super) async fn advise(
    model_id: &str,
    instructions: &str,
    prompt: &str,
    cwd: &std::path::Path,
    effort: Option<&str>,
) -> Result<(String, nexa_core::llm::Usage), CoreError> {
    let mut wire = Wire::launch(false, Some(cwd)).await?;
    model(&mut wire, Some(model_id)).await?;
    let (thread_id, _) = start_thread(
        &mut wire,
        model_id,
        &cwd.to_string_lossy(),
        instructions,
        &[],
    )
    .await?;
    let turn = wire.request("turn/start", json!({"threadId":thread_id, "input":user_input(prompt,&[]),
        "effort":effort,"environments":[],"approvalPolicy":"never","sandboxPolicy":{"type":"readOnly","networkAccess":false}})).await?;
    let turn_id = turn
        .pointer("/turn/id")
        .and_then(Value::as_str)
        .ok_or_else(|| protocol_error("Missing Codex advisor turn"))?;
    let mut answer = String::new();
    let mut usage = nexa_core::llm::Usage::default();
    loop {
        let event = wire.receive().await?;
        let Some(method) = event["method"].as_str() else {
            continue;
        };
        if event.get("id").is_some() {
            wire.reject(&event).await?;
            return Err(protocol_error("Codex advisor attempted a host operation"));
        }
        let params = &event["params"];
        if params["threadId"] != thread_id
            || params["turnId"].as_str().is_some_and(|id| id != turn_id)
        {
            continue;
        }
        match method {
            "thread/tokenUsage/updated" => {
                usage = super::advisor::usage(&params["tokenUsage"]["total"])
            }
            "thread/modelRerouted" | "model/rerouted" => {
                return Err(protocol_error("The Codex advisor changed model"))
            }
            "item/started" | "item/completed"
                if !matches!(
                    params["item"]["type"].as_str(),
                    Some("userMessage" | "agentMessage" | "reasoning" | "contextCompaction")
                ) =>
            {
                return Err(protocol_error("Codex advisor attempted a host operation"));
            }
            "item/completed"
                if params["item"]["type"] == "agentMessage"
                    && params["item"]["phase"] != "commentary" =>
            {
                answer = required_string(&params["item"], "text")?;
            }
            "turn/completed" if params["turn"]["id"] == turn_id => {
                if params["turn"]["status"] != "completed" {
                    return Err(protocol_error("Codex advisor turn was interrupted"));
                }
                return Ok((answer, usage));
            }
            _ => {}
        }
    }
}

pub(super) async fn run(request: AgentRuntimeTurnRequest) -> Result<Message, CoreError> {
    let cancellation = request.cancellation.clone();
    let model_id = request
        .config
        .model
        .clone()
        .ok_or_else(|| protocol_error("select a Codex model first"))?;
    let bootstrap = async {
        let (wire, model) =
            super::connect_with_recovery(&request.events, &cancellation, || async {
                let mut wire = Wire::start().await?;
                let model = model(&mut wire, Some(&model_id)).await?;
                Ok((wire, model))
            })
            .await?;
        let native_vision = model["inputModalities"]
            .as_array()
            .is_some_and(|values| values.iter().any(|value| value == "image"));
        let effort = request
            .config
            .reasoning_effort
            .as_ref()
            .map(serde_json::to_value)
            .transpose()
            .map_err(protocol_error)?;
        if let Some(effort) = &effort {
            if !reasoning_efforts(&model).any(|id| effort.as_str() == Some(id)) {
                return Err(protocol_error(
                    "the selected Codex model does not support this reasoning effort",
                ));
            }
        }
        let tier = request
            .config
            .service_tier
            .map(|selected| {
                service_tiers(&model)
                    .find_map(|(tier, id)| (tier == selected).then_some(id))
                    .ok_or_else(|| {
                        protocol_error(
                            "The selected speed is unavailable for this Codex model and account",
                        )
                    })
            })
            .transpose()?;
        let cwd = match request.dependencies.tools.workspace() {
            Some(workspace) => workspace
                .cwd()
                .ok_or_else(|| {
                    protocol_error("Choose a project workspace folder before starting Codex")
                })?
                .to_string(),
            None => std::env::current_dir()
                .map_err(protocol_error)?
                .to_string_lossy()
                .to_string(),
        };
        let mut turn = request.prepare(native_vision)?;
        let (tools, aliases) = dynamic_tool_catalog(turn.transcript.nexa_tools().definitions())?;
        let mut initial_wire = Some(wire);
        let (mut wire, (thread_id, grouped)) =
            super::connect_with_recovery(&turn.events, &turn.cancellation, || {
                let initial_wire = initial_wire.take();
                let cwd = &cwd;
                let model_id = &model_id;
                let turn = &turn;
                let tools = &tools;
                async move {
                    let mut wire = match initial_wire {
                        Some(wire) => wire,
                        None => Wire::start().await?,
                    };
                    let started =
                        start_thread(&mut wire, model_id, cwd, &turn.system_prompt, tools).await?;
                    Ok((wire, started))
                }
            })
            .await?;
        // turn/start may already launch tool callbacks when its reply is lost.
        // Keep it outside connection replay and use the durable checkpoint.
        let mut early = VecDeque::new();
        turn.steering_readiness.mark_ready();
        let started = async {
            turn.prepare_first_prompt(&mut early, native_vision, |_| false)
                .await?;
            let params = turn_start_params(
                &thread_id,
                user_input(&turn.prompt, &turn.images),
                effort.as_ref(),
                tier,
            );
            let response = wire.request("turn/start", params).await?;
            turn.resume_tool_scope();
            response
                .pointer("/turn/id")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| protocol_error("Codex created no turn"))
        }
        .await;
        let turn_id = match started {
            Ok(id) => id,
            Err(cause) => {
                turn.transcript.nexa_tools().interrupt_delegated_wait();
                turn.preserve_pending_steering(early).await?;
                return Err(cause);
            }
        };
        Ok::<_, CoreError>((
            wire,
            turn,
            thread_id,
            turn_id,
            native_vision,
            aliases,
            grouped,
            effort,
            tier.map(str::to_owned),
        ))
    };
    // Each RPC already has a deadline. A separate total deadline would consume
    // the recovery policy's backoff budget and interrupt its final attempts.
    let (mut wire, mut turn, thread_id, mut turn_id, native_vision, aliases, grouped, effort, tier) = tokio::select! {
        _ = cancellation.cancelled() => return Err(CoreError::Cancelled("Stopped during Codex connection".into())),
        result = bootstrap => result?,
    };
    let mut projection = Projection::for_turn(&turn);
    let mut turn_start_output_tokens = 0;
    let mut turn_usage_observed = false;
    let mut pending = FuturesUnordered::new();
    let mut replies = HashMap::new();
    let mut steering_closed = false;
    let mut completion_repairs = super::CompletionRepairState::default();
    let mut steering_queue: VecDeque<AgentSteeringMessage> = VecDeque::new();
    let mut async_items = nexa_core::runtime_receipts::RuntimeReceipts::new()?;
    let result = async {
        loop {
            if turn.cancellation.is_cancelled() { return Err(CoreError::Cancelled("Stopped by user".into())); }
            if pending.is_empty() {
                projection.flush_async_messages(&turn).await?;
                if !steering_queue.is_empty() {
                    let message = turn.persist_queued_steering(&mut steering_queue, Some(&mut projection)).await?;
                    let images = message.parts.into_iter().filter_map(|part| match part { ContentPart::Image {media_type,data}=>Some((media_type,data)),_=>None }).collect::<Vec<_>>();
                    if turn.cancellation.is_cancelled() { return Err(CoreError::Cancelled("Stopped by user".into())); }
                    let id = wire.send("turn/steer",json!({"threadId":thread_id,"expectedTurnId":turn_id,"input":user_input(&redact_user_text(&message.content,&turn.privacy),&images)})).await?;
                    replies.insert(id,message.content);
                }
            }

            tokio::select! {
                biased;
                _ = turn.cancellation.cancelled() => return Err(CoreError::Cancelled("Stopped by user".into())),
                Some((id, output)) = pending.next(), if !pending.is_empty() => {
                    let output: nexa_core::agent::ExternalToolOutput = output?;
                    let mut content = vec![json!({"type":"inputText","text":output.result.content})];
                    content.extend(output.visual_parts.into_iter().filter_map(|part| match part {
                        ContentPart::Text {text} => Some(json!({"type":"inputText","text":text})),
                        ContentPart::Document {document} => Some(json!({"type":"inputText","text":document.fallback("Codex file protocol unavailable")})),
                        ContentPart::Image {media_type,data} => Some(json!({"type":"inputImage","imageUrl":format!("data:{media_type};base64,{data}")})), _=>None,
                    }));
                    wire.write(json!({"id":id,"result":{"contentItems":content,"success":!output.result.is_error}})).await?;
                }
                // Limit concurrent outstanding acknowledgements, not the
                // number of corrections a long-running session can accept.
                message = turn.steering.recv(), if !steering_closed && replies.len() + steering_queue.len() < 64 => match message {
                    Some(message) => {
                        if turn.can_deliver_steering(&message, native_vision).await? {
                            steering_queue.push_back(message);
                        }
                    }
                    None => steering_closed = true,
                },
                message = wire.receive() => {
                    let message = message?;
                    if let Some(id) = message["id"].as_u64() {
                        if message.get("method").is_none() {
                            if let Some(content) = replies.remove(&id) {
                                rpc_result(message,"turn/steer")?;
                                if replies.is_empty() && steering_queue.is_empty() {
                                    turn.resume_tool_scope();
                                }
                                turn.events.send(AgentEvent::Steering {content}).await.map_err(protocol_error)?;
                            }
                            continue;
                        }
                    }
                    let method = message["method"].as_str().unwrap_or_default();
                    let params = &message["params"];
                    if message.get("id").is_some() {
                        if params["threadId"].as_str() != Some(&thread_id) { wire.reject(&message).await?; return Err(protocol_error("Codex request belongs to another thread")); }
                        match method {
                            "currentTime/read" => {
                                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(protocol_error)?.as_secs();
                                wire.write(json!({"id":message["id"],"result":{"currentTimeAt":now}})).await?;
                            }
                            "item/tool/call" => {
                                if params["turnId"].as_str() != Some(&turn_id) || pending.len() >= 16 { wire.reject(&message).await?; return Err(protocol_error("invalid Codex tool dispatch boundary")); }
                                let name = callback_name(params, &aliases, grouped)?;
                                let call = ToolCallRequest {id:required_string(params,"callId")?,name:name.to_owned(),arguments:params["arguments"].to_string(),thought_signature:None};
                                projection.resume_after_retry(&turn.events).await?;
                                let tools = turn.transcript.nexa_tools().clone(); let id = message["id"].clone();
                                projection.clear_answer();
                                pending.push(async move { (id,tools.execute(call).await) });
                            }
                            _ => { wire.reject(&message).await?; return Err(protocol_error(format!("Codex requested unsupported native capability {method}; use Nexa tools"))); }
                        }
                        continue;
                    }
                    if params["threadId"].as_str().is_some_and(|id| id != thread_id) { continue; }
                    if params["turnId"].as_str().is_some_and(|id| id != turn_id) { continue; }
                    if method == "thread/tokenUsage/updated" {
                        turn_usage_observed |= params.pointer("/tokenUsage/total/outputTokens").and_then(Value::as_u64).is_some();
                    }
                    if project_event(&mut projection,&turn,&mut async_items,method,params).await? {
                        if let (Some(ms), Some(tokens)) = (
                            params.pointer("/turn/durationMs").and_then(Value::as_u64).filter(|_| turn_usage_observed),
                            projection.usage.completion_tokens.checked_sub(turn_start_output_tokens),
                        ) {
                            nexa_core::agent::context::GenerationMetrics::record(&mut projection.generation, tokens, ms, true);
                        }
                        if !pending.is_empty() || !replies.is_empty() { return Err(protocol_error("Codex completed with unacknowledged work")); }
                        let input = if let Some(results) = projection.join_delegates(&mut turn, &mut steering_queue, |_| native_vision).await? {
                            user_input(&results, &[])
                        } else if let Some((guidance, milestones)) = turn.transcript.completion_repair_status(&projection.answer).await? {
                            let guidance = match completion_repairs.next(guidance, milestones) {
                                Ok(guidance) => guidance,
                                Err(error) => return Err(turn.transcript.completion_recovery_error().await.unwrap_or(error)),
                            };
                            projection.defer_answer_for_verification(&turn).await?;
                            user_input(&format!("Nexa host verification remains pending. {guidance}"),&[])
                        } else {
                            // Only unsent input can become a follow-up. Never
                            // replay a turn/steer whose receipt is uncertain.
                            let Some(message) = turn.persist_next_follow_up(&mut steering_queue, &mut projection, |_| native_vision).await? else {
                                return Ok(());
                            };
                            let images = message.parts.into_iter().filter_map(|part| match part {
                                ContentPart::Image {media_type,data}=>Some((media_type,data)), _=>None
                            }).collect::<Vec<_>>();
                            let input = user_input(&redact_user_text(&message.content, &turn.privacy), &images);
                            turn.events.send(AgentEvent::Steering { content:message.content }).await.map_err(protocol_error)?;
                            input
                        };
                        if turn.cancellation.is_cancelled() { return Err(CoreError::Cancelled("Stopped by user".into())); }
                        let response = wire.request("turn/start", turn_start_params(&thread_id, input, effort.as_ref(), tier.as_deref())).await?;
                        if steering_queue.is_empty() {
                            turn.resume_tool_scope();
                        }
                        turn_start_output_tokens = projection.usage.completion_tokens;
                        turn_usage_observed = false;
                        turn_id = response.pointer("/turn/id").and_then(Value::as_str).ok_or_else(|| protocol_error("Codex created no continuation turn"))?.to_string();
                        continue;
                    }
                }
            }
        }
    }.await;
    // Stop accepting tool effects immediately, but allow successful completion
    // hooks to verify the final answer before the turn is torn down.
    turn.steering.close();
    turn.transcript.nexa_tools().cancel_tools();
    let _cancel_on_exit = turn.cancellation.clone().drop_guard();
    if result.is_err() {
        turn.transcript.nexa_tools().interrupt_delegated_wait();
        turn.cancellation.cancel();
    }
    // Poll cancellation through shared dispatch before dropping pending futures.
    let _ = tokio::time::timeout(Duration::from_secs(3), async {
        while pending.next().await.is_some() {}
    })
    .await;
    // Dropping cancelled dispatch futures releases their timeline locks and
    // runs receipt guards before persisting pending user/assistant messages.
    pending.clear();
    if let Err(cause) = &result {
        projection.persist_partial(&turn, cause).await?;
        turn.preserve_pending_steering(steering_queue).await?;
        let _ = tokio::time::timeout(
            Duration::from_secs(1),
            wire.send(
                "turn/interrupt",
                json!({"threadId":thread_id,"turnId":turn_id}),
            ),
        )
        .await;
    }
    let _ = wire.child.start_kill();
    let _ = tokio::time::timeout(Duration::from_secs(1), wire.child.wait()).await;
    match result {
        Ok(()) => projection.finish(&turn).await,
        Err(error) => Err(error),
    }
}

fn required_string(value: &Value, key: &str) -> Result<String, CoreError> {
    value[key]
        .as_str()
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| protocol_error(format!("missing Codex {key}")))
}

async fn project_event(
    projection: &mut Projection,
    turn: &PreparedTurn,
    async_items: &mut nexa_core::runtime_receipts::RuntimeReceipts,
    method: &str,
    params: &Value,
) -> Result<bool, CoreError> {
    let resumed_delta = matches!(
        method,
        "item/agentMessage/delta" | "item/reasoning/summaryTextDelta"
    ) && params["delta"]
        .as_str()
        .is_some_and(|delta| !delta.is_empty());
    let resumed_item = matches!(method, "item/started" | "item/completed")
        && matches!(
            params["item"]["type"].as_str(),
            Some("agentMessage" | "reasoning")
        );
    if resumed_delta || resumed_item {
        projection.resume_after_retry(&turn.events).await?;
    }
    match method {
        "item/started" if params["item"]["type"] == "contextCompaction" => {
            projection
                .compaction(
                    &turn.events,
                    params["item"]["id"].as_str().unwrap_or("codex"),
                    "in_progress",
                )
                .await?;
        }
        "error" if params["willRetry"] == true => {
            projection.retrying = true;
            turn.events
                .send(AgentEvent::ControllerStatus {
                    code: "external_agent_retrying".into(),
                    content: "Codex is retrying a recoverable provider error".into(),
                    tone: None,
                })
                .await
                .map_err(protocol_error)?;
        }
        "warning" => {
            turn.events
                .send(AgentEvent::ControllerStatus {
                    code: "external_agent_warning".into(),
                    content: params["message"]
                        .as_str()
                        .unwrap_or("Codex reported a runtime warning")
                        .chars()
                        .take(4000)
                        .collect(),
                    tone: None,
                })
                .await
                .map_err(protocol_error)?;
        }
        "item/agentMessage/delta" => {
            projection
                .delta(
                    &turn.events,
                    &required_string(params, "itemId")?,
                    StreamBlockChannel::Answer,
                    params["delta"].as_str().unwrap_or_default(),
                )
                .await?
        }
        "item/reasoning/summaryTextDelta" => {
            projection
                .delta(
                    &turn.events,
                    &format!(
                        "reasoning:{}:{}",
                        required_string(params, "itemId")?,
                        params["summaryIndex"]
                    ),
                    StreamBlockChannel::Thinking,
                    params["delta"].as_str().unwrap_or_default(),
                )
                .await?
        }
        "item/completed" => {
            let item = &params["item"];
            if item["type"] == "contextCompaction" {
                projection
                    .compaction(
                        &turn.events,
                        item["id"].as_str().unwrap_or("codex"),
                        "completed",
                    )
                    .await?;
            }
            if item["type"] == "reasoning" {
                projection.finish_reasoning(&required_string(item, "id")?);
            }
            if item["type"] == "agentMessage" {
                let id = required_string(item, "id")?;
                let text = item["text"].as_str().unwrap_or_default();
                if item["delivery"] == "async" {
                    if async_items.get::<bool>(&id)?.is_none() {
                        let mut text = text.to_string();
                        if let Some(questions) = item["questions"].as_array() {
                            for question in questions {
                                text.push_str(&format!(
                                    "\n\n{}",
                                    question["title"].as_str().unwrap_or_default()
                                ));
                                if let Some(options) = question["options"].as_array() {
                                    for option in options {
                                        if let Some(option) = option.as_str() {
                                            text.push_str(&format!("\n- {option}"));
                                        }
                                    }
                                }
                            }
                        }
                        // This durable intermediate message is not a Done event.
                        projection
                            .delta(&turn.events, &id, StreamBlockChannel::Answer, &text)
                            .await?;
                        async_items.insert(&id, "async", &true)?;
                        projection.queue_async_message(id, text);
                    }
                } else if item["phase"] == "commentary" {
                    if async_items.get::<bool>(&id)?.is_none() {
                        projection.complete_block(&turn.events, &id, text).await?;
                        async_items.insert(&id, "commentary", &true)?;
                        // Defer the transcript lock while a tool is active so
                        // clock requests and native notifications keep flowing.
                        projection.queue_async_message(id, text.to_string());
                    }
                    projection.clear_answer();
                } else {
                    projection.complete(&turn.events, &id, text).await?;
                }
            }
        }
        "model/rerouted" => {
            if let Some(model) = params["toModel"].as_str() {
                projection.observe_runtime_model(model);
                projection.publish_usage(&turn.events).await?;
            }
        }
        "thread/tokenUsage/updated" => {
            let usage = &params["tokenUsage"]["total"];
            projection.usage_reported |= usage["totalTokens"].as_u64().is_some()
                || usage["inputTokens"].as_u64().is_some()
                || usage["outputTokens"].as_u64().is_some();
            let tokens = |key: &str| usage[key].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32;
            projection.usage.prompt_tokens = tokens("inputTokens");
            projection.last_prompt_tokens = params["tokenUsage"]["last"]["inputTokens"]
                .as_u64()
                .unwrap_or(0)
                .min(u32::MAX as u64) as u32;
            projection.usage.completion_tokens = tokens("outputTokens");
            projection.usage.total_tokens = tokens("totalTokens");
            projection.usage.cache_read_tokens = usage["cachedInputTokens"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok());
            projection.usage.thinking_tokens = usage["reasoningOutputTokens"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok());
            let capacity = params["tokenUsage"]["modelContextWindow"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok());
            let used = params["tokenUsage"]["last"]["totalTokens"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(projection.last_prompt_tokens);
            projection
                .context_snapshot(&turn.events, used, capacity, vec![])
                .await?;
        }
        "turn/completed" => match params["turn"]["status"].as_str() {
            Some("completed") => return Ok(true),
            Some("interrupted") => {
                return Err(CoreError::Cancelled("Codex turn interrupted".into()))
            }
            _ => {
                return Err(super::runtime_failure(
                    "Codex turn failed",
                    params["turn"]["error"]["message"]
                        .as_str()
                        .unwrap_or("Codex turn failed"),
                    params["turn"]["error"].get("codexErrorInfo"),
                ))
            }
        },
        "error" if params["willRetry"] != true => {
            return Err(super::runtime_failure(
                "Codex runtime failed",
                params["error"]["message"]
                    .as_str()
                    .unwrap_or("Codex runtime failed"),
                params["error"].get("codexErrorInfo"),
            ))
        }
        _ => {}
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn codex_model_pages_follow_opaque_cursors_and_filter_hidden_entries() {
        let mut pages = ModelCatalogPages::default();
        for i in 0..24 {
            let next = format!("cursor-{i}");
            let page = json!({"data":[{"model":"hidden","hidden":true}],"nextCursor":next});
            assert_eq!(pages.entries(&page).unwrap().count(), 0);
            assert!(pages.has_more());
            assert_eq!(pages.params()["cursor"], next);
        }
        let page = json!({"data":[{"model":"later-default","isDefault":true}],"nextCursor":null});
        assert_eq!(
            pages.entries(&page).unwrap().next().unwrap().0,
            "later-default"
        );
        assert!(!pages.has_more());
        let duplicate = json!({"data":[],"nextCursor":"cursor-3"});
        assert!(pages.entries(&duplicate).is_err());
    }

    #[test]
    fn account_catalog_preserves_codex_effort_and_speed_ids() {
        use nexa_core::model_catalog::ServiceTier;
        let astra = json!({
            "model":"gpt-6.3-astra",
            "supportedReasoningEfforts":[{"reasoningEffort":"medium"},{"reasoningEffort":"persistent"}],
            "serviceTiers":[{"id":"priority","name":"Fast"}],
            "additionalSpeedTiers":["fast"]
        });
        let provider = nexa_core::provider_registry::provider_type_for_parts("openai_codex", None);
        let selected =
            nexa_core::llm::ReasoningEffort::from_provider_wire(provider, None, "persistent");
        let effort = serde_json::to_value(selected.unwrap()).unwrap();
        assert_eq!(effort, "persistent");
        assert!(reasoning_efforts(&astra).any(|id| effort.as_str() == Some(id)));
        assert_eq!(
            service_tiers(&astra).collect::<Vec<_>>(),
            vec![(ServiceTier::Fast, "priority")]
        );
        assert_eq!(
            service_tiers(
                &json!({"serviceTiers":[{"id":"default"},{"id":"priority"},{"id":"ultrafast"}]})
            )
            .collect::<Vec<_>>(),
            vec![
                (ServiceTier::Fast, "priority"),
                (ServiceTier::Ultrafast, "ultrafast")
            ]
        );
        assert_eq!(
            service_tiers(&json!({"additionalSpeedTiers":["fast"]})).collect::<Vec<_>>(),
            vec![(ServiceTier::Fast, "fast")]
        );
        assert_eq!(
            service_tiers(&json!({"serviceTiers":[],"additionalSpeedTiers":["fast"]})).count(),
            0
        );
    }
    #[test]
    fn attachment_only_input_omits_empty_text() {
        let images = vec![("image/png".into(), "fixture".into())];
        for text in ["", " \n"] {
            let input = user_input(text, &images);
            assert_eq!(input.len(), 1);
            assert_eq!(input[0]["type"], "image");
        }
        assert_eq!(user_input("inspect", &images).len(), 2);
    }
    #[test]
    fn startup_rpc_failures_preserve_retry_metadata_without_arbitrary_payloads() {
        let cause = rpc_result(json!({"error":{"code":-32603,"message":"request timed out; token=private-token","data":{"codexErrorInfo":"responseStreamDisconnected","credentials":"private-credentials","config":"private-config"}}}), "config/read").unwrap_err();
        assert!(matches!(cause, CoreError::TransientLlm(_)));
        let detail = cause.to_string();
        assert!(!detail.contains("private-token"));
        assert!(!detail.contains("private-credentials"));
        assert!(!detail.contains("private-config"));
        assert!(matches!(
            rpc_result(
                json!({"error":{"code":-32602,"message":"invalid configuration"}}),
                "thread/start"
            ),
            Err(CoreError::Agent(_))
        ));
    }
    #[tokio::test]
    async fn recoverable_error_clears_on_same_block_progress_without_finishing_compaction() {
        let (request, mut rx, _, _) = super::super::tests::fixture(AgentRuntimeKind::Codex, "test");
        let turn = request.prepare(false).unwrap();
        let mut projection = Projection::for_turn(&turn);
        let mut seen = nexa_core::runtime_receipts::RuntimeReceipts::new().unwrap();
        for (method, params) in [
            (
                "item/agentMessage/delta",
                json!({"itemId":"same", "delta":"Before"}),
            ),
            ("error", json!({"willRetry":true})),
            (
                "item/started",
                json!({"item":{"type":"contextCompaction", "id":"compact"}}),
            ),
            (
                "item/agentMessage/delta",
                json!({"itemId":"same", "delta":"After"}),
            ),
        ] {
            assert!(
                !project_event(&mut projection, &turn, &mut seen, method, &params)
                    .await
                    .unwrap()
            );
        }
        let mut codes = Vec::new();
        let mut output = String::new();
        while let Ok(event) = rx.try_recv() {
            match event {
                AgentEvent::ControllerStatus { code, .. } => codes.push(code),
                AgentEvent::StreamBlockDelta { delta, .. } => output.push_str(&delta),
                _ => {}
            }
        }
        assert_eq!(
            codes,
            [
                "external_agent_retrying",
                "external_agent_compacting",
                "external_agent_active"
            ]
        );
        assert!(!projection.retrying);
        assert_eq!(output, "BeforeAfter");
    }

    #[tokio::test]
    async fn native_model_reroute_replaces_identity_and_invalidates_capacity() {
        let (request, mut rx, _, _) = super::super::tests::fixture(AgentRuntimeKind::Codex, "test");
        let turn = request.prepare(false).unwrap();
        let mut projection = Projection::for_turn(&turn);
        projection
            .context_snapshot(&turn.events, 100, Some(200_000), vec![])
            .await
            .unwrap();
        let mut seen = nexa_core::runtime_receipts::RuntimeReceipts::new().unwrap();
        assert!(!project_event(
            &mut projection,
            &turn,
            &mut seen,
            "model/rerouted",
            &json!({"fromModel":"test", "toModel":"fallback-model"})
        )
        .await
        .unwrap());
        let mut latest = None;
        while let Ok(event) = rx.try_recv() {
            if let AgentEvent::UsageUpdate {
                context_breakdown, ..
            } = event
            {
                latest = context_breakdown;
            }
        }
        let context = latest.unwrap();
        assert_eq!(context.runtime_model.as_deref(), Some("fallback-model"));
        assert_eq!(context.context_window, None);
    }
    #[test]
    fn namespace_negotiation_only_retries_rejected_request_shapes() {
        for (code, message, retry) in [
            (
                -32600,
                "Invalid request: unknown variant `namespace`, expected `function`",
                true,
            ),
            (-32600, "Invalid request: missing field `inputSchema`", true),
            (-32602, "Invalid params", true),
            (-32600, "Unsupported workspace policy", false),
            (-32603, "Internal server error", false),
        ] {
            assert_eq!(
                rejects_namespace_spec(&json!({"error":{"code":code,"message":message}})),
                retry
            );
        }
        assert!(!rejects_namespace_spec(
            &json!({"result":{"thread":{"id":"started"}}})
        ));
    }

    #[test]
    fn workspace_guide_and_dispatch_use_the_filtered_wire_catalog() {
        let definitions =
            ["other", "list_dir", "read_file"].map(|name| nexa_core::llm::ToolDefinition {
                name: name.to_owned(),
                description: String::from("fixture"),
                parameters: json!({"type":"object","properties":{}}),
            });
        let (flat, aliases) = dynamic_tool_catalog(definitions.into()).unwrap();
        for grouped in [true, false] {
            let (catalog, guide) = workspace_catalog(&flat, grouped, "host instructions");
            let names = if grouped {
                assert_eq!(catalog[0]["type"], "namespace");
                assert_eq!(catalog[0]["name"], "nexa");
                catalog[0]["tools"].as_array().unwrap().as_slice()
            } else {
                &catalog[..2]
            };
            assert_eq!(names, &flat[1..]);
            assert_eq!(catalog.last().unwrap(), &flat[0]);
            assert!(guide.contains(if grouped {
                "tools.nexa__list_dir"
            } else {
                "tools.list_dir"
            }));
            assert!(!guide.contains("run_shell"));
            let namespace = grouped.then_some("nexa");
            assert_eq!(
                callback_name(
                    &json!({"namespace":namespace,"tool":"read_file"}),
                    &aliases,
                    grouped
                )
                .unwrap(),
                "read_file"
            );
            assert!(callback_name(
                &json!({"namespace":"other","tool":"read_file"}),
                &aliases,
                grouped
            )
            .is_err());
            assert!(callback_name(
                &json!({"namespace":namespace,"tool":"run_shell"}),
                &aliases,
                grouped
            )
            .is_err());
            assert_eq!(
                callback_name(&json!({"tool":"other"}), &aliases, grouped).unwrap(),
                "other"
            );
        }
        assert_eq!(
            workspace_catalog(&[], true, "no tools"),
            (vec![], "no tools".into())
        );
    }

    #[test]
    fn mcp_dynamic_tools_have_stable_nonreserved_aliases_and_original_dispatch_names() {
        let definition = |name: &str| nexa_core::llm::ToolDefinition {
            name: name.into(),
            description: "Read test evidence".into(),
            parameters: json!({"type":"object","properties":{}}),
        };
        let (catalog, aliases) = dynamic_tool_catalog(vec![
            definition("read_file"),
            definition("mcp__audit__read_test_nonce"),
        ])
        .unwrap();
        let alias = catalog[1]["name"].as_str().unwrap();
        assert!(!alias.starts_with("mcp__"));
        assert!(alias.len() < 64);
        assert_eq!(aliases[alias], "mcp__audit__read_test_nonce");
        assert_eq!(aliases["read_file"], "read_file");
        assert_eq!(catalog[1]["deferLoading"], false);
        let repeated =
            dynamic_tool_catalog(vec![definition("mcp__audit__read_test_nonce")]).unwrap();
        assert_eq!(repeated.0[0]["name"], alias);
        assert!(
            dynamic_tool_catalog(vec![definition("read_file"), definition("read_file")]).is_err()
        );
    }
    struct PauseTool {
        started: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
    }
    #[async_trait::async_trait]
    impl nexa_core::tools::Tool for PauseTool {
        fn name(&self) -> &str {
            "pause_for_projection"
        }
        fn description(&self) -> &str {
            "Hold a test tool boundary"
        }
        fn parameters_schema(&self) -> Value {
            json!({"type":"object","properties":{}})
        }
        async fn execute(
            &self,
            context: nexa_core::tools::ToolExecutionContext<'_>,
        ) -> Result<nexa_core::tools::ToolResult, CoreError> {
            self.started.notify_one();
            self.release.notified().await;
            Ok(nexa_core::tools::ToolResult {
                call_id: context.call_id.to_string(),
                content: "released".into(),
                is_error: false,
                artifacts: None,
            })
        }
    }
    #[tokio::test]
    async fn async_ui_does_not_block_the_protocol_reader_behind_a_tool() {
        let (mut request, _rx, _, _) =
            super::super::tests::fixture(AgentRuntimeKind::Codex, "test");
        let started = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        request.dependencies.tools.register(Box::new(PauseTool {
            started: started.clone(),
            release: release.clone(),
        }));
        let db = request.db.clone();
        let conversation = request.conversation_id.clone();
        let turn = request.prepare(false).unwrap();
        let tools = turn.transcript.nexa_tools().clone();
        let worker = tokio::spawn(async move {
            tools
                .execute(ToolCallRequest {
                    id: "blocked".into(),
                    name: "pause_for_projection".into(),
                    arguments: "{}".into(),
                    thought_signature: None,
                })
                .await
        });
        tokio::time::timeout(Duration::from_secs(2), started.notified())
            .await
            .unwrap();
        let mut projection = Projection::default();
        let mut seen = nexa_core::runtime_receipts::RuntimeReceipts::new().unwrap();
        let params = json!({"item":{"type":"agentMessage","id":"async","delivery":"async","phase":"final_answer","text":"A question while the tool waits","questions":null}});
        let done = tokio::time::timeout(
            Duration::from_millis(200),
            project_event(&mut projection, &turn, &mut seen, "item/completed", &params),
        )
        .await
        .expect("protocol reader must not wait for the tool's timeline lock")
        .unwrap();
        assert!(!done);
        assert!(!worker.is_finished());
        release.notify_one();
        worker.await.unwrap().unwrap();
        projection.flush_async_messages(&turn).await.unwrap();
        assert_eq!(
            db.get_messages(&conversation)
                .unwrap()
                .last()
                .unwrap()
                .content,
            "A question while the tool waits"
        );
    }
    #[tokio::test]
    async fn async_question_is_durable_and_never_becomes_final_answer() {
        let (request, mut rx, _, _) = super::super::tests::fixture(AgentRuntimeKind::Codex, "test");
        let db = request.db.clone();
        let conversation = request.conversation_id.clone();
        let turn = request.prepare(false).unwrap();
        let mut projection = Projection::default();
        let mut seen = nexa_core::runtime_receipts::RuntimeReceipts::new().unwrap();
        let params = json!({"item":{"type":"agentMessage","id":"q1","phase":"final_answer","delivery":"async","text":"Choose a region","questions":[{"title":"Region","options":["Beijing","Singapore"]}]}});
        assert!(
            !project_event(&mut projection, &turn, &mut seen, "item/completed", &params)
                .await
                .unwrap()
        );
        assert!(
            !project_event(&mut projection, &turn, &mut seen, "item/completed", &params)
                .await
                .unwrap()
        );
        assert!(projection.answer.is_empty());
        projection.flush_async_messages(&turn).await.unwrap();
        let history = db.get_messages(&conversation).unwrap();
        assert_eq!(
            history
                .iter()
                .filter(|message| message.role == nexa_core::llm::Role::Assistant)
                .count(),
            1
        );
        assert!(history.last().unwrap().content.contains("Singapore"));
        while let Ok(event) = rx.try_recv() {
            assert!(!matches!(event, AgentEvent::Done { .. }));
        }
    }
    #[tokio::test]
    async fn long_native_progress_and_questions_remain_durable_without_lifetime_caps() {
        let (request, mut rx, _, _) = super::super::tests::fixture(AgentRuntimeKind::Codex, "test");
        let db = request.db.clone();
        let conversation = request.conversation_id.clone();
        let turn = request.prepare(false).unwrap();
        let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
        let mut projection = Projection::default();
        let mut seen = nexa_core::runtime_receipts::RuntimeReceipts::new().unwrap();
        for index in 0..2200 {
            let reasoning_id = format!("reasoning-item-{index}");
            project_event(
                &mut projection,
                &turn,
                &mut seen,
                "item/reasoning/summaryTextDelta",
                &json!({"itemId":reasoning_id,"summaryIndex":0,"delta":"Thinking"}),
            )
            .await
            .unwrap();
            project_event(
                &mut projection,
                &turn,
                &mut seen,
                "item/completed",
                &json!({"item":{"type":"reasoning","id":reasoning_id}}),
            )
            .await
            .unwrap();
            let params = json!({"item":{"type":"agentMessage","id":format!("progress-{index}"),"phase":"commentary","text":format!("Progress {index}")}});
            project_event(&mut projection, &turn, &mut seen, "item/completed", &params)
                .await
                .unwrap();
            projection.flush_async_messages(&turn).await.unwrap();
        }
        for index in 0..300 {
            let params = json!({"item":{"type":"agentMessage","id":format!("question-{index}"),"delivery":"async","text":format!("Question {index}")}});
            project_event(&mut projection, &turn, &mut seen, "item/completed", &params)
                .await
                .unwrap();
            projection.flush_async_messages(&turn).await.unwrap();
        }
        // A repeated old item must stay idempotent after the live block cache retires it.
        let duplicate = json!({"item":{"type":"agentMessage","id":"progress-0","phase":"commentary","text":"Progress 0"}});
        project_event(
            &mut projection,
            &turn,
            &mut seen,
            "item/completed",
            &duplicate,
        )
        .await
        .unwrap();
        projection.flush_async_messages(&turn).await.unwrap();
        assert!(projection.answer.is_empty());
        let history = db.get_messages(&conversation).unwrap();
        assert_eq!(
            history
                .iter()
                .filter(|message| message.role == nexa_core::llm::Role::Assistant)
                .count(),
            2500
        );
        assert_eq!(history.last().unwrap().content, "Question 299");
        drop(turn);
        drain.await.unwrap();
    }

    #[tokio::test]
    #[ignore = "uses the official ChatGPT subscription for one read-only tool inference"]
    async fn native_codex_executes_nexa_tool_and_streams_persisted_answer() {
        let mut wire = Wire::start().await.unwrap();
        let catalog = wire
            .request("model/list", json!({"limit":100,"includeHidden":false}))
            .await
            .unwrap();
        let models = catalog["data"].as_array().unwrap();
        let model = models
            .iter()
            .find(|model| model["isDefault"] == true)
            .unwrap()["model"]
            .as_str()
            .unwrap()
            .to_string();
        drop(wire);
        super::super::tests::run_live(AgentRuntimeKind::Codex, &model).await;
        super::super::tests::run_live_edit(AgentRuntimeKind::Codex, &model).await;
    }
    #[tokio::test]
    #[ignore = "requires the user's official Codex CLI and login; no model inference"]
    async fn native_codex_subscription_preflight() {
        let mut wire = Wire::start().await.unwrap();
        let account = wire
            .request("account/read", json!({"refreshToken":false}))
            .await
            .unwrap();
        assert_eq!(
            account.pointer("/account/type").and_then(Value::as_str),
            Some("chatgpt"),
            "ChatGPT login required"
        );
        let models = wire
            .request("model/list", json!({"limit":100,"includeHidden":false}))
            .await
            .unwrap();
        let model = models["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|model| model["isDefault"] == true)
            .unwrap();
        let folder = tempfile::tempdir().unwrap();
        let cwd = folder.path().to_str().unwrap();
        let db = nexa_core::db::Database::open_memory().unwrap();
        let assembler =
            nexa_core::package_host::PackageRuntimeAssembler::database_builtin(&db).unwrap();
        let registry = assembler
            .assemble_tool_registry(assembler.builtin_tool_registry())
            .unwrap();
        let (tools, _) = dynamic_tool_catalog(registry.tools.definitions()).unwrap();
        let (thread, grouped) = start_thread(
            &mut wire,
            model["model"].as_str().unwrap(),
            cwd,
            "Nexa integration preflight. No model turn will be requested.",
            &tools,
        )
        .await
        .unwrap();
        assert!(!thread.is_empty());
        eprintln!(
            "Registered {} dynamic tools; namespaced workspace: {grouped}",
            tools.len()
        );
    }
    #[test]
    fn ambient_inventory_preserves_literal_server_names_and_rejects_scan_failure() {
        let cwd = std::env::current_dir()
            .unwrap()
            .to_string_lossy()
            .to_string();
        let config =
            json!({"config":{"mcp_servers":{"team.tools":{"env":{"SECRET":"never-copy"}}}}});
        let skills = json!({"data":[{"cwd":cwd,"skills":[],"errors":[]}]});
        let disabled = disable_ambient(&config, &skills, &cwd).unwrap();
        assert_eq!(disabled["features.code_mode_host"], true);
        assert_eq!(disabled["include_permissions_instructions"], false);
        assert_eq!(disabled["features.shell_tool"], false);
        assert_eq!(disabled["features.image_generation"], false);
        assert_eq!(
            disabled["mcp_servers"],
            json!({"team.tools":{"enabled":false}})
        );
        assert!(!serde_json::to_string(&disabled).unwrap().contains("SECRET"));
        let broken = json!({"data":[{"cwd":cwd,"skills":[],"errors":[{"message":"load failed"}]}]});
        assert!(disable_ambient(&config, &broken, &cwd).is_err());
        assert!(disable_ambient(&json!({}), &skills, &cwd).is_err());
    }
}
