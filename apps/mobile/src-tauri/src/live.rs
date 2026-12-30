//! Android owns its capture sessions and resolves credentials only inside the native host.
use super::{connections, RuntimeSlot};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use nexa_core::{
    connection_sync::SharedModelConnection,
    conversation::TurnModelSelection,
    live_analysis::*,
    llm::{create_provider, CompletionRequest},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tauri::{AppHandle, Emitter, State};

pub(crate) const OWNER: &str = "local-phone";
#[path = "live_screen.rs"]
mod screen;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Start {
    pub(crate) asr: Option<nexa_core::realtime_transcription::MeetingAsrSelection>,
    meeting: Option<MeetingSettings>,
    connection_id: String,
    conversation_id: Option<String>,
    model_selection: Option<TurnModelSelection>,
    pub(crate) protocol: Option<NativeLiveProtocol>,
    native_model: Option<String>,
    voice: Option<String>,
    microphone: bool,
    images: bool,
    #[serde(default)]
    voice_conversation: bool,
    #[serde(default)]
    chat_tools: bool,
    purpose: String,
    interval_seconds: u64,
}

fn message(err: impl std::fmt::Display) -> String {
    err.to_string()
}

fn completion(saved: &SharedModelConnection) -> CompletionRequest {
    let provider = nexa_core::provider_registry::provider_type_for_parts(
        &saved.provider,
        saved.base_url.as_deref(),
    );
    CompletionRequest {
        model: saved.model.clone(),
        temperature: saved.temperature.map(|n| n as f32),
        provider_type: Some(provider),
        reasoning_enabled: saved.reasoning_enabled,
        reasoning_effort: saved.reasoning_effort.as_deref().and_then(|v| {
            nexa_core::llm::ReasoningEffort::from_provider_wire(
                provider,
                saved.base_url.as_deref(),
                v,
            )
        }),
        thinking_budget: saved.thinking_budget.and_then(|n| u32::try_from(n).ok()),
        ..Default::default()
    }
}

async fn selected(
    app: &AppHandle,
    runtime: &super::LocalRuntime,
    id: &str,
    selection: Option<TurnModelSelection>,
    native: bool,
) -> Result<SharedModelConnection, String> {
    if id.starts_with(VOICE_ACCOUNT_PREFIX) {
        if !native || selection.is_some() {
            return Err("A dedicated voice account requires its native voice route.".into());
        }
        let id = id.to_owned();
        return runtime
            .db_executor
            .read(move |db| {
                let account = db.get_live_connection(&id)?;
                Ok(SharedModelConnection::from_config(id, &account))
            })
            .await
            .map(|row| row.value)
            .map_err(|_| "Reopen voice settings and choose an available account.".to_owned());
    }
    let mut saved = connections::get(app, Some(id)).await?;
    if let Some(selection) = selection {
        selection.apply_to_shared(&mut saved).map_err(message)?;
    }
    Ok(saved)
}

pub(crate) async fn start(
    app: &AppHandle,
    runtime: &super::LocalRuntime,
    manager: &LiveSessionManager,
    input: Start,
    phone_service: bool,
) -> Result<LiveSnapshot, String> {
    if input.asr.is_some() && (!phone_service || input.protocol.is_some()) {
        return Err("Select a microphone-only streaming meeting to use separate ASR.".into());
    }
    if phone_service
        && (input.meeting.is_none()
            || input.images
            || !input.microphone
            || input.voice_conversation
            || input.chat_tools
            || input.conversation_id.is_some())
    {
        return Err("Background capture requires a microphone-only meeting.".into());
    }
    if !input.images && !input.microphone {
        return Err("Enable a capture source first.".into());
    }
    let standalone_voice = matches!(
        input.protocol,
        Some(
            NativeLiveProtocol::QwenAudioLive
                | NativeLiveProtocol::OpenRouterRealtime
                | NativeLiveProtocol::GrokVoice
                | NativeLiveProtocol::StepRealtime
        )
    ) && input.conversation_id.is_none()
        && !input.chat_tools;
    if (!standalone_voice && input.voice_conversation != input.conversation_id.is_some())
        || (input.chat_tools && !input.voice_conversation)
    {
        return Err("Voice tools require a bound chat.".into());
    }
    let history = if let Some(chat) = input.conversation_id.clone() {
        runtime
            .db_executor
            .read(move |db| db.duplex_history(&chat, true))
            .await
            .map_err(message)?
            .value
    } else {
        DuplexHistory::default()
    };
    let saved = selected(
        app,
        runtime,
        &input.connection_id,
        input.model_selection,
        input.protocol.is_some(),
    )
    .await?;
    let config = connections::provider_config(&saved)?;
    let route = if let Some(protocol) = input.protocol {
        let model = input
            .native_model
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .unwrap_or_else(|| protocol.default_model_for_connection(saved.base_url.as_deref()));
        let catalog = NativeLiveProtocol::duplex_catalog(
            config.provider_type,
            saved.base_url.as_deref(),
            !saved.api_key.trim().is_empty(),
        );
        let translator = protocol.is_translation(model);
        if translator && (!input.microphone || input.images || input.meeting.is_none()) {
            return Err("Live translation requires a microphone-only meeting.".into());
        }
        if !catalog
            .get(&protocol)
            .is_some_and(|models| models.contains(&model) || (translator && !models.is_empty()))
        {
            return Err("Choose a Live model available on this phone connection.".into());
        }
        if (input.images && protocol.is_voice_only(model))
            || (input.chat_tools
                && !(protocol.supports_function_tools(model)
                    || protocol.supports_session_delegation(model)))
        {
            return Err("This Live model does not support the selected inputs or tools.".into());
        }
        if protocol.requires_microphone() && !input.microphone {
            return Err("Qwen Live requires a microphone.".into());
        }
        let base_url = protocol.connection_endpoint(saved.base_url.as_deref(), None)?;
        LiveRoute::Native(NativeLiveConfig {
            protocol,
            model: model.into(),
            base_url,
            api_key: saved.api_key,
        })
    } else {
        if (input.microphone && !phone_service) || input.voice_conversation {
            return Err(
                "Choose a native Live protocol for microphone capture on this phone.".into(),
            );
        }
        LiveRoute::Incremental {
            provider: create_provider(config).map_err(message)?.into(),
            request: completion(&saved),
        }
    };
    let bridge = input
        .conversation_id
        .as_ref()
        .filter(|_| input.chat_tools && matches!(&route, LiveRoute::Native(config) if config.protocol.supports_function_tools(&config.model)))
        .map(|id| {
            Arc::new(
                LocalLiveTools::new(Arc::new(runtime.db.clone()), id.clone())
                    .with_default_workspace(runtime.workspace.clone()),
            ) as Arc<dyn LiveToolBridge>
        });
    let snapshot = manager.start(
        OWNER,
        route,
        LiveOptions {
            meeting: input.meeting,
            reconnect_translation: phone_service,
            archive_db: Some(runtime.db_executor.clone()),
            transcription_sample_rate: if phone_service { 16_000 } else { 24_000 },
            history,
            voice: input.voice,
            conversation_id: input.conversation_id,
            voice_conversation: input.voice_conversation,
            chat_tools: input.chat_tools,
            tool_bridge: bridge,
            purpose: input.purpose,
            interval: Duration::from_secs(input.interval_seconds),
            ..Default::default()
        },
    )?;
    let id = snapshot.id.clone();
    if let Some(chat) = &snapshot.conversation_id {
        if let Err(error) = runtime.db.bind_duplex_chat(chat, true) {
            manager.fail(OWNER, &id, "The bound chat is no longer available");
            return Err(message(error));
        }
    }
    let rx = manager.subscribe(OWNER, &id)?;
    let app = app.clone();
    let manager = manager.clone();
    let db = runtime.db_executor.clone();
    let chat = snapshot.conversation_id.is_some();
    tokio::spawn(async move {
        forward_persisted_live_events(manager, OWNER.into(), id, chat, db, rx, |event| {
            // The phone service owns its lifetime and UI reconciliation. Do not
            // queue per-token WebView callbacks while Android suspends the page.
            if !phone_service {
                let _ = app.emit("mobile:live", event);
            }
        })
        .await;
    });
    Ok(snapshot)
}

/// Phone microphone only. A fresh IPC channel belongs to one panel.
struct ControlMicrophone(tauri::ipc::Channel<Value>);

#[async_trait::async_trait]
impl LiveToolBridge for ControlMicrophone {
    fn definitions(&self) -> Vec<nexa_core::llm::ToolDefinition> {
        Vec::new()
    }
    async fn execute(&self, _: &str, _: &str, _: Value) -> Result<String, String> {
        Err("No control tools are available on the microphone route.".into())
    }
    fn voice_committed(&self, turn: u64) {
        let _ = self.0.send(json!({"kind":"recognizing","turn":turn}));
    }
    fn voice_input(&self, event: voice_input::Event) {
        use voice_input::Event::*;
        let update = match event {
            Begin { turn } => json!({"kind":"begin","turn":turn}),
            Stop { turn } => json!({"kind":"stop","turn":turn}),
            Discarded { turn } | BackgroundSound { turn } => {
                json!({"kind":"discarded","turn":turn})
            }
            Partial { turn, text } => json!({"kind":"partial","turn":turn,"text":text}),
            Final {
                turn,
                text,
                read_only,
            } => json!({"kind":"final","turn":turn,"text":text,"readOnly":read_only}),
        };
        let _ = self.0.send(update);
    }
}

#[tauri::command]
pub(crate) async fn mobile_control_listen(
    app: AppHandle,
    runtime: State<'_, RuntimeSlot>,
    manager: State<'_, LiveSessionManager>,
    connection_id: String,
    protocol: NativeLiveProtocol,
    model: String,
    updates: tauri::ipc::Channel<Value>,
) -> Result<Value, String> {
    let saved = selected(&app, runtime.get(&app).await?, &connection_id, None, true).await?;
    let cfg = connections::provider_config(&saved)?;
    if !voice_input::supported(protocol, &model)
        || !NativeLiveProtocol::duplex_catalog(
            cfg.provider_type,
            saved.base_url.as_deref(),
            !saved.api_key.trim().is_empty(),
        )
        .get(&protocol)
        .is_some_and(|models| models.contains(&model.as_str()))
    {
        return Err("Choose an available realtime transcription model.".into());
    }
    let route = LiveRoute::Native(NativeLiveConfig {
        protocol,
        model,
        base_url: protocol.connection_endpoint(saved.base_url.as_deref(), None)?,
        api_key: saved.api_key,
    });
    let handle = manager.start(
        OWNER,
        route,
        voice_input::options(Arc::new(ControlMicrophone(updates))),
    )?;
    Ok(json!({"id":handle.id,"sampleRate":protocol.sample_rate()}))
}

pub(crate) fn voice_call_rate(
    manager: &LiveSessionManager,
    session_id: &str,
) -> Result<u32, String> {
    match manager.voice_input_sample_rate(OWNER, session_id)? {
        rate @ (16_000 | 24_000) => Ok(rate),
        _ => Err("Unsupported voice input sample rate".into()),
    }
}

#[tauri::command]
pub(crate) fn mobile_live_audio(
    manager: State<'_, LiveSessionManager>,
    session_id: String,
    pcm: String,
) -> Result<(), String> {
    // Android WebView uses Tauri's JSON postMessage transport for command bodies.
    if crate::voice_call::owns_realtime(&session_id) {
        return Err("Native capture already owns this voice input".into());
    }
    if pcm.len() > MAX_AUDIO_BYTES.div_ceil(3) * 4 {
        return Err("Live audio packet exceeds the PCM limit".into());
    }
    let bytes = B64.decode(pcm).map_err(|_| "Invalid Base64 Live PCM")?;
    manager.audio(OWNER, &session_id, bytes)
}

fn dedicated_metadata(
    account: nexa_core::conversation::AgentConfig,
) -> Result<Value, nexa_core::error::CoreError> {
    let record = SharedModelConnection::from_config(account.id.clone(), &account);
    connections::live_metadata(&record, false, true).ok_or_else(|| {
        nexa_core::error::CoreError::InvalidInput("Unsupported native voice account.".into())
    })
}

fn handshake_config(
    saved: SharedModelConnection,
    choice: &DuplexPreference,
) -> Result<NativeLiveConfig, String> {
    let cfg = connections::provider_config(&saved)?;
    let catalog = NativeLiveProtocol::duplex_catalog(
        cfg.provider_type,
        saved.base_url.as_deref(),
        !saved.api_key.trim().is_empty(),
    );
    if !catalog
        .get(&choice.protocol)
        .is_some_and(|models| models.contains(&choice.model.as_str()))
    {
        return Err("Choose an available voice model for this connection.".into());
    }
    choice
        .protocol
        .validate_voice(&choice.model, choice.voice.as_deref())?;
    Ok(NativeLiveConfig {
        protocol: choice.protocol,
        model: choice.model.clone(),
        base_url: choice
            .protocol
            .connection_endpoint(saved.base_url.as_deref(), None)?,
        api_key: saved.api_key,
    })
}

#[test]
fn dedicated_phone_voice_accounts_stay_out_of_chat_and_hide_secrets() {
    let db = nexa_core::db::Database::open_memory().unwrap();
    let initial = db.list_agent_configs().unwrap().len();
    for (protocol, endpoint, model, wire) in [
        (
            NativeLiveProtocol::StepRealtime,
            "https://api.stepfun.com/v1",
            "stepaudio-3-realtime",
            "stepRealtime",
        ),
        (
            NativeLiveProtocol::GrokVoice,
            "https://api.grok.com/v1",
            "grok-voice-3.0",
            "grokVoice",
        ),
    ] {
        let key = "fixture-not-a-real-credential";
        assert!(db
            .save_voice_account(protocol, Some("https://wrong.invalid/v1".into()), key)
            .is_err());
        let id = db
            .save_voice_account(protocol, Some(endpoint.into()), key)
            .unwrap();
        let view = dedicated_metadata(db.get_live_connection(&id).unwrap()).unwrap();
        assert_eq!(view["duplexOnly"], true);
        assert_eq!(view["isDefault"], false);
        assert_eq!(view["model"], model);
        assert_eq!(view["nativeProtocols"], json!([wire]));
        assert!(!view.to_string().contains(key));
        assert!(view.get("apiKey").is_none());
        let saved =
            SharedModelConnection::from_config(id.clone(), &db.get_live_connection(&id).unwrap());
        let mut selection = DuplexPreference {
            connection_id: id.clone(),
            protocol,
            model: model.to_owned(),
            voice: None,
        };
        assert!(handshake_config(saved.clone(), &selection).is_ok());
        selection.model = "not-a-voice-model".into();
        assert!(handshake_config(saved, &selection).is_err());
        assert_eq!(db.list_agent_configs().unwrap().len(), initial);
        assert_eq!(db.dedicated_voice_connections().unwrap().len(), 1);
        db.remove_voice_account(&id).unwrap();
        assert!(db.get_live_connection(&id).is_err());
    }
}

#[tauri::command]
pub(crate) async fn mobile_live(
    app: AppHandle,
    runtime: State<'_, RuntimeSlot>,
    manager: State<'_, LiveSessionManager>,
    action: String,
    input: Value,
) -> Result<Value, String> {
    let text = |key: &str| input[key].as_str().ok_or_else(|| format!("Missing {key}"));
    // Optional on-device preview for system dictation and realtime
    // partials. This branch cannot open a device, consult history, or
    // send anything to the paired host or to a model.
    // A committed utterance can be solved locally while its normal run
    // is persisted. The same parser must accept the entire utterance.
    if action == "exactControlAnswer" {
        return Ok(json!(nexa_core::nexa_mode::quick_reply(text("text")?)));
    }
    if action == "previewControl" {
        let words = text("text")?;
        return Ok(json!(voice_input::preview(words)));
    }
    let state = runtime.get(&app).await?;
    match action.as_str() {
        "connections" => {
            let mode = state.db.load_computer_use_mode().map_err(message)?;
            let mut items = connections::live_connections(&app).await?;
            let dedicated = state
                .db_executor
                .read(|db| {
                    db.dedicated_voice_connections()?
                        .into_iter()
                        .map(dedicated_metadata)
                        .collect::<Result<Vec<_>, _>>()
                })
                .await
                .map_err(|_| "Could not read the dedicated voice accounts.".to_owned())?;
            items.extend(dedicated.value);
            for item in &mut items {
                item["computerUseMode"] = json!(mode);
            }
            Ok(Value::Array(items))
        }
        "saveVoiceAccount" => {
            let protocol: NativeLiveProtocol = serde_json::from_value(input["protocol"].clone())
                .map_err(|_| "Choose a supported voice protocol.")?;
            let base = match &input["baseUrl"] {
                Value::String(s) => Some(s.trim().to_string()),
                Value::Null => None,
                _ => return Err("Choose an official voice endpoint.".into()),
            };
            let key = text("key")?.to_owned();
            state
                .db_executor
                .write(move |db| {
                    let id = db.save_voice_account(protocol, base, &key)?;
                    dedicated_metadata(db.get_live_connection(&id)?)
                })
                .await
                .map(|r| r.value)
                .map_err(|_| {
                    "Could not save the voice account. Check the endpoint and API key.".into()
                })
        }
        "removeVoiceAccount" => {
            let id = text("id")?.to_owned();
            state
                .db_executor
                .write(move |db| db.remove_voice_account(&id))
                .await
                .map(|_| Value::Null)
                .map_err(|_| "Could not remove this dedicated voice account.".into())
        }
        "testHandshake" => {
            let choice: DuplexPreference =
                serde_json::from_value(input).map_err(|_| "Choose an available voice model.")?;
            let saved = selected(&app, state, &choice.connection_id, None, true).await?;
            let config = handshake_config(saved, &choice)?;
            // Only an explicit test opens the socket. No capture or chat history.
            let definitions =
                LocalLiveTools::new(Arc::new(state.db.clone()), String::new()).definitions();
            Box::pin(config.test_handshake(&definitions, choice.voice.as_deref())).await?;
            Ok(Value::Null)
        }
        "start" => start(
            &app,
            state,
            &manager,
            serde_json::from_value(input).map_err(message)?,
            false,
        )
        .await
        .map(|s| json!(s)),
        "startPhoneScreen" => {
            let request: Start = serde_json::from_value(input).map_err(message)?;
            let interval = screen::interval(&request)?;
            let snapshot = start(&app, state, &manager, request, false).await?;
            screen::attach(app, manager.inner().clone(), snapshot.id.clone(), interval);
            Ok(json!(snapshot))
        }
        "text" => manager
            .text(OWNER, text("sessionId")?, text("text")?.to_owned())
            .await
            .map(|()| Value::Null),
        "frame" => manager
            .frame(OWNER, text("sessionId")?, text("mimeType")?, text("data")?)
            .map(|()| Value::Null),
        "resolveDelegation" => manager
            .resolve_delegation(
                OWNER,
                text("sessionId")?,
                text("id")?.into(),
                text("result")?.into(),
            )
            .map(|()| Value::Null),
        "snapshot" => manager
            .snapshot(OWNER, text("sessionId")?)
            .map(|s| json!(s)),
        "truncate" => {
            let number = |key: &str| {
                input[key]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(|| format!("Invalid {key}"))
            };
            manager
                .playback_cutoff(
                    OWNER,
                    text("sessionId")?,
                    text("itemId")?.into(),
                    number("contentIndex")?,
                    number("audioEndMs")?,
                    input["playbackOverrun"].as_bool().unwrap_or_default(),
                )
                .map(|()| Value::Null)
        }
        "stopControl" => {
            let session = text("sessionId")?;
            manager.interrupt_voice_input(OWNER, session)?;
            manager.stop(OWNER, session).await?;
            Ok(Value::Null)
        }
        "stop" => {
            let snapshot = manager
                .stop_and_archive(&state.db_executor, OWNER, text("sessionId")?)
                .await?;
            Ok(json!(snapshot))
        }
        "list" => {
            let before = serde_json::from_value(input["before"].clone()).map_err(message)?;
            state
                .db_executor
                .read(move |db| db.list_live_records(OWNER, before))
                .await
                .map(|row| Value::Array(row.value))
                .map_err(message)
        }
        "load" => {
            let id = text("sessionId")?.to_owned();
            state
                .db_executor
                .read(move |db| db.load_live_record(OWNER, &id).map(|record| json!(record)))
                .await
                .map(|row| row.value)
                .map_err(message)
        }
        "delete" => {
            let id = text("sessionId")?.to_owned();
            state
                .db_executor
                .write(move |db| db.delete_live_record(OWNER, &id))
                .await
                .map(|_| Value::Null)
                .map_err(message)
        }
        "editMeeting" => {
            let id = text("sessionId")?.to_owned();
            let meeting = serde_json::from_value(input["meeting"].clone()).map_err(message)?;
            let manager = manager.inner().clone();
            state
                .db_executor
                .write(move |db| manager.edit_meeting(db, OWNER, &id, meeting))
                .await
                .map(|r| json!(r.value))
                .map_err(message)
        }
        "summarize" => {
            let id = text("sessionId")?.to_owned();
            let manager = manager.inner().clone();
            let mut record = state
                .db_executor
                .read(move |db| manager.record_for_summary(db, OWNER, &id))
                .await
                .map_err(message)?
                .value;
            let saved = selected(
                &app,
                state,
                text("connectionId")?,
                serde_json::from_value(input["modelSelection"].clone()).map_err(message)?,
                false,
            )
            .await?;
            let provider =
                create_provider(connections::provider_config(&saved)?).map_err(message)?;
            summarize_live_record(&mut record, &*provider, completion(&saved)).await?;
            state
                .db_executor
                .write(move |db| {
                    db.save_live_record(OWNER, &record)?;
                    Ok(json!(record))
                })
                .await
                .map(|row| row.value)
                .map_err(message)
        }
        _ => Err("Unknown phone Live action".into()),
    }
}
