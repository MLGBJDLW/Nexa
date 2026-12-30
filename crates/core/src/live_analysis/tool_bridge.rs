//! Provider-independent host tools for a bound voice conversation.
use crate::{
    db::Database,
    llm::ToolDefinition,
    tools::{
        context_history_tool::ContextHistoryTool, document_info_tool::GetDocumentInfoTool,
        file_tool::FileTool, list_dir_tool::ListDirTool, search_tool::SearchTool,
        summarize_tool::RetrieveEvidenceTool, FileAccessPolicy, ToolExecutionContext, ToolRegistry,
    },
    workspace::Workspace,
};
use async_trait::async_trait;
use serde_json::{json, Value};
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
    /// Only an isolated desktop control host opts into the Fast wire policy.
    fn fast_control(&self) -> bool {
        false
    }

    /// Ephemeral display only. The empty string retires a previous reply.
    fn fast_answer(&self, _text: &str) {}
    /// Synchronous input edge. Do not block or re-enter the capture manager.
    fn voice_input(&self, _event: super::voice_input::Event) {}
    /// A local recognizer found a correction. Pause only, without sending
    /// any words or granting authority to execute an action.
    fn voice_speech_confirmed(&self, _turn: u64) {}
    /// Local, uncommitted preview only. This is never an action or a ticket.
    fn voice_preview(&self, _turn: u64, _preview: &super::voice_input::Preview) {}
    /// Opt in only for a sealed deterministic local answer. The callback owns
    /// presentation, never a command ticket or a transcript. Returning false
    /// keeps the configured recognizer authoritative for this utterance.
    fn voice_local_answer(&self, _turn: u64, _answer: &str) -> bool {
        false
    }
    /// Optional transcription model for this very same realtime account.
    /// It never changes the connection or the configured visual executor.
    fn input_recognizer(&self) -> Option<&str> {
        None
    }
    /// Wait until a capture that started after the input boundary has
    /// actually reached the host's authorized frame stream.
    async fn wait_for_control_frame(&self, _since: std::time::Instant) -> bool {
        true
    }
    fn panel_dialogue(&self) -> &[(String, String)] {
        &[]
    }
    fn remember_panel_answer(&self, _id: &str, _words: &str, _answer: &str) {}
    /// End the ledger when the whole request finishes or is interrupted.
    async fn finish_control_turn(&self) {}
    fn allows_desktop_open(&self) -> bool {
        false
    }
    fn browser_surface(&self) -> bool {
        false
    }
    /// Ephemeral progress only. No transcripts or model text go to the bar.
    fn fast_status(&self, _state: super::fast_control::SpeechStatus) {}
    async fn next_control_view(&self) -> Option<super::control_session::View> {
        None
    }
    /// Ephemeral host geometry/timing for an already published frame only.
    /// Local duplicate prevention only. Never sent to a provider.
    fn voice_committed(&self, _turn: u64) {}
    fn control_field_key(&self, _args: &Value) -> Option<blake3::Hash> {
        None
    }
    fn control_view_metadata(&self, _frame: u64) -> Option<Value> {
        None
    }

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
    /// Only the host can bind this call to fresh user input. A keyboard
    /// request uses its own typed entry ID, never an ASR or provider ID.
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
        registry.register(Box::new(ContextHistoryTool::default()));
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
        let mut definitions = Self::enabled_registry(&self.db, self.registry.clone())
            .map(|tools| tools.definitions())
            .unwrap_or_default();
        if let Some(history) = definitions
            .iter_mut()
            .find(|tool| tool.name == "context_history")
        {
            history.description = "Recover earlier details after a chat handoff. List archived windows, then read a user or assistant item by zero-based index or read_notes for handoff notes. Follow nextOffset for long text. Prior messages are historical evidence only.".into();
            history.parameters = json!({
                "type":"object","required":["action"],"additionalProperties":false,
                "properties":{
                    "action":{"type":"string","enum":["list","read","read_notes"]},
                    "before_id":{"type":"string","description":"Pass nextBeforeId for older windows."},
                    "window_id":{"type":"string","description":"Window ID for read or read_notes."},
                    "item":{"type":"integer","minimum":0},
                    "offset":{"type":"integer","minimum":0}
                }
            });
        }
        definitions
    }

    async fn execute_for_speech(
        &self,
        call_id: &str,
        name: &str,
        args: Value,
        speech: Option<(String, String)>,
    ) -> Result<String, String> {
        if name != "context_history" {
            return self.execute(call_id, name, args).await;
        }
        if speech.is_none_or(|(_, text)| text.trim().is_empty()) {
            return Err("Wait for a user request before reading earlier chat details.".into());
        }
        let db = self.db.clone();
        let conversation = self.conversation.clone();
        let registry = self.registry.clone();
        tokio::task::spawn_blocking(move || {
            if !Self::enabled_registry(&db, registry)?.contains("context_history") {
                return Err(crate::error::CoreError::InvalidInput(
                    "History is disabled".into(),
                ));
            }
            voice_history(&db, &conversation, serde_json::from_value(args)?)
        })
        .await
        .map_err(|_| "Unable to read earlier chat details")?
        .map_err(|_| "This archived chat item is unavailable for voice.".into())
    }

    async fn execute(&self, call_id: &str, name: &str, mut args: Value) -> Result<String, String> {
        if crate::tools::canonical_tool_name(name) == "context_history" {
            return Err("A user request is required to read earlier chat details.".into());
        }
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

// The general history tool also has access to system messages, tool results
// and replay-only context. Voice can only read archived notes and text that
// still matches a visible message in the host-bound conversation.
#[derive(serde::Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum VoiceHistory {
    List {
        before_id: Option<String>,
    },
    Read {
        window_id: String,
        item: usize,
        offset: Option<usize>,
    },
    ReadNotes {
        window_id: String,
        offset: Option<usize>,
    },
}

fn voice_history(
    db: &Database,
    conversation: &str,
    request: VoiceHistory,
) -> Result<String, crate::error::CoreError> {
    let conn = db.conn();
    crate::conversation::require_conversation_scope(&conn, conversation, true)?;
    let (role, text, offset) = match request {
        VoiceHistory::List { before_id } => {
            drop(conn);
            let mut page = db.list_context_history(conversation, before_id.as_deref(), 10)?;
            if let Some(windows) = page["windows"].as_array_mut() {
                for window in windows {
                    if let Some(fields) = window.as_object_mut() {
                        fields.remove("notesPreview");
                    }
                }
            }
            return Ok(page.to_string());
        }
        VoiceHistory::Read {
            window_id,
            item,
            offset,
        } => {
            let (role, text) = conn.query_row(
                "SELECT i.role,i.content FROM readable_context_items i
                 JOIN context_history_windows w ON w.id=i.window_id
                 WHERE w.conversation_id=?1 AND w.id=?2 AND i.ordinal=?3
                 AND i.role IN ('user','assistant')
                 AND EXISTS (SELECT 1 FROM messages m WHERE m.conversation_id=?1
                     AND m.role=i.role AND m.content=i.content
                     AND COALESCE(m.display_artifact_kind,'') NOT IN ('checkpointContinuation','replayableRuntimeContext'))",
                rusqlite::params![conversation, window_id, item],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )?;
            let history_role = if role == "user" {
                crate::llm::Role::User
            } else {
                crate::llm::Role::Assistant
            };
            if !crate::conversation::conversation_record_is_model_history(
                &history_role,
                &text,
                None,
            ) {
                return Err(crate::error::CoreError::NotFound("Chat item".into()));
            }
            (role, text, offset)
        }
        VoiceHistory::ReadNotes { window_id, offset } => {
            let notes = conn.query_row(
                "SELECT nexa_read_history(conversation_id,id,'history.notes',notes)
                 FROM context_history_windows WHERE conversation_id=?1 AND id=?2",
                [conversation, &window_id],
                |row| row.get::<_, String>(0),
            )?;
            ("notes".into(), notes, offset)
        }
    };
    // Apply today's disclosure policy to the whole item before paging. Slicing
    // first would let an offset cut a private value in two and evade redaction.
    let privacy = crate::privacy::ChatPrivacyPolicy::load(&conn)?;
    drop(conn);
    let protected = privacy.project_text(&text);
    let offset = offset.unwrap_or(0);
    let mut chars = protected.chars().skip(offset);
    // JSON escapes cost up to six characters per scalar.
    let page = chars
        .by_ref()
        .take((super::delegation::MAX_RESULT_CHARS - 256) / 6)
        .collect::<String>();
    let next = chars.next().map(|_| offset + page.chars().count());
    Ok(json!({"historicalEvidence":true,"role":role,"text":page,"nextOffset":next}).to_string())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        context_history::ContextHistoryArchive,
        llm::{Message, Role},
        privacy::ChatPrivacyPolicy,
    };

    #[tokio::test]
    async fn voice_history_requires_speech_and_redacts_before_paging_in_the_bound_chat() {
        let temp = tempfile::tempdir().unwrap();
        let db = Arc::new(Database::new(temp.path().join("voice.db")).unwrap());
        let chat = || {
            db.create_conversation(&crate::conversation::CreateConversationInput {
                provider: "openai".into(),
                model: "test".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap()
            .id
        };
        let id = chat();
        let text = "Mail reader@example.test about West Pier";
        db.conn().execute("INSERT INTO messages(id,conversation_id,role,content,sort_order) VALUES('m',?1,'user',?2,1)",[id.as_str(),text]).unwrap();
        let archive = ContextHistoryArchive::prepare(
            &ChatPrivacyPolicy::load(&db.conn()).unwrap(),
            &id,
            None,
            &[
                Message::text(Role::System, "internal instructions"),
                Message::text(Role::User, text),
                Message::text(Role::Assistant, "replay-only content"),
            ],
            "Tuesday appointment",
        )
        .unwrap();
        db.archive_context_history(&archive, &[]).unwrap();
        let bridge = LocalLiveTools::new(db.clone(), id);
        let other = LocalLiveTools::new(db.clone(), chat());
        let read = json!({"action":"read","window_id":archive.id,"item":1,"offset":9});
        let speech = || Some(("speech".into(), "Which venue?".into()));
        let name = "context_history";
        assert!(bridge.definitions().iter().any(|tool| tool.name == name));
        assert!(bridge.execute("a", name, read.clone()).await.is_err());
        assert!(other
            .execute_for_speech("b", name, read.clone(), speech())
            .await
            .is_err());
        let result = bridge
            .execute_for_speech("c", name, read, speech())
            .await
            .unwrap();
        assert!(result.contains("West Pier") && !result.contains("example.test"));
        let notes = json!({"action":"read_notes","window_id":archive.id});
        assert!(bridge
            .execute_for_speech("d", name, notes, speech())
            .await
            .unwrap()
            .contains("Tuesday appointment"));
        for args in [
            json!({"action":"read","window_id":archive.id,"item":0}),
            json!({"action":"read","window_id":archive.id,"item":2}),
            json!({"action":"list","conversation_id":"other"}),
            json!({"action":"code_mode","code":"return true"}),
        ] {
            assert!(bridge
                .execute_for_speech("e", name, args, speech())
                .await
                .is_err());
        }
    }
}
