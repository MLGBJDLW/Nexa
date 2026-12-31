//! Reverse ACP file/terminal services. Native agents retain tool and permission
//! ownership; filesystem requests share Nexa's path policy and file journal.
use super::{error, terminals::Terminals, Result};
use nexa_core::{
    agent::{AgentEvent, CancellationToken},
    approval::{ApprovalCallback, ApprovalRequest, ApprovalRisk, ToolApprovalMode},
    db::Database,
    tools::{workspace_access::Access, Tool, ToolExecutionContext, ToolRegistry},
    workspace::Workspace,
};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone)]
pub(crate) struct FileContext {
    pub db: Arc<Database>,
    pub conversation: String,
    pub turn: String,
    pub workspace: Option<Workspace>,
    pub source_scope: Vec<String>,
    pub cancellation: CancellationToken,
    pub native_provider: Option<String>,
    pub registry: ToolRegistry,
    pub approval: ApprovalCallback,
    pub approval_mode: ToolApprovalMode,
    pub events: tokio::sync::mpsc::Sender<AgentEvent>,
}
impl FileContext {
    fn context<'a>(&'a self, id: &'a str, args: &'a str) -> ToolExecutionContext<'a> {
        let mut context = ToolExecutionContext::new(id, args, &self.db, &self.source_scope)
            .with_conversation_id(Some(&self.conversation))
            .with_turn_id(Some(&self.turn));
        context.workspace = self.workspace.as_ref();
        context.tool_registry = Some(&self.registry);
        context.cancel_token = Some(&self.cancellation);
        context
    }
    fn path(params: &Value) -> Result<&Path> {
        params["path"]
            .as_str()
            .map(Path::new)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| error("ACP filesystem paths must be absolute"))
    }
    pub(super) fn terminal_cwd(&self, cwd: &str) -> Result<PathBuf> {
        let cwd = Path::new(cwd);
        if !cwd.is_absolute() || !cwd.is_dir() {
            return Err(error(
                "ACP terminal cwd must be an existing absolute directory",
            ));
        }
        // Resolve a non-created child so directories use the same canonical
        // workspace/source policy as file writes, including symlink checks.
        let child = nexa_core::tools::resolve_agent_writable_file_path(
            &self.context("acp-cwd", "{}"),
            &cwd.join(".nexa-acp-cwd"),
        )?;
        child
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| error("Invalid ACP terminal cwd"))
    }
    pub(super) async fn handle(
        mut self,
        id: &str,
        method: &str,
        params: &Value,
        cwd: &str,
        terminals: &Terminals,
    ) -> Result<Value> {
        if self.cancellation.is_cancelled() {
            return Err(error("ACP client request cancelled"));
        }
        let mutation = matches!(method, "fs/write_text_file" | "terminal/create");
        if mutation && self.approval_mode == ToolApprovalMode::DenyAll {
            return Err(error("Host policy denies ACP writes and terminal creation"));
        }
        // ACP reverse services bypass the normal model tool dispatcher.
        // Apply its exact per-turn folder boundary to a request-local copy.
        let target = match method {
            "fs/read_text_file" => Some(("read_file", json!({"path":Self::path(params)?}))),
            "fs/write_text_file" => Some(("create_file", json!({"path":Self::path(params)?}))),
            "terminal/create" => Some((
                "run_shell",
                json!({"cwd":params["cwd"].as_str().unwrap_or(cwd), "program":params["command"], "args":params["args"]}),
            )),
            _ => None,
        };
        if let Some((tool, args)) = target {
            let registry = self.registry.clone().with_workspace(self.workspace.clone());
            if let Some(scoped) = registry
                .with_approved_workspace(
                    tool,
                    &args,
                    Access {
                        db: &self.db,
                        chat: Some(&self.conversation),
                        turn: Some(&self.turn),
                        sources: &self.source_scope,
                        mode: self.approval_mode,
                        approval: Some(&self.approval),
                        events: &self.events,
                        cancel: &self.cancellation,
                    },
                )
                .await?
            {
                self.workspace = scoped.workspace().cloned();
                self.registry = scoped;
            }
            // A folder grant constrains the location. Reverse services also
            // need approval for the actual host effect, even when the peer
            // never requested a native permission.
            if mutation && self.approval_mode == ToolApprovalMode::Ask {
                let mut request = ApprovalRequest::new(
                    uuid::Uuid::new_v4().to_string(),
                    tool,
                    &args,
                    ApprovalRisk::High,
                    if method == "terminal/create" {
                        "External agent requests a host terminal command."
                    } else {
                        "External agent requests a host file write."
                    },
                )
                .with_default_deadline();
                // Do not reuse an unrelated host/file approval for a different
                // provider, command environment, body or target.
                let target = blake3::hash(
                    serde_json::to_string(&(
                        &self.conversation,
                        &self.turn,
                        &self.native_provider,
                        method,
                        params,
                        &args,
                    ))?
                    .as_bytes(),
                )
                .to_string();
                let key =
                    nexa_core::approval::ToolPermissionKey::new(tool, "acp_host_effect", target);
                request.permission_key = key.permission_key();
                request.target_kind = key.target_kind;
                request.target_value = key.target_value;
                self.events
                    .send(AgentEvent::ApprovalRequested {
                        request: request.clone(),
                    })
                    .await
                    .map_err(error)?;
                let decision = tokio::select! {
                    biased;
                    _ = self.cancellation.cancelled() => nexa_core::approval::ApprovalDecision::Deny,
                    answer = (self.approval)(request.clone()) => answer,
                };
                self.events
                    .send(AgentEvent::ApprovalResolved {
                        request_id: request.id,
                        decision,
                    })
                    .await
                    .map_err(error)?;
                if !decision.is_allowed() {
                    return Err(error("Host action declined"));
                }
            }
            if self.cancellation.is_cancelled() {
                return Err(error("ACP client request cancelled"));
            }
        }
        match method {
            "fs/read_text_file" => {
                let requested = Self::path(params)?;
                if !requested.exists() {
                    // Agents read before creating. Resolve the missing target
                    // through policy first, then return ACP's ENOENT category.
                    nexa_core::tools::resolve_agent_writable_file_path(
                        &self.context(id, "{}"),
                        requested,
                    )?;
                    return Err(nexa_core::error::CoreError::NotFound(
                        "Resource not found".into(),
                    ));
                }
                let path = nexa_core::tools::resolve_agent_file_path(
                    &self.context(id, "{}"),
                    Self::path(params)?,
                )?;
                let line = params
                    .get("line")
                    .map(|v| {
                        v.as_u64()
                            .filter(|v| *v > 0)
                            .ok_or_else(|| error("ACP line must be a positive integer"))
                    })
                    .transpose()?
                    .unwrap_or(1);
                let limit = params
                    .get("limit")
                    .map(|v| {
                        v.as_u64()
                            .ok_or_else(|| error("ACP limit must be an integer"))
                    })
                    .transpose()?;
                tokio::task::spawn_blocking(move || {
                    use std::io::{BufRead, Read};
                    let mut reader = std::io::BufReader::new(std::fs::File::open(path)?);
                    for _ in 0..line - 1 {
                        if reader.skip_until(b'\n')? == 0 {
                            return Ok(json!({"content":""}));
                        }
                    }
                    let mut bytes = Vec::new();
                    let mut bounded = reader.take(4 * 1024 * 1024 + 1);
                    for _ in 0..limit.unwrap_or(u64::MAX) {
                        if bounded.read_until(b'\n', &mut bytes)? == 0
                            || bytes.len() > 4 * 1024 * 1024
                        {
                            break;
                        }
                    }
                    if bytes.len() > 4 * 1024 * 1024 {
                        return Err(error(
                            "ACP text range exceeds the read limit; request fewer lines",
                        ));
                    }
                    let content = String::from_utf8(bytes)
                        .map_err(|_| error("ACP file is not UTF-8 text"))?;
                    Ok(json!({"content":content}))
                })
                .await
                .map_err(error)?
            }
            "fs/write_text_file" => {
                let path = Self::path(params)?;
                let content = params["content"]
                    .as_str()
                    .filter(|text| text.len() <= 4 * 1024 * 1024)
                    .ok_or_else(|| error("ACP write content must be bounded text"))?;
                let args = json!({"path":path,"content":content,"mode":"overwrite"}).to_string();
                let result = nexa_core::tools::create_file_tool::CreateFileTool
                    .execute(self.context(id, &args))
                    .await?;
                if result.is_error {
                    return Err(error(result.content));
                }
                Ok(json!({}))
            }
            "terminal/create" => {
                let cwd = params.get("cwd").and_then(Value::as_str).unwrap_or(cwd);
                terminals.create(
                    params,
                    &self.terminal_cwd(cwd)?,
                    self.native_provider.as_deref(),
                    &self.cancellation,
                )
            }
            _ => {
                let id = params["terminalId"]
                    .as_str()
                    .ok_or_else(|| error("ACP terminalId is required"))?;
                tokio::select! {
                    biased;
                    _ = self.cancellation.cancelled(), if method == "terminal/wait_for_exit" => {
                        Err(error("Interrupted the wait for terminal exit. Check its status before starting another command."))
                    }
                    result = terminals.request(method, id) => result,
                }
            }
        }
    }
}

pub(super) fn is_service(method: &str) -> bool {
    matches!(
        method,
        "fs/read_text_file"
            | "fs/write_text_file"
            | "terminal/create"
            | "terminal/output"
            | "terminal/wait_for_exit"
            | "terminal/kill"
            | "terminal/release"
    )
}

#[cfg(test)]
#[tokio::test]
async fn acp_folder_access_uses_turn_permissions_and_preserves_transient_cwd() {
    let root = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let db = Arc::new(Database::open_memory().unwrap());
    let chat = db
        .create_conversation(
            &serde_json::from_value(json!({
                "provider":"open_ai","model":"test"
            }))
            .unwrap(),
        )
        .unwrap();
    let (events, _rx) = tokio::sync::mpsc::channel(4);
    let files = FileContext {
        db,
        conversation: chat.id,
        turn: "turn".into(),
        workspace: Some(Workspace::validate(&[root.path().display().to_string()]).unwrap()),
        source_scope: vec![],
        cancellation: CancellationToken::new(),
        native_provider: None,
        registry: ToolRegistry::new(),
        approval: Arc::new(|_| panic!("No persistent project or prompt here")),
        approval_mode: ToolApprovalMode::Ask,
        events,
    };
    let terminals = Terminals::default();
    let mut denied = files.clone();
    denied.approval_mode = ToolApprovalMode::DenyAll;
    let path = root.path().join("must-not-write.txt");
    for (method, args) in [
        (
            "fs/write_text_file",
            json!({"path":path,"content":"denied"}),
        ),
        (
            "terminal/create",
            json!({"command":"must-not-start","cwd":root.path()}),
        ),
    ] {
        let refusal = denied
            .clone()
            .handle("denied", method, &args, "", &terminals)
            .await
            .unwrap_err();
        assert!(refusal.to_string().contains("policy denies"));
        assert!(!path.exists());
    }
    for (mode, dir, success) in [
        (ToolApprovalMode::Ask, root.path(), true),
        (ToolApprovalMode::Ask, other.path(), false),
        (ToolApprovalMode::AllowAll, other.path(), true),
    ] {
        let mut file_context = files.clone();
        file_context.approval_mode = mode;
        let path = dir.join("note.txt");
        std::fs::write(&path, "ok").unwrap();
        let result = file_context
            .handle(
                "id",
                "fs/read_text_file",
                &json!({"path":path}),
                "",
                &terminals,
            )
            .await;
        assert_eq!(result.is_ok(), success, "{result:?}");
    }
}

pub(super) fn rpc_error(cause: &nexa_core::error::CoreError) -> Value {
    use nexa_core::error::CoreError;
    let missing = matches!(cause, CoreError::NotFound(_))
        || matches!(cause, CoreError::Io(error) if error.kind() == std::io::ErrorKind::NotFound);
    if missing {
        json!({"code":-32002,"message":"Resource not found"})
    } else {
        json!({"code":if matches!(cause, CoreError::InvalidInput(_) | CoreError::Agent(_)) { -32602 } else { -32603 },"message":cause.to_string()})
    }
}
