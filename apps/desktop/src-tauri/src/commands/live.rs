//! Desktop and authenticated remote clients share this application service.
use super::{
    db_config_to_provider_config, provider_type_for_config, realtime_transcription::*, AppState,
    DbAgentConfig,
};
use nexa_core::{
    live_analysis::*,
    llm::{create_provider, CompletionRequest},
    realtime_transcription::{
        start_realtime_session, MeetingAsrCatalog, MeetingAsrChoice, MeetingAsrSelection,
        RealtimeEventSink,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tauri::{AppHandle, Manager, State};

#[derive(Clone, Default)]
pub struct LiveState {
    pub manager: LiveSessionManager,
    fast: Arc<Mutex<Option<fast::Active>>>,
    bindings: Arc<Mutex<HashMap<String, Arc<LiveAsr>>>>,
}

struct LiveAsr {
    id: String,
    finishing: Arc<AtomicBool>,
    stop: tokio::sync::Mutex<()>,
}

struct PendingLiveStart {
    manager: LiveSessionManager,
    owner: String,
    id: String,
    armed: bool,
}
impl Drop for PendingLiveStart {
    fn drop(&mut self) {
        if self.armed {
            self.manager
                .fail(&self.owner, &self.id, "Live capture start was cancelled");
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveConnection {
    computer_use_mode: nexa_core::app_settings::ComputerUseMode,
    id: String,
    name: String,
    model: String,
    is_default: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    external_agent: bool,
    native_protocols: Vec<NativeLiveProtocol>,
    duplex_models: std::collections::BTreeMap<NativeLiveProtocol, Vec<&'static str>>,
    duplex_voices: DuplexVoiceCatalog,
    duplex_only: bool,
    tool_models: Vec<&'static str>,
    session_delegation_models: Vec<&'static str>,
    session_delegation_handler: &'static str,
    audio_only_models: Vec<&'static str>,
    voice_conversation: bool,
    vision: &'static str,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartLiveRequest {
    pub asr: Option<MeetingAsrSelection>,
    pub meeting: Option<MeetingSettings>,
    pub conversation_id: Option<String>,
    pub connection_id: String,
    pub model_selection: Option<nexa_core::conversation::TurnModelSelection>,
    pub protocol: Option<NativeLiveProtocol>,
    pub native_model: Option<String>,
    pub voice: Option<String>,
    pub native_endpoint: Option<String>,
    pub microphone: bool,
    #[serde(default)]
    pub voice_conversation: bool,
    #[serde(default)]
    pub chat_tools: bool,
    #[serde(default)]
    pub agent_mode: Option<VoiceAgentMode>,
    pub images: bool,
    pub purpose: String,
    pub interval_seconds: u64,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VoiceAgentMode {
    execution_mode: nexa_core::agent::AgentExecutionMode,
    #[serde(default)]
    power_mode: nexa_core::agent::power_mode::AgentPowerMode,
    #[serde(default)]
    collaboration_mode: nexa_core::mixture_of_agents::AgentCollaborationMode,
}

mod direct;
mod fast;
pub use fast::*;

struct DesktopLiveTools {
    direct: direct::VoiceDirect,
    browser_scope: Option<String>,
    app: AppHandle,
    conversation: String,
    session_key: uuid::Uuid,
    runs: Mutex<HashMap<String, LiveTaskStatus>>,
    mode: VoiceAgentMode,
    local: LocalLiveTools,
}

impl DesktopLiveTools {
    fn new(
        app: &AppHandle,
        conversation: &str,
        mode: VoiceAgentMode,
        route: direct::Route,
    ) -> Result<Self, String> {
        Ok(Self {
            direct: direct::VoiceDirect::new(app, mode.execution_mode, route)?,
            browser_scope: None,
            app: app.clone(),
            conversation: conversation.to_owned(),
            session_key: uuid::Uuid::new_v4(),
            runs: Mutex::new(HashMap::new()),
            mode,
            local: LocalLiveTools::new(app.state::<AppState>().db.clone(), conversation.to_owned()),
        })
    }
}

fn desktop_voice_definitions(
    mut definitions: Vec<nexa_core::llm::ToolDefinition>,
) -> Vec<nexa_core::llm::ToolDefinition> {
    definitions.push(nexa_core::llm::ToolDefinition {
            name: "delegate_agent_task".into(),
            description: "Start a durable task for the caller's latest spoken or typed request in this chat. The host supplies the request and returns a run ID. The chat handles approvals.".into(),
            parameters: serde_json::json!({"type":"object","properties":{}}),
        });
    definitions
}

#[async_trait::async_trait]
impl LiveToolBridge for DesktopLiveTools {
    fn delegate_session_task(
        &self,
        id: String,
        speech: String,
    ) -> Option<futures::future::BoxFuture<'_, Result<String, String>>> {
        Some(Box::pin(async move { self.delegate(&id, &speech).await }))
    }

    fn definitions(&self) -> Vec<nexa_core::llm::ToolDefinition> {
        let mut defs = self.local.definitions();
        defs.extend(self.direct.definitions());
        desktop_voice_definitions(defs)
    }

    fn background_updates(
        &self,
    ) -> Option<futures::future::BoxFuture<'_, Vec<(String, LiveTaskStatus)>>> {
        let ids: Vec<_> = self
            .runs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect();
        if ids.is_empty() {
            return None;
        }
        Some(Box::pin(async move {
            let conversation = self.conversation.clone();
            let result = self
                .app
                .state::<AppState>()
                .db_executor
                .read(move |db| {
                    ids.into_iter()
                        .map(|id| Ok((id.clone(), db.live_task_status(&conversation, &id)?)))
                        .collect::<Result<Vec<_>, nexa_core::error::CoreError>>()
                })
                .await;
            let Ok(states) = result else {
                return Vec::new();
            };
            let mut runs = self.runs.lock().unwrap_or_else(|e| e.into_inner());
            let mut notices = Vec::new();
            for (id, state) in states.value {
                let Some(state) = state else {
                    runs.remove(&id);
                    continue;
                };
                if runs.get(&id) != Some(&state) {
                    notices.push((id.clone(), state));
                }
                if state.terminal() {
                    runs.remove(&id);
                } else {
                    runs.insert(id, state);
                }
            }
            notices
        }))
    }

    async fn execute_for_speech(
        &self,
        call_id: &str,
        name: &str,
        args: serde_json::Value,
        speech: Option<(String, String)>,
    ) -> Result<String, String> {
        if self.direct.contains(name) {
            self.direct.execute(self, call_id, name, args, speech).await
        } else if name == "delegate_agent_task" {
            let (_, prompt) =
                speech.ok_or("Please describe the task before delegating it to the chat agent")?;
            self.delegate(call_id, &prompt).await
        } else {
            self.local
                .execute_for_speech(call_id, name, args, speech)
                .await
        }
    }

    async fn execute(
        &self,
        call_id: &str,
        name: &str,
        args: serde_json::Value,
    ) -> Result<String, String> {
        self.local.execute(call_id, name, args).await
    }
}

impl DesktopLiveTools {
    async fn delegate(&self, call_id: &str, speech: &str) -> Result<String, String> {
        let goal = speech.trim();
        if goal.is_empty() {
            return Err("The requested task is empty".into());
        }
        let id = self.conversation.clone();
        let (connection, selection) = self
            .app
            .state::<AppState>()
            .db_executor
            .read(move |db| db.live_delegation_route(&id))
            .await
            .map_err(|e| e.to_string())?
            .value;
        let request = serde_json::from_value(serde_json::json!({
            "conversationId":self.conversation,"message":goal,"agentConfigId":connection,
            "modelSelection":selection,
            "idempotencyKey":format!("live-{}-{}", self.session_key, blake3::hash(call_id.as_bytes()).to_hex()),
            "executionMode":self.mode.execution_mode,"powerMode":self.mode.power_mode,"collaborationMode":self.mode.collaboration_mode
        })).map_err(|e| e.to_string())?;
        let handle = super::agent_chat_cmd(
            self.app.state(),
            self.app.state(),
            self.app.state(),
            self.app.state(),
            self.app.state(),
            self.app.state(),
            self.app.clone(),
            request,
        )
        .await?;
        self.runs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(handle.run_id.clone(), LiveTaskStatus::Running);
        Ok(serde_json::json!({"status":"accepted","runId":handle.run_id}).to_string())
    }
}

fn connection(config: &DbAgentConfig) -> LiveConnection {
    let provider = provider_type_for_config(config);
    let duplex_models = NativeLiveProtocol::duplex_catalog(
        provider,
        config.base_url.as_deref(),
        !config.api_key.trim().is_empty(),
    );
    let endpoint = nexa_core::model_catalog::resolve_builtin_endpoint_id(
        "text",
        &config.provider,
        config.base_url.as_deref(),
    );
    let vision = endpoint
        .and_then(|endpoint| {
            nexa_core::model_catalog::builtin_catalog()
                .ok()
                .and_then(|catalog| {
                    catalog
                        .models
                        .iter()
                        .find(|model| {
                            model.endpoint_ids.contains(&endpoint)
                                && (model.id == config.model
                                    || model.aliases.contains(&config.model))
                        })
                        .map(|model| model.capabilities.vision)
                })
        })
        .map(|vision| if vision { "supported" } else { "unsupported" })
        .unwrap_or("unknown");
    LiveConnection {
        computer_use_mode: Default::default(),
        id: config.id.clone(),
        name: config.name.clone(),
        model: config.model.clone(),
        is_default: config.is_default,
        external_agent: nexa_core::external_agent::preset(&config.provider).is_some(),
        voice_conversation: !duplex_models.is_empty(),
        native_protocols: duplex_models.keys().copied().collect(),
        duplex_only: config.id.starts_with(VOICE_ACCOUNT_PREFIX),
        session_delegation_handler: "host",
        session_delegation_models: duplex_models
            .iter()
            .flat_map(|(protocol, models)| {
                models
                    .iter()
                    .copied()
                    .filter(move |model| protocol.supports_session_delegation(model))
            })
            .collect(),
        tool_models: duplex_models
            .iter()
            .flat_map(|(protocol, models)| {
                models
                    .iter()
                    .copied()
                    .filter(move |model| protocol.supports_function_tools(model))
            })
            .collect(),
        audio_only_models: duplex_models
            .iter()
            .flat_map(|(protocol, models)| {
                models
                    .iter()
                    .copied()
                    .filter(move |model| protocol.is_voice_only(model))
            })
            .collect(),
        duplex_voices: duplex_voice_catalog(&duplex_models, config.base_url.as_deref()),
        duplex_models,
        vision,
    }
}

pub async fn connections(app: &AppHandle) -> Result<Vec<LiveConnection>, String> {
    app.state::<AppState>()
        .db_executor
        .read(saved_connections)
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}

async fn asr_catalog(app: &AppHandle) -> Result<MeetingAsrCatalog, String> {
    app.state::<AppState>()
        .db_executor
        .write(|db| {
            let mut catalog =
                MeetingAsrCatalog::new(Some(db.load_speech_app_config()?.speech_to_text));
            for cfg in db.list_agent_configs()? {
                catalog.account(
                    &cfg.id,
                    &cfg.name,
                    &cfg.provider,
                    cfg.base_url.as_deref(),
                    &cfg.api_key,
                );
            }
            Ok(catalog)
        })
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn meeting_asr_choices_cmd(app: AppHandle) -> Result<Vec<MeetingAsrChoice>, String> {
    Ok(asr_catalog(&app).await?.choices(None))
}

fn saved_connections(
    db: &nexa_core::db::Database,
) -> Result<Vec<LiveConnection>, nexa_core::error::CoreError> {
    let computer_use_mode = db.load_computer_use_mode()?;
    let mut configs = db.list_agent_configs()?;
    configs.extend(db.dedicated_voice_connections()?);
    Ok(configs
        .iter()
        .filter(|config| {
            crate::agent_runtime::AgentRuntimeKind::from_provider(&config.provider).is_none()
        })
        .map(|config| LiveConnection {
            computer_use_mode,
            ..connection(config)
        })
        .collect())
}

async fn config(app: &AppHandle, id: &str) -> Result<DbAgentConfig, String> {
    let id = id.to_owned();
    app.state::<AppState>()
        .db_executor
        .read(move |db| db.get_agent_config(&id))
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}

fn request(config: &DbAgentConfig) -> CompletionRequest {
    CompletionRequest {
        model: config.model.clone(),
        temperature: config.temperature.map(|n| n as f32),
        max_tokens: config.max_tokens.and_then(|n| u32::try_from(n).ok()),
        provider_type: Some(provider_type_for_config(config)),
        reasoning_enabled: config.reasoning_enabled,
        thinking_budget: config.thinking_budget.and_then(|n| u32::try_from(n).ok()),
        reasoning_effort: config
            .reasoning_effort
            .as_deref()
            .and_then(|v| serde_json::from_value(serde_json::json!(v)).ok()),
        parallel_tool_calls: false,
        ..Default::default()
    }
}

pub async fn start(
    app: &AppHandle,
    owner: &str,
    input: StartLiveRequest,
) -> Result<LiveSnapshot, String> {
    if !input.microphone && !input.images {
        return Err("Choose microphone, camera, or screen input".into());
    }
    if input.voice_conversation && (input.protocol.is_none() || !input.microphone) {
        return Err("Voice conversation requires a native Live protocol and microphone".into());
    }
    if input.chat_tools && input.conversation_id.is_none() {
        return Err("Chat tools require a bound conversation".into());
    }
    let history = if let Some(id) = input.conversation_id.clone() {
        if !input.voice_conversation {
            return Err("A chat can only be attached to a voice conversation".into());
        }
        let remote = owner != "desktop";
        app.state::<AppState>()
            .db_executor
            .read(move |db| db.duplex_history(&id, remote))
            .await
            .map_err(|e| e.to_string())?
            .value
    } else {
        DuplexHistory::default()
    };
    let saved = if input.protocol.is_some() {
        let connection_id = input.connection_id.clone();
        app.state::<AppState>()
            .db_executor
            .read(move |db| db.get_live_connection(&connection_id))
            .await
            .map_err(|e| e.to_string())?
            .value
    } else {
        config(app, &input.connection_id).await?
    };
    let cfg = input
        .model_selection
        .as_ref()
        .map(|selection| selection.apply(&saved))
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or(saved);
    if crate::agent_runtime::AgentRuntimeKind::from_provider(&cfg.provider).is_some() {
        return Err("Live requires an API connection. You can hand the resulting record to a subscription agent in chat.".into());
    }
    let available = connection(&cfg);
    let mut rate = 24_000;
    let mut speech = None;
    if input.asr.is_some()
        && (input.meeting.is_none() || input.protocol.is_some() || !input.microphone)
    {
        return Err("A separate ASR selection requires a streaming microphone meeting.".into());
    }
    let route = if let Some(protocol) = input.protocol {
        if !available.native_protocols.contains(&protocol) {
            return Err(
                "This connection does not provide the selected native Live protocol".into(),
            );
        }
        if protocol.requires_microphone() && !input.microphone {
            return Err("Qwen native Live requires microphone input".into());
        }
        let model = input
            .native_model
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .unwrap_or_else(|| protocol.default_model_for_connection(cfg.base_url.as_deref()));
        if protocol.is_translation(model)
            && (!input.microphone || input.images || input.meeting.is_none())
        {
            return Err("Live translation requires a microphone-only meeting.".into());
        }
        if protocol.is_voice_only(model) && input.images {
            return Err("The selected voice model does not support camera or screen input".into());
        }
        if input.voice_conversation
            && !available
                .duplex_models
                .get(&protocol)
                .is_some_and(|models| models.contains(&model))
        {
            return Err("Choose an available duplex model for this connection".into());
        }
        LiveRoute::Native(NativeLiveConfig {
            protocol,
            model: model.into(),
            api_key: cfg.api_key,
            base_url: protocol
                .connection_endpoint(cfg.base_url.as_deref(), input.native_endpoint.as_deref())?,
        })
    } else {
        if input.images && available.vision == "unsupported" {
            return Err("Choose a vision model for camera or screen analysis".into());
        }
        if input.microphone {
            let (stt, hz) = asr_catalog(app).await?.resolve(input.asr.as_ref(), None)?;
            rate = hz;
            speech = Some(stt);
        }
        LiveRoute::Incremental {
            provider: create_provider(db_config_to_provider_config(&cfg, Some(90)))
                .map_err(|e| e.to_string())?
                .into(),
            request: request(&cfg),
        }
    };
    let tool_bridge = match (&input.conversation_id, &route) {
        (Some(conversation), LiveRoute::Native(config))
            if input.chat_tools
                && (config.protocol.supports_function_tools(&config.model)
                    || config.protocol.supports_session_delegation(&config.model)) =>
        {
            let mode = input.agent_mode.unwrap_or(VoiceAgentMode {
                execution_mode: nexa_core::agent::AgentExecutionMode::Plan,
                power_mode: Default::default(),
                collaboration_mode: Default::default(),
            });
            Some(Arc::new(DesktopLiveTools::new(
                app,
                conversation,
                mode,
                direct::Route::Conversation {
                    visual: input.images,
                },
            )?) as Arc<dyn LiveToolBridge>)
        }
        _ => None,
    };
    let live = app.state::<LiveState>();
    let snapshot = live.manager.start(
        owner,
        route,
        LiveOptions {
            input_only: false,
            meeting: input.meeting,
            reconnect_translation: false,
            archive_db: Some(app.state::<AppState>().db_executor.clone()),
            history,
            voice: input.voice,
            tool_bridge,
            conversation_id: input.conversation_id.clone(),
            voice_conversation: input.voice_conversation,
            chat_tools: input.chat_tools,
            purpose: input.purpose,
            interval: Duration::from_secs(input.interval_seconds),
            transcription_sample_rate: rate,
        },
    )?;
    let id = snapshot.id.clone();
    let mut pending = PendingLiveStart {
        manager: live.manager.clone(),
        owner: owner.into(),
        id: id.clone(),
        armed: true,
    };
    if let Some(conversation) = input.conversation_id.clone() {
        let remote = owner != "desktop";
        app.state::<AppState>()
            .db_executor
            .write(move |db| db.bind_duplex_chat(&conversation, remote))
            .await
            .map_err(|e| e.to_string())?;
    }
    if let Some(stt) = speech {
        let manager = live.manager.clone();
        let live_id = id.clone();
        let callback_owner = owner.to_owned();
        let finishing = Arc::new(AtomicBool::new(false));
        let draining = finishing.clone();
        let callback: LiveTranscriptCallback = Arc::new(
            move |kind, text, update, utterance, timing| {
                if kind == "reconnecting" {
                    manager.notice(&callback_owner, &live_id, "Reconnecting speech recognition. Unconfirmed audio will be replayed. Speaker labels may change.");
                }
                if let (Some((at_ms, speaker)), Some(text), Some(segment)) =
                    (timing, text, utterance)
                {
                    if let Err(error) = manager.timed_transcript(
                        &callback_owner,
                        &live_id,
                        LiveEntry {
                            id: format!("speech:{segment}"),
                            role: "user".into(),
                            text: text.into(),
                            at_ms,
                            speaker_id: speaker.map(str::to_owned),
                            complete: kind == "final",
                        },
                    ) {
                        manager.fail(&callback_owner, &live_id, &error);
                    }
                    return;
                }
                if (kind == "error" || kind == "closed") && !draining.load(Ordering::Acquire) {
                    manager.fail(
                        &callback_owner,
                        &live_id,
                        "Live speech recognition disconnected; reconnect to continue",
                    );
                }
                if let Some(text) = text.filter(|_| matches!(kind, "interim" | "final")) {
                    if let Err(error) = manager.transcript(
                        &callback_owner,
                        &live_id,
                        &format!("speech:{}", utterance.unwrap_or("current")),
                        text,
                        update == Some("appendDelta"),
                        kind == "final",
                    ) {
                        manager.fail(&callback_owner, &live_id, &error);
                    }
                }
            },
        );
        let asr = match start_realtime_session(
            stt,
            &app.state::<RealtimeTranscriptionState>(),
            RealtimeEventSink {
                frontend: Arc::new(|_| {}),
                live: Some((std::time::Instant::now(), callback)),
            },
        )
        .await
        {
            Ok(id) => id,
            Err(error) => {
                pending.armed = false;
                live.manager.fail(owner, &id, &error);
                return Err(error);
            }
        };
        live.bindings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                id.clone(),
                Arc::new(LiveAsr {
                    id: asr,
                    finishing,
                    stop: Default::default(),
                }),
            );
    }
    let events = live.manager.subscribe(owner, &id)?;
    let app = app.clone();
    let actor_owner = owner.to_string();
    let actor_id = id.clone();
    let manager = live.manager.clone();
    let chat_bound = input.conversation_id.is_some();
    tokio::spawn(async move {
        let db = app.state::<AppState>().db_executor.clone();
        forward_persisted_live_events(
            manager,
            actor_owner.clone(),
            actor_id.clone(),
            chat_bound,
            db,
            events,
            |event| {
                if actor_owner == "desktop" {
                    crate::app_events::emit_app_event(&app, "live:event", event);
                } else if let Some(remote) = app.try_state::<crate::remote::RemoteState>() {
                    remote.publish_live(&actor_owner, event);
                }
            },
        )
        .await;
        cleanup_asr(&app, &actor_id).await;
    });
    pending.armed = false;
    live.manager.snapshot(owner, &id)
}

async fn cleanup_asr(app: &AppHandle, id: &str) {
    let asr = app
        .state::<LiveState>()
        .bindings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(id);
    if let Some(asr) = asr {
        let _ = cancel_realtime_transcription_cmd(asr.id.clone(), app.state()).await;
    }
}

pub async fn audio(app: &AppHandle, owner: &str, id: &str, pcm: Vec<u8>) -> Result<(), String> {
    let live = app.state::<LiveState>();
    let (mode, phase) = live.manager.input_state(owner, id)?;
    if phase.is_terminal() || phase == LivePhase::Stopping {
        return Err("Live session has ended".into());
    }
    if mode == LiveMode::Incremental {
        let asr = live
            .bindings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
            .ok_or("Microphone is not active")?;
        let bytes = pcm.len();
        if asr.finishing.load(Ordering::Acquire) {
            return Err("Live microphone is finishing".into());
        }
        append_live_transcription_audio(&app.state::<RealtimeTranscriptionState>(), &asr.id, pcm)
            .await?;
        live.manager.accept_transcribed_audio(owner, id, bytes)
    } else {
        live.manager.audio(owner, id, pcm)
    }
}

pub async fn stop(app: &AppHandle, owner: &str, id: &str) -> Result<LiveSnapshot, String> {
    let live = app.state::<LiveState>();
    // Validate the device before even looking up another session's ASR binding.
    live.manager.input_state(owner, id)?;
    let binding = live
        .bindings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(id)
        .cloned();
    if let Some(asr) = binding {
        let _guard = asr.stop.lock().await;
        if !asr.finishing.swap(true, Ordering::AcqRel)
            && !live.manager.input_state(owner, id)?.1.is_terminal()
        {
            // Final callbacks own the transcript. Finish only waits for their delivery.
            if let Err(reason) =
                finish_live_transcription(&app.state::<RealtimeTranscriptionState>(), &asr.id).await
            {
                live.manager.notice(
                    owner,
                    id,
                    &format!("{reason}. The last words may be incomplete."),
                );
            }
        }
    }
    let result = live
        .manager
        .stop_and_archive(&app.state::<AppState>().db_executor, owner, id)
        .await;
    cleanup_asr(app, id).await;
    result
}

pub async fn summarize(
    app: &AppHandle,
    owner: &str,
    id: &str,
    connection_id: &str,
    model_selection: Option<nexa_core::conversation::TurnModelSelection>,
) -> Result<LiveRecord, String> {
    let owner = owner.to_owned();
    let id = id.to_owned();
    let read_owner = owner.clone();
    let manager = app.state::<LiveState>().manager.clone();
    let mut record = app
        .state::<AppState>()
        .db_executor
        .read(move |db| manager.record_for_summary(db, &read_owner, &id))
        .await
        .map_err(|e| e.to_string())?
        .value;
    let saved = config(app, connection_id).await?;
    let cfg = model_selection
        .as_ref()
        .map(|selection| selection.apply(&saved))
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or(saved);
    if crate::agent_runtime::AgentRuntimeKind::from_provider(&cfg.provider).is_some() {
        return Err("Live summaries require an API connection. Continue in chat to use a subscription agent.".into());
    }
    let req = request(&cfg);
    let provider = create_provider(db_config_to_provider_config(&cfg, Some(120)))
        .map_err(|e| e.to_string())?;
    summarize_live_record(&mut record, &*provider, req).await?;
    let saved = record.clone();
    app.state::<AppState>()
        .db_executor
        .write(move |db| db.save_live_record(&owner, &saved))
        .await
        .map_err(|e| e.to_string())?;
    Ok(record)
}

#[tauri::command]
pub async fn live_connections_cmd(app: AppHandle) -> Result<Vec<LiveConnection>, String> {
    connections(&app).await
}

pub async fn duplex_preference(app: &AppHandle) -> Result<Option<DuplexPreference>, String> {
    app.state::<AppState>()
        .db_executor
        .read(|db| db.load_duplex_preference())
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn live_duplex_preference_cmd(
    app: AppHandle,
    legacy: Option<DuplexPreference>,
) -> Result<Option<DuplexPreference>, String> {
    if let Some(legacy) = legacy {
        let (saved, imported) = app
            .state::<AppState>()
            .db_executor
            .write(move |db| db.import_legacy_duplex_preference(&legacy))
            .await
            .map(|r| r.value)
            .map_err(|e| e.to_string())?;
        if imported {
            if let Some(remote) = app.try_state::<crate::remote::RemoteState>() {
                remote.publish_duplex_preference_changed();
            }
        }
        return Ok(Some(saved));
    }
    duplex_preference(&app).await
}

#[tauri::command]
pub async fn save_live_voice_account_cmd(
    app: AppHandle,
    protocol: NativeLiveProtocol,
    base_url: Option<String>,
    key: String,
) -> Result<LiveConnection, String> {
    app.state::<AppState>()
        .db_executor
        .write(move |db| {
            let id = db.save_voice_account(protocol, base_url, &key)?;
            Ok(connection(&db.get_live_connection(&id)?))
        })
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn remove_live_voice_account_cmd(app: AppHandle, id: String) -> Result<(), String> {
    app.state::<AppState>()
        .db_executor
        .write(move |db| db.remove_voice_account(&id))
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn test_live_handshake_cmd(
    app: AppHandle,
    selection: DuplexPreference,
) -> Result<(), String> {
    let id = selection.connection_id;
    let saved = app
        .state::<AppState>()
        .db_executor
        .read(move |db| db.get_live_connection(&id))
        .await
        .map_err(|e| e.to_string())?
        .value;
    if !connection(&saved)
        .duplex_models
        .get(&selection.protocol)
        .is_some_and(|models| models.contains(&selection.model.as_str()))
    {
        return Err("Choose an available voice model for this connection".into());
    }
    let mut definitions =
        LocalLiveTools::new(app.state::<AppState>().db.clone(), String::new()).definitions();
    definitions.extend(
        direct::VoiceDirect::new(
            &app,
            nexa_core::agent::AgentExecutionMode::Normal,
            direct::Route::Conversation { visual: true },
        )?
        .definitions(),
    );
    let definitions = desktop_voice_definitions(definitions);
    NativeLiveConfig {
        protocol: selection.protocol,
        api_key: saved.api_key,
        model: selection.model,
        base_url: selection
            .protocol
            .connection_endpoint(saved.base_url.as_deref(), None)?,
    }
    .test_handshake(&definitions, selection.voice.as_deref())
    .await
}

#[tauri::command]
pub async fn save_live_duplex_preference_cmd(
    app: AppHandle,
    selection: DuplexPreference,
) -> Result<(), String> {
    app.state::<AppState>()
        .db_executor
        .write(move |db| db.save_duplex_preference(&selection))
        .await
        .map_err(|e| e.to_string())?;
    if let Some(remote) = app.try_state::<crate::remote::RemoteState>() {
        remote.publish_duplex_preference_changed();
    }
    Ok(())
}
#[tauri::command]
pub async fn start_live_cmd(
    app: AppHandle,
    request: StartLiveRequest,
) -> Result<LiveSnapshot, String> {
    start(&app, "desktop", request).await
}
#[tauri::command]
pub fn live_snapshot_cmd(
    state: State<'_, LiveState>,
    session_id: String,
) -> Result<LiveSnapshot, String> {
    state.manager.snapshot("desktop", &session_id)
}
#[tauri::command]
pub async fn live_text_cmd(app: AppHandle, session_id: String, text: String) -> Result<(), String> {
    app.state::<LiveState>()
        .manager
        .text("desktop", &session_id, text)
        .await
}

#[tauri::command]
pub fn live_frame_cmd(
    state: State<'_, LiveState>,
    session_id: String,
    mime_type: String,
    data: String,
) -> Result<(), String> {
    state
        .manager
        .frame("desktop", &session_id, &mime_type, &data)
}
#[tauri::command]
pub async fn live_audio_cmd(
    app: AppHandle,
    request: tauri::ipc::Request<'_>,
) -> Result<(), String> {
    let (session_id, bytes) = pcm_request(request)?;
    audio(&app, "desktop", &session_id, bytes).await
}

fn pcm_request(request: tauri::ipc::Request<'_>) -> Result<(String, Vec<u8>), String> {
    let session_id = request
        .headers()
        .get("x-nexa-live-session")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
        .ok_or("Missing Live session header")?
        .to_owned();
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("Expected raw Live PCM audio".into());
    };
    if bytes.len() > MAX_AUDIO_BYTES || bytes.len() % 2 != 0 {
        return Err("Invalid Live PCM audio length".into());
    }
    Ok((session_id, bytes.clone()))
}
#[tauri::command]
pub fn live_resolve_delegation_cmd(
    state: State<'_, LiveState>,
    session_id: String,
    id: String,
    result: String,
) -> Result<(), String> {
    state
        .manager
        .resolve_delegation("desktop", &session_id, id, result)
}
#[tauri::command]
pub fn truncate_live_playback_cmd(
    state: State<'_, LiveState>,
    session_id: String,
    item_id: String,
    content_index: u32,
    audio_end_ms: u32,
    playback_overrun: Option<bool>,
) -> Result<(), String> {
    state.manager.playback_cutoff(
        "desktop",
        &session_id,
        item_id,
        content_index,
        audio_end_ms,
        playback_overrun.unwrap_or_default(),
    )
}
#[tauri::command]
pub async fn stop_live_cmd(app: AppHandle, session_id: String) -> Result<LiveSnapshot, String> {
    stop(&app, "desktop", &session_id).await
}
pub(crate) async fn edit_meeting(
    app: &AppHandle,
    owner: String,
    id: String,
    meeting: MeetingSettings,
) -> Result<MeetingSettings, String> {
    let manager = app.state::<LiveState>().manager.clone();
    app.state::<AppState>()
        .db_executor
        .write(move |db| manager.edit_meeting(db, &owner, &id, meeting))
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn edit_live_meeting_cmd(
    app: AppHandle,
    session_id: String,
    meeting: MeetingSettings,
) -> Result<MeetingSettings, String> {
    edit_meeting(&app, "desktop".into(), session_id, meeting).await
}

#[tauri::command]
pub async fn summarize_live_cmd(
    app: AppHandle,
    session_id: String,
    connection_id: String,
    model_selection: Option<nexa_core::conversation::TurnModelSelection>,
) -> Result<LiveRecord, String> {
    summarize(
        &app,
        "desktop",
        &session_id,
        &connection_id,
        model_selection,
    )
    .await
}
#[tauri::command]
pub async fn list_live_records_cmd(
    state: State<'_, AppState>,
    before: Option<(String, String)>,
) -> Result<Vec<serde_json::Value>, String> {
    state
        .db_executor
        .read(move |db| db.list_live_records("desktop", before))
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn load_live_record_cmd(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<LiveRecord, String> {
    state
        .db_executor
        .read(move |db| db.load_live_record("desktop", &session_id))
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_live_record_cmd(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.delete_live_record("desktop", &session_id))
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod paired_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplex_connections_publish_only_models_for_the_saved_authority_and_credential() {
        let mut config: DbAgentConfig = serde_json::from_value(serde_json::json!({
            "id":"phone", "name":"My connection", "provider":"alibaba_model_studio", "model":"qwen3.8-max",
            "apiKey":"fixture-private-key", "isDefault":false, "createdAt":"", "updatedAt":"",
            "baseUrl":"https://workspace.cn-beijing.maas.aliyuncs.com/compatible-mode/v1"
        })).unwrap();
        let projection = serde_json::to_value(connection(&config)).unwrap();
        assert!(!projection.to_string().contains("fixture-private-key"));
        assert!(!projection.to_string().contains("maas.aliyuncs.com"));
        let models = projection["duplexModels"]["qwenRealtime"]
            .as_array()
            .unwrap();
        assert!(models.iter().any(|id| id == "qwen3.8-omni-flash-realtime"));
        assert!(projection["audioOnlyModels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == "qwen-audio-3.1-realtime-plus"));
        config.base_url = Some("https://dashscope.aliyuncs.com/compatible-mode/v1".into());
        let legacy = connection(&config);
        assert!(!legacy.duplex_models[&NativeLiveProtocol::QwenRealtime]
            .contains(&"qwen3.8-omni-flash-realtime"));
        config.base_url = Some(
            "https://workspace.cn-beijing.maas.aliyuncs.com.example.org/compatible-mode/v1".into(),
        );
        assert!(connection(&config).native_protocols.is_empty());
        config.provider = "open_ai".into();
        config.base_url = None;
        assert!(connection(&config)
            .audio_only_models
            .contains(&"gpt-live-1.1"));
        config.api_key = " ".into();
        let blank = connection(&config);
        assert!(
            blank.duplex_models.is_empty()
                && blank.native_protocols.is_empty()
                && !blank.voice_conversation
        );
    }

    fn terminal_event() -> LiveEvent {
        LiveEvent {
            session_id: "live-1".into(),
            sequence: 2,
            kind: LiveEventKind::State {
                phase: LivePhase::Error,
                error: Some("Provider disconnected".into()),
            },
        }
    }

    #[tokio::test]
    async fn forwards_queued_entry_and_terminal_state_before_exiting() {
        let (sender, receiver) = tokio::sync::broadcast::channel(4);
        sender
            .send(LiveEvent {
                session_id: "live-1".into(),
                sequence: 1,
                kind: LiveEventKind::Entry {
                    entry: LiveEntry {
                        speaker_id: None,
                        id: "last".into(),
                        role: "assistant".into(),
                        text: "Final observation".into(),
                        at_ms: 1,
                        complete: true,
                    },
                },
            })
            .unwrap();
        sender.send(terminal_event()).unwrap();
        let mut forwarded = Vec::new();
        forward_live_events(
            receiver,
            || Ok(Some(terminal_event())),
            |event| {
                forwarded.push(event);
                std::future::ready(())
            },
        )
        .await;
        assert_eq!(
            forwarded.len(),
            2,
            "queued entry and terminal state must both be forwarded"
        );
        assert!(
            matches!(&forwarded[0].kind, LiveEventKind::Entry { entry } if entry.text == "Final observation")
        );
        assert!(matches!(
            &forwarded[1].kind,
            LiveEventKind::State {
                phase: LivePhase::Error,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn forwards_terminal_snapshot_when_subscription_misses_completion() {
        let (_sender, receiver) = tokio::sync::broadcast::channel(4);
        let mut forwarded = Vec::new();
        forward_live_events(
            receiver,
            || Ok(Some(terminal_event())),
            |event| {
                forwarded.push(event);
                std::future::ready(())
            },
        )
        .await;
        assert_eq!(forwarded.len(), 1);
        assert_eq!(forwarded[0].sequence, 2);
        assert!(matches!(
            &forwarded[0].kind,
            LiveEventKind::State {
                phase: LivePhase::Error,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn rechecks_queue_when_completion_races_an_empty_read() {
        let (sender, receiver) = tokio::sync::broadcast::channel(4);
        let published = std::cell::Cell::new(false);
        let mut sequences = Vec::new();
        forward_live_events(
            receiver,
            || {
                assert!(!published.replace(true));
                sender
                    .send(LiveEvent {
                        session_id: "live-1".into(),
                        sequence: 1,
                        kind: LiveEventKind::Metrics {
                            metrics: Box::default(),
                        },
                    })
                    .unwrap();
                sender.send(terminal_event()).unwrap();
                Ok(Some(terminal_event()))
            },
            |event| {
                sequences.push(event.sequence);
                std::future::ready(())
            },
        )
        .await;
        assert_eq!(sequences, vec![1, 2]);
    }
}
