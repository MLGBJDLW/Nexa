//! Provider-independent host tools for a bound voice conversation.
use crate::{
    db::Database,
    llm::ToolDefinition,
    tools::{
        document_info_tool::GetDocumentInfoTool, file_tool::FileTool, list_dir_tool::ListDirTool,
        search_tool::SearchTool, summarize_tool::RetrieveEvidenceTool, FileAccessPolicy,
        ToolExecutionContext, ToolRegistry,
    },
    workspace::Workspace,
};
use async_trait::async_trait;
use serde_json::Value;
use std::sync::Arc;

/// A host-created status update. The socket only receives these fixed status
/// strings, never task output, as unsolicited input.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LiveTaskStatus {
    Running,
    Approval,
    Question,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl LiveTaskStatus {
    pub fn description(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Approval => "waiting for approval",
            Self::Question => "waiting for user input",
            Self::Paused => "paused",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Failed | Self::Cancelled | Self::Paused
        )
    }
}

impl Database {
    pub fn live_task_status(
        &self,
        conversation: &str,
        run_id: &str,
    ) -> Result<Option<LiveTaskStatus>, crate::error::CoreError> {
        use rusqlite::OptionalExtension;
        let state = self
            .conn()
            .query_row(
                "SELECT status, phase FROM agent_task_runs WHERE conversation_id=?1 AND id=?2",
                [conversation, run_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?;
        Ok(
            state.map(|(status, phase)| match (status.as_str(), phase.as_str()) {
                ("completed", _) => LiveTaskStatus::Completed,
                ("failed", _) => LiveTaskStatus::Failed,
                ("cancelled" | "stopped", _) => LiveTaskStatus::Cancelled,
                ("paused", _) | (_, "paused") => LiveTaskStatus::Paused,
                (_, "approval") => LiveTaskStatus::Approval,
                (_, "awaiting_user_input") => LiveTaskStatus::Question,
                _ => LiveTaskStatus::Running,
            }),
        )
    }
}

#[async_trait]
pub trait LiveToolBridge: Send + Sync {
    fn definitions(&self) -> Vec<ToolDefinition>;
    /// A native session-delegation event carries user speech, not a function call.
    /// Hosts without a durable task launcher use the bound chat client.
    fn delegate_session_task(
        &self,
        _call_id: String,
        _speech: String,
    ) -> Option<futures::future::BoxFuture<'_, Result<String, String>>> {
        None
    }
    fn background_updates(
        &self,
    ) -> Option<futures::future::BoxFuture<'_, Vec<(String, LiveTaskStatus)>>> {
        None
    }
    async fn execute(&self, call_id: &str, name: &str, arguments: Value) -> Result<String, String>;
    async fn execute_for_speech(
        &self,
        call_id: &str,
        name: &str,
        arguments: Value,
        _speech: Option<(String, String)>,
    ) -> Result<String, String> {
        self.execute(call_id, name, arguments).await
    }
}

/// Both native hosts use the existing retrieval and filesystem tools. Resolve the
/// chat scope again on every call so a removed source is immediately unavailable.
pub struct LocalLiveTools {
    db: Arc<Database>,
    conversation: String,
    registry: ToolRegistry,
    default_workspace: Workspace,
}

impl LocalLiveTools {
    fn enabled_registry(
        db: &Database,
        tools: ToolRegistry,
    ) -> Result<ToolRegistry, crate::error::CoreError> {
        crate::package_host::PackageRuntimeAssembler::database_builtin(db)
            .map(|assembler| assembler.assemble_available_tool_registry(tools).tools)
            .map_err(|e| crate::error::CoreError::Internal(e.to_string()))
    }

    pub fn new(db: Arc<Database>, conversation: String) -> Self {
        let mut registry = ToolRegistry::new();
        registry.register(Box::new(SearchTool));
        registry.register(Box::new(RetrieveEvidenceTool));
        registry.register(Box::new(GetDocumentInfoTool));
        registry.register(Box::new(FileTool));
        registry.register(Box::new(ListDirTool));
        Self {
            db,
            conversation,
            registry,
            default_workspace: Workspace { roots: vec![] },
        }
    }

    pub fn with_default_workspace(mut self, workspace: Workspace) -> Self {
        self.default_workspace = workspace;
        self
    }
}

#[async_trait]
impl LiveToolBridge for LocalLiveTools {
    fn definitions(&self) -> Vec<ToolDefinition> {
        Self::enabled_registry(&self.db, self.registry.clone())
            .map(|tools| tools.definitions())
            .unwrap_or_default()
    }

    async fn execute(&self, call_id: &str, name: &str, mut args: Value) -> Result<String, String> {
        let db = self.db.clone();
        let conversation = self.conversation.clone();
        let default_workspace = self.default_workspace.clone();
        let registry = self.registry.clone();
        let (scope, workspace, registry) = tokio::task::spawn_blocking(move || {
            let scope = db.get_effective_conversation_source_scope(&conversation)?;
            let workspace = db
                .conversation_workspace(&conversation)?
                .unwrap_or(default_workspace);
            Ok::<_, crate::error::CoreError>((
                scope,
                workspace,
                Self::enabled_registry(&db, registry)?,
            ))
        })
        .await
        .map_err(|_| "Unable to resolve the voice workspace")?
        .map_err(|e| e.to_string())?;
        let tool = registry
            .get(name)
            .ok_or("This tool is unavailable in the current voice session")?;
        if tool.requires_confirmation(&args) {
            return Err("Use the chat agent for this call so it can request approval.".into());
        }
        if name == "read_file" {
            // This lane returns text only. Raw image egress requires the agent approval flow.
            let params = args.as_object_mut().ok_or("Expected file arguments")?;
            params.insert("image_mode".into(), Value::from("text"));
            params.entry("start_line").or_insert(Value::from(1));
        } else if name == "list_dir" && args["recursive"] == true {
            return Err(
                "List one directory at a time or delegate recursive scans to the chat agent."
                    .into(),
            );
        } else if !matches!(name, "read_file" | "list_dir") && scope.is_empty() {
            return Err(
                "Link a knowledge source to this chat or project before using Live retrieval."
                    .into(),
            );
        }
        let serialized = args.to_string();
        let context = ToolExecutionContext::new(call_id, &serialized, &self.db, &scope)
            .with_conversation_id(Some(&self.conversation));
        let result = match name {
            "read_file" => {
                FileTool::execute_with_policy(context, FileAccessPolicy::for_workspace(&workspace))
                    .await
            }
            "list_dir" => {
                ListDirTool::execute_with_policy(
                    context,
                    FileAccessPolicy::for_workspace(&workspace),
                )
                .await
            }
            _ => tool.execute(context).await,
        }
        .map_err(|_| "Unable to complete the scoped Live tool call")?;
        live_tool_text_result(self.db.clone(), result).await
    }
}

/// Apply the conversation disclosure policy and the native voice result budget before egress.
pub async fn live_tool_text_result(
    db: Arc<Database>,
    result: crate::tools::ToolResult,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let (content, _) = db
            .preview_chat_disclosure(&result.content)
            .map_err(|_| "Unable to apply the chat privacy settings")?;
        let content: String = content
            .chars()
            .take(super::delegation::MAX_RESULT_CHARS)
            .collect();
        if result.is_error {
            Err(content)
        } else {
            Ok(content)
        }
    })
    .await
    .map_err(|_| "Unable to prepare the voice result")?
}
