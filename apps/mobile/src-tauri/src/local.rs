//! Phone host over the shared executor, run ledger, approvals and file tools.
use crate::{connections, phone_host::PhoneHost, platform};
use base64::Engine;
use nexa_core::{
    agent::{AgentConfig, AgentExecutionMode, AgentSteeringMessage, CancellationToken},
    agent_run::AgentRunEvent,
    agent_session::ExecutorAgentSession,
    approval::{ApprovalDecision, ApprovalRequest, ToolApprovalMode},
    conversation::{
        conversation_message_into_llm, conversation_message_is_model_history, AgentTaskRun,
        ConversationMessage, ImageAttachment, TurnModelRoute, TurnModelSelection,
    },
    db::Database,
    db_executor::DatabaseExecutor,
    llm::{create_provider, Role},
    run_event_outbox::{AgentRunEventDelivery, AgentRunEventOutboxes},
    runtime::{
        AgentSession, AgentSessionConfig, AgentTurnAttachment, AgentTurnInput, RuntimeHostSurface,
    },
    tools::{
        create_file_tool::CreateFileTool, edit_file_tool::EditFileTool,
        fetch_url_tool::FetchUrlTool, file_tool::FileTool, list_dir_tool::ListDirTool,
        manage_skill_tool::ManageSkillTool, web_research_context_tool::WebResearchContextTool,
        web_search_tool::WebSearchTool, ToolRegistry,
    },
    workspace::Workspace,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, path::PathBuf, sync::Arc};
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, oneshot, Mutex};

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalSettings {
    #[serde(default)]
    pub connection_id: Option<String>,
    pub provider_type: String,
    pub base_url: Option<String>,
    pub model: String,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnOptions {
    #[serde(default)]
    pub fast_mode: bool,
    #[serde(default)]
    pub spoken: bool,
    #[serde(default)]
    pub control_reasoning: bool,
    #[serde(default)]
    pub adaptive: bool,
    pub goal: Option<nexa_core::conversation::goal::GoalStart>,
    /// Optional narrowing for image-only overlays; never expands scheduled grants.
    #[serde(default)]
    pub allowed_tools: Option<Vec<String>>,
    pub connection_id: Option<String>,
    pub model_selection: Option<TurnModelSelection>,
    #[serde(default)]
    pub attachments: Vec<ImageAttachment>,
    #[serde(default)]
    pub execution_mode: AgentExecutionMode,
    #[serde(default)]
    pub tool_approval_mode: ToolApprovalMode,
}

pub enum Continuation {
    Checkpoint(String),
    Retry { run_id: String, revision: String },
    Answer(nexa_core::interaction::SubmitInteractionResponse),
}

impl TurnOptions {
    /// A saved turn keeps its account and tool allowlist. Neither an old
    /// Allow all grant nor a new composer selection can expand the other.
    fn restrict_to(&mut self, current: &Self) {
        use ToolApprovalMode::{AllowAll, Ask, DenyAll};
        self.tool_approval_mode = match (self.tool_approval_mode, current.tool_approval_mode) {
            (DenyAll, _) | (_, DenyAll) => DenyAll,
            (Ask, _) | (_, Ask) => Ask,
            (AllowAll, AllowAll) => AllowAll,
        };
        if current.execution_mode.is_plan() {
            self.execution_mode = AgentExecutionMode::Plan;
        }
    }

    fn validate_attachments(&self) -> Result<(), String> {
        if self.attachments.len() > 8
            || self
                .attachments
                .iter()
                .map(|a| a.base64_data.len())
                .sum::<usize>()
                > 11_200_000
        {
            return Err("Attachments exceed 8 files or 8 MiB in total.".into());
        }
        let mut bytes = 0;
        for attachment in &self.attachments {
            if !matches!(
                attachment.media_type.as_str(),
                "image/png"
                    | "image/jpeg"
                    | "image/webp"
                    | "image/gif"
                    | "text/plain"
                    | "text/markdown"
                    | "text/csv"
                    | "application/json"
                    | "application/pdf"
                    | "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
                    | "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
                    | "application/vnd.openxmlformats-officedocument.presentationml.presentation"
            ) {
                return Err("Choose a supported image, PDF, Office or text document.".into());
            }
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(&attachment.base64_data)
                .map_err(|_| "Invalid attachment encoding.")?;
            if decoded.is_empty() {
                return Err("The attachment is empty.".into());
            }
            bytes += decoded.len();
        }
        if bytes > 8 * 1024 * 1024 {
            return Err("Attachments exceed 8 MiB in total.".into());
        }
        Ok(())
    }
}

pub(crate) mod host;
use host::RunHost;

struct Delivery;
impl AgentRunEventDelivery for Delivery {
    fn deliver_run_event(&self, conversation: &str, event: &AgentRunEvent) {
        let Some(app) = host::ui() else { return };
        if let Some(revision) = nexa_core::appearance::changed_appearance_revision(event) {
            let _ = app.emit("appearance://changed", revision);
        }
        let _ = app.emit(
            "mobile:run",
            json!({"conversationId":conversation,"event":event}),
        );
    }
    fn deliver_task_run_snapshot(&self, conversation: &str, run: AgentTaskRun) {
        let Some(app) = host::ui() else { return };
        let _ = app.emit(
            "mobile:snapshot",
            json!({"conversationId":conversation,"run":run}),
        );
    }
}

struct ActivePhoneTurn {
    foreground: bool,
    run_id: String,
    cancel: CancellationToken,
    steering: mpsc::UnboundedSender<AgentSteeringMessage>,
}

mod schedules;

pub struct LocalRuntime {
    scheduler: Mutex<()>,
    pub(crate) arm_lock: Mutex<()>,
    pub db: Database,
    pub db_executor: DatabaseExecutor,
    pub(crate) workspace: Workspace,
    skills: ManageSkillTool,
    outboxes: AgentRunEventOutboxes,
    // Serialize launch and foreground-service transitions independently of
    // the live control handles. A slow host call for one chat must never
    // block Stop, steering or approval reads in another active chat.
    admission: Mutex<()>,
    active: Mutex<HashMap<String, ActivePhoneTurn>>,
    pending: std::sync::Mutex<HashMap<String, PendingPhoneApproval>>,
    control_lane: Arc<Mutex<()>>,
}

struct PendingPhoneApproval {
    conversation_id: String,
    request: ApprovalRequest,
    sender: oneshot::Sender<ApprovalDecision>,
}

// Steering can drop a single approval future without cancelling the turn.
// Revoke its button immediately, even if Android's response is still in flight.
struct PhoneApprovalWait<'a> {
    runtime: &'a LocalRuntime,
    app: &'a AppHandle,
    id: &'a str,
}

impl Drop for PhoneApprovalWait<'_> {
    fn drop(&mut self) {
        self.runtime
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(self.id);
        let app = self.app.clone();
        let id = self.id.to_owned();
        let _ = app.emit("mobile:refresh", ());
        tauri::async_runtime::spawn(async move {
            let _ = platform::call(&app, "approval", json!({"id":id,"cancel":true})).await;
        });
    }
}

impl LocalRuntime {
    pub(crate) fn turns_idle(&self) -> bool {
        let Ok(_transition) = self.admission.try_lock() else {
            return false;
        };
        self.active.try_lock().is_ok_and(|active| active.is_empty())
    }

    async fn active_for_control(
        &self,
        chat: &str,
    ) -> tokio::sync::MutexGuard<'_, HashMap<String, ActivePhoneTurn>> {
        let active = self.active.lock().await;
        if active.contains_key(chat) {
            return active;
        }
        // Preserve the original pending-launch fence if this run has
        // already been persisted but its sender is not registered yet.
        drop(active);
        let _transition = self.admission.lock().await;
        self.active.lock().await
    }

    pub fn workspace_dir(&self) -> PathBuf {
        PathBuf::from(&self.workspace.roots[0])
    }
    pub async fn open(directory: PathBuf) -> Result<Arc<Self>, String> {
        let workspace_dir = directory.join(crate::workspace_files::DIRECTORY);
        std::fs::create_dir_all(&workspace_dir).map_err(err)?;
        let db = Database::open_private(directory.join("nexa-mobile.db")).map_err(err)?;
        db.initialize_phone_chat_projects().map_err(err)?;
        let db_executor = DatabaseExecutor::new(db.clone(), 64).map_err(err)?;
        let legacy_workspace = workspace_dir.clone();
        db_executor
            .write(move |db| {
                nexa_core::portable_workspace::migrate_pocket_originals(db, &legacy_workspace)
            })
            .await
            .map_err(err)?;
        let outboxes = AgentRunEventOutboxes::new(db_executor.clone(), Arc::new(Delivery));
        // Never replay a possibly completed phone action after process death.
        outboxes
            .recover_after_restart_with_checkpoints()
            .await
            .map_err(err)?;
        db.reconcile_interrupted_schedule_runs().map_err(err)?;
        Ok(Arc::new(Self {
            db_executor,
            db,
            skills: ManageSkillTool::Phone {
                app_data: directory,
            },
            workspace: Workspace::validate(&[workspace_dir.to_string_lossy().into_owned()])
                .map_err(err)?,
            outboxes,
            admission: Mutex::new(()),
            active: Mutex::new(HashMap::new()),
            control_lane: Arc::default(),
            scheduler: Mutex::new(()),
            arm_lock: Mutex::new(()),
            pending: Default::default(),
        }))
    }

    pub async fn approvals(&self, conversation_id: &str) -> Result<Value, String> {
        let active = self.active_for_control(conversation_id).await;
        let Some(turn) = active.get(conversation_id) else {
            return Ok(json!([]));
        };
        let approvals: Vec<_> = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|item| item.conversation_id == conversation_id)
            .map(|item| json!({"runId": turn.run_id, "request": item.request}))
            .collect();
        Ok(json!(approvals))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn start(
        self: &Arc<Self>,
        host: RunHost,
        conversation_id: Option<String>,
        mut text: String,
        request_id: String,
        continuation: Option<Continuation>,
        mut options: TurnOptions,
        scheduled: Option<schedules::ScheduledLaunch>,
    ) -> Result<Value, String> {
        let mut scheduled_tools = scheduled
            .as_ref()
            .map(|schedule| schedule.allowed_tools.clone());
        let mut workflow_run = scheduled.as_ref().map(|schedule| schedule.run_id.clone());
        let mut response_message = None;
        let retrying = matches!(continuation, Some(Continuation::Retry { .. }));
        let mut retry_tail = None;
        let resume_provider = if let Some(source) = &continuation {
            let run = match source {
                Continuation::Retry {
                    run_id: id,
                    revision,
                } => {
                    let chat = conversation_id
                        .as_deref()
                        .ok_or("Choose a chat to retry.")?;
                    if let Some(receipt) = self.db.phone_retry_receipt(chat, id).map_err(err)? {
                        return serde_json::to_value(receipt).map_err(err);
                    }
                    let run = self.db.get_agent_task_run_presentation(id).map_err(err)?;
                    retry_tail = Some(nexa_core::conversation::ReplyRetryTail::for_run(
                        &run, revision,
                    ));
                    run
                }
                Continuation::Checkpoint(id) => {
                    let checkpoint = self.db.get_task_resume_checkpoint(id).map_err(err)?;
                    text = checkpoint.resume_prompt;
                    self.db
                        .get_agent_task_run(&checkpoint.run_id)
                        .map_err(err)?
                }
                Continuation::Answer(input) => {
                    let (message, run) = self.db.prepare_phone_answer(input).map_err(err)?;
                    text = message.content.clone();
                    response_message = Some(message);
                    run
                }
            };
            if conversation_id.as_deref() != Some(&run.conversation_id) {
                return Err("Checkpoint belongs to another conversation.".into());
            }
            // A continuation retains the original task's authority. Renderer
            // defaults after restart must never turn Plan + Allow all into a
            // write-capable task or silently select another model account.
            let mut original = if retrying {
                self.db.phone_retry_prompt(&run.conversation_id, &run)
            } else {
                self.db
                    .turn_prompt(&run.conversation_id, &run.user_message_id)
            }
            .map_err(err)?;
            let mut saved_options: TurnOptions = original
                .artifacts
                .as_ref()
                .and_then(|value| value.get("phoneTurnOptions"))
                .map(|value| serde_json::from_value(value.clone()).map_err(err))
                .transpose()?
                .unwrap_or_default();
            saved_options.restrict_to(&options);
            options = saved_options;
            if let Some(grants) = original
                .artifacts
                .as_ref()
                .and_then(|value| value.get("phoneScheduledTools"))
                .filter(|value| !value.is_null())
            {
                if retrying {
                    return Err("Retry scheduled tasks from their schedule.".into());
                }
                scheduled_tools = Some(serde_json::from_value(grants.clone()).map_err(err)?);
                let job = self
                    .db
                    .get_workflow_automation_run_for_task_run(&run.id)
                    .map_err(err)?
                    .ok_or(
                        "This scheduled task was interrupted before its occurrence was bound.",
                    )?;
                workflow_run = Some(job.id);
            }
            if retrying {
                text = original.content.clone();
                options.attachments = original.image_attachments.take().unwrap_or_default();
                response_message = Some(original);
            }
            run.provider
        } else {
            None
        };
        if options.fast_mode && continuation.is_none() {
            if options.spoken {
                nexa_core::live_analysis::voice_input::route_final(
                    &text,
                    conversation_id
                        .as_deref()
                        .is_some_and(|id| self.db.recent_fast_selection(id).unwrap_or(false)),
                )
                .ok_or("No actionable voice instruction.")?;
            }
            // New Nexa Mode requests never inherit the ordinary chat plan.
            options.execution_mode = AgentExecutionMode::Normal;
        }
        if options.fast_mode
            && (scheduled.is_some()
                || !options.attachments.is_empty()
                || options.goal.is_some()
                || text.trim().is_empty()
                || text.chars().count() > 4000)
        {
            return Err("Invalid Nexa Mode request.".into());
        }
        let execution_tools = if let Some(allowed) = &options.allowed_tools {
            Some(match &scheduled_tools {
                Some(granted) => granted
                    .iter()
                    .filter(|name| allowed.contains(name))
                    .cloned()
                    .collect(),
                None => allowed.clone(),
            })
        } else {
            scheduled_tools.clone()
        };
        options.validate_attachments()?;
        if options
            .attachments
            .iter()
            .any(|item| !item.media_type.starts_with("image/"))
        {
            let mut images = Vec::new();
            let mut documents = Vec::new();
            for item in std::mem::take(&mut options.attachments) {
                if item.media_type.starts_with("image/") {
                    images.push(item);
                    continue;
                }
                let root = self.workspace_dir();
                let relative = tokio::task::spawn_blocking(move || {
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(item.base64_data)
                        .map_err(err)?;
                    crate::inbox::save(&root, &item.original_name, &bytes)
                })
                .await
                .map_err(err)??;
                documents.push(relative);
            }
            crate::inbox::index(self.clone(), documents.clone()).await?;
            for document in documents {
                text.push_str(&format!("\n[Attachment: {document}]"));
            }
            options.attachments = images;
        }
        let assembler =
            nexa_core::package_host::PackageRuntimeAssembler::database_builtin(&self.db)
                .map_err(err)?;
        if text.trim().is_empty() && options.attachments.is_empty() {
            return Err("Enter a message first.".into());
        }
        uuid::Uuid::parse_str(&request_id)
            .map_err(|_| "A stable request ID is required.".to_string())?;
        let request_id = match &continuation {
            Some(Continuation::Retry { run_id, .. }) => Database::phone_retry_key(run_id),
            _ => request_id,
        };
        let _admission = self.admission.lock().await;
        let conversation = self
            .db
            .remote_conversation_model(
                conversation_id
                    .as_deref()
                    .ok_or("Create a conversation before sending.")?,
            )
            .map_err(err)?;
        if conversation.archived_at.is_some() {
            return Err("Restore this archived conversation before sending a message.".into());
        }
        let connection_id = options
            .connection_id
            .as_deref()
            .or(conversation.agent_config_id.as_deref());
        let mut saved = host.connection(connection_id).await?;
        if resume_provider
            .as_ref()
            .is_some_and(|provider| *provider != saved.provider)
        {
            return Err("The original connection now uses a different provider. Restore its provider or start a new turn.".into());
        }
        if options.connection_id.is_none() && saved.provider != conversation.provider {
            return Err("Select a model connection for this conversation.".into());
        }
        let saved_selection = if options.connection_id.is_none() {
            Some(
                conversation
                    .model_selection
                    .clone()
                    .unwrap_or_else(|| TurnModelSelection {
                        model: conversation.model.clone(),
                        ..TurnModelSelection::from(&saved)
                    }),
            )
        } else {
            None
        };
        if let Some(selection) = options
            .model_selection
            .as_ref()
            .or(saved_selection.as_ref())
        {
            selection.apply_to_shared(&mut saved).map_err(err)?;
        }
        if nexa_core::provider_catalog::retired_model_for_endpoint(
            &saved.provider,
            saved.base_url.as_deref(),
            &saved.model,
        )
        .is_some()
        {
            return Err("This model is no longer available on this provider. Choose a supported model from the model picker.".into());
        }
        let settings = crate::connections::settings(&saved);
        // Warm only the selected counter while the host prepares the turn.
        // No conversation text or credentials are needed by the tokenizer.
        let counter_model = settings.model.clone();
        tokio::task::spawn_blocking(move || {
            nexa_core::conversation::memory::estimate_tokens_for_model(&counter_model, "Nexa")
        });
        let provider_type =
            nexa_core::provider_registry::provider_type_from_key(&settings.provider_type)
                .ok_or("Unsupported provider type.")?;
        let provider = create_provider(connections::provider_config(&saved)?).map_err(err)?;
        let previous = self
            .db
            .find_agent_turn_by_idempotency_key(&conversation.id, &request_id)
            .map_err(err)?;
        if self.active.lock().await.contains_key(&conversation.id) && previous.is_none() {
            return Err("This conversation already has an active task.".into());
        }
        let app_config = self.db.load_app_config().map_err(err)?;
        if options.fast_mode {
            if !app_config.computer_use_mode.is_fast() {
                return Err("Nexa Mode is disabled.".into());
            }
            if options.tool_approval_mode == ToolApprovalMode::AllowAll
                && app_config.tool_approval_mode == ToolApprovalMode::Ask
            {
                options.tool_approval_mode = ToolApprovalMode::Ask;
            }
        }
        if (options.fast_mode || scheduled_tools.is_some() || continuation.is_some())
            && app_config.tool_approval_mode == ToolApprovalMode::DenyAll
        {
            options.tool_approval_mode = ToolApprovalMode::DenyAll;
        }
        // Retry is admitted after preflight. Only the prefix before its
        // prompt can enter the model request, even for an interrupted reply.
        let retry_prompt = response_message.as_ref().filter(|_| retrying);
        let mut projection = if options.fast_mode {
            nexa_core::context_maintenance::load_context_handoff_projection(
                &self.db,
                &conversation.id,
                8192,
            )
        } else {
            nexa_core::context_maintenance::load_inference_projection(
                &self.db,
                &conversation.id,
                None,
            )
        }
        .map_err(err)?;
        if projection.projected
            && retry_prompt.is_some_and(|prompt| {
                !projection
                    .messages
                    .iter()
                    .any(|message| message.id == prompt.id)
            })
        {
            projection.messages = self.db.get_messages(&conversation.id).map_err(err)?;
        }
        if options.fast_mode {
            projection.messages = nexa_core::agent::recent_control_dialogue(
                projection.messages,
                retry_prompt.map_or(i64::MAX, |m| m.sort_order),
            );
        }
        let history = projection
            .messages
            .into_iter()
            .filter(|m| retry_prompt.is_none_or(|prompt| m.sort_order < prompt.sort_order))
            .filter(conversation_message_is_model_history)
            .map(conversation_message_into_llm)
            .collect();
        let history = nexa_core::llm::message_validation::repair_persisted_message_history(
            history,
            Some(&conversation.id),
        )
        .messages;
        let mut message = response_message.unwrap_or_else(|| ConversationMessage {
            id: uuid::Uuid::new_v4().to_string(),
            conversation_id: conversation.id.clone(),
            role: Role::User,
            content: text.clone(),
            tool_call_id: None,
            tool_calls: Vec::new(),
            artifacts: options
                .goal
                .as_ref()
                .filter(|_| continuation.is_none() && workflow_run.is_none())
                .map(|intent| intent.artifact(&text)),
            token_count: 0,
            created_at: chrono::Utc::now().to_rfc3339(),
            // The launch transaction assigns the authoritative order.
            sort_order: 0,
            thinking: None,
            image_attachments: None,
        });
        if continuation.is_none() || retrying {
            // Persist the stricter policy on the replacement prompt. A later
            // Resume, answer or Retry must not restore the previous grant.
            let artifacts = message
                .artifacts
                .get_or_insert_with(|| json!({}))
                .as_object_mut()
                .ok_or("The original phone task settings are unavailable.")?;
            if options.fast_mode {
                artifacts.insert("kind".into(), json!("fastComputerUse"));
                artifacts.insert("computerUseFast".into(), json!(true));
                artifacts.insert("skipPersonalMemory".into(), json!(true));
            }
            artifacts.insert("phoneScheduledTools".into(), json!(scheduled_tools));
            artifacts.insert(
                "phoneTurnOptions".into(),
                json!({
                    "connectionId": saved.id,
                    "modelSelection": TurnModelSelection::from(&saved),
                    "executionMode": options.execution_mode,
                    "toolApprovalMode": options.tool_approval_mode,
                    "allowedTools": options.allowed_tools,
                    "fastMode":options.fast_mode,"controlReasoning":options.control_reasoning,"adaptive":options.adaptive,
                }),
            );
        }
        if !options.attachments.is_empty() {
            message.image_attachments = Some(options.attachments);
        }
        if previous.is_some() && continuation.is_none() {
            // Re-enter the authoritative payload check, rather than merely
            // returning an old ID for a different message or provider.
            return serde_json::to_value(
                self.db
                    .create_agent_turn_and_run(
                        &message,
                        &text,
                        Some(&settings.provider_type),
                        Some(&settings.model),
                        &request_id,
                    )
                    .map_err(err)?,
            )
            .map_err(err);
        }
        let web = app_config.web_search;
        let context_policy = self
            .db
            .load_model_context_policy(&saved.provider, saved.base_url.as_deref(), &settings.model)
            .map_err(err)?;
        let conversation_prompt = self
            .db
            .get_effective_conversation_system_prompt(&conversation)
            .map_err(err)?;
        let token = host.cancel_token();
        let first_foreground = !self
            .active
            .lock()
            .await
            .values()
            .any(|turn| turn.foreground);
        let control_session = uuid::Uuid::new_v4().to_string();
        let channel = host
            .begin(&token, first_foreground, &control_session)
            .await?;
        let persisted = if let Some(Continuation::Answer(input)) = &continuation {
            self.db.resume_agent_turn_with_interaction_response(
                &message,
                Some(&settings.provider_type),
                Some(&settings.model),
                &request_id,
                input,
            )
        } else if let Some(Continuation::Checkpoint(checkpoint)) = &continuation {
            self.db.resume_agent_turn_from_checkpoint(
                &message,
                Some(&settings.provider_type),
                Some(&settings.model),
                &Database::phone_checkpoint_key(checkpoint),
                checkpoint,
            )
        } else {
            let selection = TurnModelSelection::from(&saved);
            let route = if workflow_run.is_some() {
                TurnModelRoute::RunOnly {
                    provider: Some(&saved.provider),
                    model: Some(&saved.model),
                }
            } else {
                TurnModelRoute::Conversation {
                    provider: &saved.provider,
                    connection_id: &saved.id,
                    selection: &selection,
                }
            };
            if retrying {
                self.db.retry_agent_turn_with_route(
                    &message,
                    &message.id,
                    &text,
                    route,
                    &request_id,
                    retry_tail.as_ref(),
                )
            } else {
                self.db
                    .create_agent_turn_with_route(&message, &text, route, &request_id, None)
            }
        };
        let persisted = persisted.and_then(|launch| {
            if let Some(id) = &workflow_run {
                if launch.reused || launch.status == "awaiting_user_input" {
                    return Ok(launch);
                }
                let binding = if continuation.is_some() {
                    self.db.resume_bound_workflow_run(id, &launch.run_id)
                } else {
                    self.db
                        .start_workflow_automation_run(id, &launch.run_id, None)
                        .map(|_| ())
                };
                if let Err(error) = binding {
                    self.db.finish_agent_task_run(
                        &launch.run_id,
                        "failed",
                        None,
                        Some(&error.to_string()),
                        None,
                    )?;
                    return Err(error);
                }
            }
            Ok(launch)
        });
        let launch = match persisted {
            Ok(launch) => launch,
            Err(error) => {
                host.end(channel, first_foreground).await;
                return Err(err(error));
            }
        };
        if launch.reused || launch.status == "awaiting_user_input" {
            host.end(channel, first_foreground).await;
            return serde_json::to_value(launch).map_err(err);
        }
        let (steering, receiver) = mpsc::unbounded_channel();
        let mut tools = ToolRegistry::new()
            .with_computer_use_mode(if options.fast_mode {
                app_config.computer_use_mode
            } else {
                nexa_core::app_settings::ComputerUseMode::Standard
            })
            .with_workspace(Some(self.workspace.clone()))
            .with_web_account_keys(host.web_account_keys());
        tools.register(Box::new(self.skills.clone()));
        tools.register(Box::new(FileTool));
        tools.register(Box::new(ListDirTool));
        tools.register(Box::new(nexa_core::portable_workspace::PocketSearch));
        tools.register(Box::new(nexa_core::tools::search_tool::SearchTool));
        tools.register(Box::new(nexa_core::tools::update_plan_tool::UpdatePlanTool));
        if workflow_run.is_none() {
            tools.register(Box::new(
                nexa_core::tools::conversation_goal_tool::GetGoalTool,
            ));
            tools.register(Box::new(
                nexa_core::tools::conversation_goal_tool::UpdateGoalTool,
            ));
            tools.register(Box::new(
                nexa_core::tools::record_verification_tool::RecordVerificationTool,
            ));
            tools.register(Box::new(
                nexa_core::tools::scratchpad_tool::UpdateScratchpadTool,
            ));
        }
        tools.register(Box::new(
            nexa_core::tools::request_user_input_tool::RequestUserInputTool,
        ));
        tools.register(Box::new(
            nexa_core::tools::search_files_tool::SearchFilesTool,
        ));
        tools.register(Box::new(nexa_core::tools::appearance_tool::AppearanceTool));
        tools.register(Box::new(CreateFileTool));
        tools.register(Box::new(EditFileTool));
        if let Some(app) = host.app() {
            tools.register(Box::new(
                nexa_core::tools::phone_control_tool::PhoneControlTool(Arc::new(
                    PhoneHost::new(
                        app.clone(),
                        self.control_lane.clone(),
                        control_session.clone(),
                    )
                    .for_control(options.fast_mode, &text),
                )),
            ));
        }
        use nexa_core::tools::context_history_tool::ContextHistoryTool;
        tools.register(Box::new(ContextHistoryTool::default()));
        tools.register(Box::new(WebSearchTool));
        tools.register(Box::new(FetchUrlTool));
        tools.register(Box::new(WebResearchContextTool));
        if let Some(allowed) = &execution_tools {
            tools = tools.filtered(allowed);
        } else {
            tools.register(Box::new(
                nexa_core::tools::automation_tool::AutomationTool::phone(),
            ));
        }
        if options.fast_mode {
            tools = tools.filtered(&["phone_control".into()]);
        } else if app_config.experimental_code_mode {
            ContextHistoryTool::enable_code_mode(&mut tools);
        }
        let capabilities = assembler.assemble_available_tool_registry(tools);
        let contract = nexa_core::llm::model_contract::resolve_configured_model_contract(
            provider_type,
            saved.base_url.as_deref(),
            &saved.model,
        );
        let context_window = match &context_policy {
            Some(policy) => policy.context_window,
            None => saved.context_window.and_then(|value| value.try_into().ok()),
        };
        let mut config = AgentConfig {
            system_prompt: nexa_core::agent::build_system_prompt(Some(&conversation_prompt), &[]),
            volatile_system_sections: if workflow_run.is_none() {
                let goal = nexa_core::conversation::goal::build_conversation_goal_prompt_section(
                    &self.db,
                    &conversation.id,
                    !options.execution_mode.is_plan(),
                );
                (!goal.is_empty()).then_some(goal).into_iter().collect()
            } else {
                Vec::new()
            },
            native_search_plan:
                nexa_core::llm::native_search::NativeSearchPlan::resolve_with_engine(
                    web.execution_mode,
                    provider_type,
                    saved.base_url.as_deref(),
                    &saved.model,
                    web.provider_native_engine,
                ),
            context_management_mode: nexa_core::context_history::ContextManagementMode::Seamless,
            model: Some(settings.model.clone()),
            provider_type: Some(provider_type),
            temperature: saved.temperature.map(|value| value as f32),
            context_window,
            context_window_resolution: Some(contract.context_window(context_window)),
            auto_compact_percent: context_policy
                .as_ref()
                .and_then(|policy| policy.auto_compact_percent),
            catalog_limits_authoritative: Some(contract.catalog_authoritative),
            resolved_catalog_limits: contract.catalog_limits(),
            reasoning_enabled: saved.reasoning_enabled,
            thinking_budget: saved
                .thinking_budget
                .and_then(|value| value.try_into().ok()),
            service_tier: saved.service_tier,
            reasoning_effort: saved
                .reasoning_effort
                .as_deref()
                .and_then(|value| {
                    nexa_core::llm::ReasoningEffort::from_provider_wire(
                        provider_type,
                        saved.base_url.as_deref(),
                        value,
                    )
                })
                .or_else(|| {
                    context_policy.as_ref()?.reasoning_fallback(
                        provider_type,
                        saved.base_url.as_deref(),
                        &settings.model,
                    )
                }),
            require_tool_confirmation: true,
            tool_approval_mode: options.tool_approval_mode,
            execution_mode: options.execution_mode,
            ..Default::default()
        };
        if execution_tools
            .as_ref()
            .is_some_and(|allowed| !allowed.iter().any(|name| name == "web_search"))
        {
            config.native_search_plan = Default::default();
        }
        if options.fast_mode {
            config.request_kind = nexa_core::agent::AgentRequestKind::FastComputerUse {
                minimum_reasoning: nexa_core::agent::fast_minimum_reasoning(
                    &text,
                    options.control_reasoning,
                    options.adaptive,
                ),
            };
            config.fast_instruction_only = nexa_core::nexa_mode::restrict_gestures(&text);
            config.system_prompt = nexa_core::agent::FAST_PHONE_PROMPT.into();
            config.volatile_system_sections.clear();
            config.native_search_plan = Default::default();
        } else {
            config.volatile_system_sections.push(format!("You run on the user's Android phone. Files are confined to {}. Only advertise the registered tools. Use computer_use with target.kind=phone and target.device_id=local for Android accessibility. The user must explicitly enable accessibility. Use the current observation and package for targeted input, then verify the result. Ask in chat when more user input is needed.", self.workspace.roots[0]));
        }
        if !options.fast_mode {
            config
                .volatile_system_sections
                .push(options.tool_approval_mode.prompt_guidance().into());
        }
        let runtime = self.clone();
        let approval_runtime = self.clone();
        let confirmation_runtime = self.clone();
        let approve_chat = conversation.id.clone();
        let confirm_chat = approve_chat.clone();
        let approve_token = token.clone();
        let confirm_token = token.clone();
        let approve_app = host.app().cloned();
        let confirm_app = host.app().cloned();
        let has_skill_tool = capabilities.tools.contains("manage_skill");
        let skills = if options.fast_mode {
            Vec::new()
        } else {
            self.skills
                .catalog(&self.db)
                .unwrap_or_default()
                .into_iter()
                .filter(|skill| {
                    skill.enabled
                        && (has_skill_tool || skill.canonical_name == "visual-explanations")
                })
                .collect::<Vec<_>>()
        };
        let visual_skills = skills
            .iter()
            .filter(|skill| skill.canonical_name == "visual-explanations")
            .cloned()
            .collect();
        let mut loaded_skills = nexa_core::skills::select_skills_from_pool(visual_skills, &text, 1);
        for skill in &mut loaded_skills {
            // Preserve rendering guidance even for scheduled runs with a restricted tool list.
            for reference in ["references/structured-ui.md", "references/html.md"] {
                if let Some(resource) = skill
                    .resource_bundle
                    .iter()
                    .find(|resource| resource.path == reference)
                {
                    skill.content.push_str(&format!(
                        "\n\n## Included reference: {reference}\n{}",
                        resource.content
                    ));
                }
            }
        }
        let mut session = ExecutorAgentSession::new(
            AgentSessionConfig {
                session_id: conversation.id.clone(),
                conversation_id: Some(conversation.id.clone()),
                task_run_id: Some(launch.run_id.clone()),
                host_surface: RuntimeHostSurface::Mobile,
                package_context: capabilities.package_context,
                model: Some(settings.model.clone()),
                ..Default::default()
            },
            provider,
            capabilities.tools,
            config,
            self.db.clone(),
        )
        .with_history(history, launch.user_message_sort_order + 1)
        .with_skills_override(skills)
        .with_auto_loaded_skills_override(loaded_skills)
        .with_event_outboxes(self.outboxes.clone())
        .with_cancel_token(token.clone())
        .with_steering_receiver(receiver)
        .with_approval_callback(Arc::new(move |request| {
            let runtime = approval_runtime.clone();
            let app = approve_app.clone();
            let chat = approve_chat.clone();
            let cancel = approve_token.clone();
            Box::pin(async move {
                match app {
                    Some(app) => runtime.approve(&app, &chat, request, &cancel).await,
                    None => ApprovalDecision::Deny,
                }
            })
        }))
        .with_confirmation_callback(Arc::new(move |message| {
            let runtime = confirmation_runtime.clone();
            let app = confirm_app.clone();
            let chat = confirm_chat.clone();
            let cancel = confirm_token.clone();
            Box::pin(async move {
                let request = ApprovalRequest::new(
                    uuid::Uuid::new_v4().to_string(),
                    "phone_task",
                    &json!({}),
                    nexa_core::approval::ApprovalRisk::High,
                    message,
                );
                match app {
                    Some(app) => {
                        runtime.approve(&app, &chat, request, &cancel).await
                            == ApprovalDecision::AllowOnce
                    }
                    None => false,
                }
            })
        }));
        if options.fast_mode || scheduled_tools.is_some() {
            session = session.with_source_scope_override(vec![]);
        }
        let launch_result = serde_json::to_value(&launch).map_err(err)?;
        let guidance = options.fast_mode && nexa_core::nexa_mode::guidance_only(&text);
        let mut turn_input = AgentTurnInput::text(text);
        turn_input.mode = options.execution_mode;
        turn_input.attachments = message
            .image_attachments
            .unwrap_or_default()
            .into_iter()
            .map(|image| AgentTurnAttachment {
                id: image
                    .attachment_id
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                kind: Some("image".into()),
                path: None,
                mime_type: Some(image.media_type),
                base64_data: Some(image.base64_data),
            })
            .collect();
        self.active.lock().await.insert(
            conversation.id.clone(),
            ActivePhoneTurn {
                foreground: host.app().is_some(),
                run_id: launch.run_id.clone(),
                cancel: token,
                steering,
            },
        );
        tokio::spawn(async move {
            let result = session.start_turn(turn_input).await;
            if let Err(error) = result {
                if let Ok(outbox) = runtime
                    .outboxes
                    .open(&conversation.id, &launch.run_id)
                    .await
                {
                    let _ = outbox
                        .submit_wait(AgentRunEvent::terminal_error(
                            &launch.run_id,
                            Some(&launch.turn_id),
                            0,
                            "Phone task failed",
                            "failed",
                            Some(&json!({"error":error.to_string()})),
                        ))
                        .await;
                    let _ = outbox.wait_for_terminal_commit().await;
                }
            }
            drop(session);
            let completed = runtime.db.get_agent_task_run(&launch.run_id);
            let admission = runtime.admission.lock().await;
            let (finished, last) = {
                let mut active = runtime.active.lock().await;
                let finished = active.remove(&conversation.id);
                (finished, !active.values().any(|turn| turn.foreground))
            };
            // The result is already committed. Keep only the non-interactive
            // guide and the OS Stop channel alive briefly. A fresh launch
            // invalidates this lease before receiving any input authority.
            let mut keep_display = false;
            if last
                && guidance
                && channel.is_some()
                && finished
                    .as_ref()
                    .is_some_and(|a| a.run_id == launch.run_id && !a.cancel.is_cancelled())
                && completed.as_ref().is_ok_and(|r| r.status == "completed")
            {
                if let Some(app) = host.app().cloned() {
                    let lease = uuid::Uuid::new_v4().to_string();
                    keep_display = platform::call(&app, "holdPhoneGuide", json!({"lease":lease}))
                        .await
                        .is_ok_and(|value| value["held"] == true);
                    if keep_display {
                        let state = runtime.clone();
                        tokio::spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(2600)).await;
                            // Serialize teardown against start, including the
                            // Android service's asynchronous onDestroy.
                            let _admission = state.admission.lock().await;
                            let _ = platform::call(
                                &app,
                                "taskService",
                                json!({"active":false,"releaseGuide":lease}),
                            )
                            .await;
                        });
                    }
                }
            }
            if !last {
                if let Some(app) = host.app() {
                    let _ = platform::call(
                        app,
                        "releasePhoneControl",
                        json!({"session":control_session}),
                    )
                    .await;
                }
            }
            host.end(channel, last && !keep_display).await;
            drop(admission);
            let result = if let Ok(run) = completed {
                if let Some(id) = &workflow_run {
                    if let Err(error) = runtime.db.transition_workflow_automation_run(
                        id,
                        &run.status,
                        run.error_message.as_deref(),
                    ) {
                        eprintln!("Failed to project phone schedule completion: {error}");
                    }
                }
                json!({"status":run.status,"conversationId":conversation.id,"runId":run.id})
            } else {
                json!({"status":"error","conversationId":conversation.id,"runId":launch.run_id})
            };
            let app = host.app().cloned();
            host.finish(result).await;

            if let Some(ui) = host::ui() {
                let _ = ui.emit("mobile:refresh", ());
            }
            let Some(app) = app else { return };
            runtime.arm_schedule(&app).await;
            // Title work must not hold task admission or delay the final answer.
            // The guarded DB update preserves manual titles and prevents a late
            // completion from renaming an already titled conversation.
            if options.fast_mode {
                return;
            }
            if conversation.initial_auto_title_pending && conversation.title.trim().is_empty() {
                if let Ok(messages) = runtime.db.get_messages(&conversation.id) {
                    if let Some(context) =
                        nexa_core::conversation::build_title_generation_context(&messages)
                    {
                        let generated = match connections::provider_config(&saved)
                            .and_then(|config| create_provider(config).map_err(err))
                        {
                            Ok(provider) => {
                                nexa_core::conversation::generate_title_with_usage(
                                    provider.as_ref(),
                                    &settings.model,
                                    Some(provider_type),
                                    &context,
                                )
                                .await
                            }
                            Err(_) => nexa_core::conversation::TitleGenerationResult {
                                title: nexa_core::conversation::fallback_title(
                                    &context.fallback_message,
                                ),
                                usage: None,
                            },
                        };
                        if let Some(usage) = generated.usage.as_ref() {
                            let provider_id =
                                nexa_core::usage_analytics::provider_type_id(Some(provider_type));
                            let (estimated_cost_micros, currency, pricing_version) =
                                nexa_core::usage_analytics::usage_cost_metadata(Some(
                                    provider_type,
                                ));
                            let raw = serde_json::to_value(usage).unwrap_or_else(|_| json!({}));
                            let _ = runtime.db.record_ai_usage(
                                &nexa_core::usage_analytics::AiUsageRecordInput {
                                    invocation_id: &format!(
                                        "title:{}:{}",
                                        conversation.id, launch.run_id
                                    ),
                                    occurred_at: None,
                                    provider_id,
                                    provider_type: provider_id,
                                    model_id: &settings.model,
                                    raw_model_id: Some(&settings.model),
                                    modality: "language_model",
                                    operation_kind: "conversation_title",
                                    conversation_id: Some(&conversation.id),
                                    turn_id: None,
                                    run_id: None,
                                    subtask_run_id: None,
                                    project_id: None,
                                    prompt_tokens: u64::from(usage.prompt_tokens),
                                    completion_tokens: u64::from(usage.completion_tokens),
                                    thinking_tokens: u64::from(usage.thinking_tokens.unwrap_or(0)),
                                    total_tokens: u64::from(usage.total_tokens.max(
                                        usage.prompt_tokens.saturating_add(usage.completion_tokens),
                                    )),
                                    cache_read_tokens: u64::from(
                                        usage.cache_read_tokens.unwrap_or(0),
                                    ),
                                    cache_miss_tokens: u64::from(
                                        usage.cache_miss_tokens.unwrap_or(0),
                                    ),
                                    cache_creation_tokens: u64::from(
                                        usage.cache_creation_tokens.unwrap_or(0),
                                    ),
                                    usage_source: "provider",
                                    request_status: "success",
                                    latency_ms: None,
                                    time_to_first_token_ms: None,
                                    upstream_provider_id: None,
                                    cache_outcome_reason: None,
                                    estimated_cost_micros,
                                    currency,
                                    pricing_version,
                                    provider_raw: &raw,
                                },
                            );
                        }
                        if runtime
                            .db
                            .update_conversation_title(&conversation.id, &generated.title)
                            .is_ok()
                        {
                            let _ = app.emit("mobile:conversations", ());
                        }
                    }
                }
            }
        });
        Ok(launch_result)
    }

    async fn approve(
        &self,
        app: &AppHandle,
        conversation_id: &str,
        request: ApprovalRequest,
        cancel: &CancellationToken,
    ) -> ApprovalDecision {
        let (tx, rx) = oneshot::channel();
        let id = request.id.clone();
        let has_choices = !request.choices.is_empty();
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                id.clone(),
                PendingPhoneApproval {
                    conversation_id: conversation_id.to_owned(),
                    request,
                    sender: tx,
                },
            );
        let wait = PhoneApprovalWait {
            runtime: self,
            app,
            id: &id,
        };
        let _ = app.emit("mobile:refresh", ());
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => ApprovalDecision::Deny,
            result = rx => result.unwrap_or(ApprovalDecision::Deny),
            result = platform::call(app,"approval",json!({"id":id,"conversationId":conversation_id,"hasChoices":has_choices})) => {
                if !has_choices && result.is_ok_and(|v|v["allow"] == true) { ApprovalDecision::AllowOnce } else { ApprovalDecision::Deny }
            }
        };
        drop(wait);
        if result == ApprovalDecision::AllowOnce {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
        result
    }

    pub async fn respond(&self, id: &str, decision: ApprovalDecision) -> Result<(), String> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let request = pending
            .get(id)
            .ok_or("This approval is no longer pending.")?;
        match decision {
            ApprovalDecision::SelectOption(index)
                if (index as usize) < request.request.choices.len() => {}
            ApprovalDecision::AllowOnce if request.request.choices.is_empty() => {}
            ApprovalDecision::Deny => {}
            _ => return Err("Choose one of the available approval options.".into()),
        }
        let approval = pending
            .remove(id)
            .ok_or("This approval is no longer pending.")?;
        approval
            .sender
            .send(decision)
            .map_err(|_| "This task has ended.".into())
    }

    pub async fn steer(
        &self,
        conversation_id: &str,
        run_id: &str,
        message: &str,
    ) -> Result<(), String> {
        let message = message.trim();
        if message.is_empty() {
            return Err("Enter a nonempty steering message.".into());
        }
        let active = self.active_for_control(conversation_id).await;
        let turn = active
            .get(conversation_id)
            .filter(|turn| turn.run_id == run_id && !turn.cancel.is_cancelled())
            .ok_or("This run is no longer accepting instructions.")?;
        turn.steering
            .send(AgentSteeringMessage::text(message))
            .map_err(|_| "This run is no longer accepting instructions.".into())
    }

    pub async fn stop(&self, conversation_id: &str, run_id: Option<&str>) -> Result<(), String> {
        if let Some(turn) = self
            .active_for_control(conversation_id)
            .await
            .get(conversation_id)
        {
            if run_id.is_some_and(|id| id != turn.run_id) {
                return Err("The active task has changed. Refresh before stopping it.".into());
            }
            turn.cancel.cancel();
        }
        Ok(())
    }

    pub fn create(
        &self,
        connection: &nexa_core::connection_sync::SharedModelConnection,
        duplex_owner: Option<&str>,
    ) -> Result<Value, String> {
        serde_json::to_value(
            self.db
                .create_remote_routed_conversation(
                    &connection.provider,
                    &connection.id,
                    &TurnModelSelection::from(connection),
                    duplex_owner,
                )
                .map_err(err)?,
        )
        .map_err(err)
    }
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}
