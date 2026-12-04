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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Start {
    connection_id: String,
    conversation_id: Option<String>,
    model_selection: Option<TurnModelSelection>,
    protocol: Option<NativeLiveProtocol>,
    native_model: Option<String>,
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
    id: &str,
    selection: Option<TurnModelSelection>,
) -> Result<SharedModelConnection, String> {
    let mut saved = connections::get(app, Some(id)).await?;
    if let Some(selection) = selection {
        selection.apply_to_shared(&mut saved).map_err(message)?;
    }
    Ok(saved)
}

async fn start(
    app: &AppHandle,
    runtime: &super::LocalRuntime,
    manager: &LiveSessionManager,
    input: Start,
) -> Result<LiveSnapshot, String> {
    if !input.images && !input.microphone {
        return Err("Enable a capture source first.".into());
    }
    let standalone_voice = input.protocol == Some(NativeLiveProtocol::QwenAudioLive)
        && input.conversation_id.is_none()
        && !input.chat_tools;
    if (!standalone_voice && input.voice_conversation != input.conversation_id.is_some())
        || (input.chat_tools && !input.voice_conversation)
    {
        return Err("Voice tools require a bound chat.".into());
    }
    if let Some(chat) = &input.conversation_id {
        runtime
            .db
            .require_remote_conversation(chat)
            .map_err(message)?;
    }
    let saved = selected(app, &input.connection_id, input.model_selection).await?;
    let config = connections::provider_config(&saved)?;
    let route = if let Some(protocol) = input.protocol {
        let model = input
            .native_model
            .as_deref()
            .unwrap_or_else(|| protocol.default_model());
        let catalog = NativeLiveProtocol::duplex_catalog(
            config.provider_type,
            saved.base_url.as_deref(),
            !saved.api_key.trim().is_empty(),
        );
        if !catalog
            .get(&protocol)
            .is_some_and(|models| models.contains(&model))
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
        if input.microphone || input.voice_conversation {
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
        forward_live_events(
            rx,
            || terminal_live_event(&manager, OWNER, &id),
            |event| {
                let terminal =
                    matches!(&event.kind, LiveEventKind::State {phase, ..} if phase.is_terminal());
                let checkpoint =
                    chat && matches!(&event.kind, LiveEventKind::Entry {entry} if entry.complete);
                let snapshot = (terminal || checkpoint)
                    .then(|| manager.snapshot(OWNER, &id).ok())
                    .flatten();
                let _ = app.emit("mobile:live", &event);
                let db = db.clone();
                async move {
                    if let Some(snapshot) = snapshot {
                        let _ = db
                            .write(move |db| {
                                if terminal {
                                    db.save_live_record(
                                        OWNER,
                                        &LiveRecord {
                                            snapshot,
                                            summary: None,
                                        },
                                    )
                                } else {
                                    db.save_duplex_transcript(OWNER, &snapshot)
                                }
                            })
                            .await;
                    }
                }
            },
        )
        .await;
    });
    Ok(snapshot)
}

#[tauri::command]
pub(crate) fn mobile_live_audio(
    manager: State<'_, LiveSessionManager>,
    session_id: String,
    pcm: String,
) -> Result<(), String> {
    // Android WebView uses Tauri's JSON postMessage transport for command bodies.
    if pcm.len() > MAX_AUDIO_BYTES.div_ceil(3) * 4 {
        return Err("Live audio packet exceeds the PCM limit".into());
    }
    let bytes = B64.decode(pcm).map_err(|_| "Invalid Base64 Live PCM")?;
    manager.audio(OWNER, &session_id, bytes)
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
    let state = runtime.get(&app).await?;
    match action.as_str() {
        "connections" => connections::live_connections(&app)
            .await
            .map(|items| json!(items)),
        "start" => start(
            &app,
            state,
            &manager,
            serde_json::from_value(input).map_err(message)?,
        )
        .await
        .map(|s| json!(s)),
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
        "stop" => {
            let snapshot = manager.stop(OWNER, text("sessionId")?).await?;
            state
                .db
                .save_live_record(
                    OWNER,
                    &LiveRecord {
                        snapshot: snapshot.clone(),
                        summary: None,
                    },
                )
                .map_err(message)?;
            Ok(json!(snapshot))
        }
        "list" => state
            .db
            .list_live_records(
                OWNER,
                serde_json::from_value(input["before"].clone()).map_err(message)?,
            )
            .map(|value| json!(value))
            .map_err(message),
        "load" => state
            .db
            .load_live_record(OWNER, text("sessionId")?)
            .map(|value| json!(value))
            .map_err(message),
        "delete" => state
            .db
            .delete_live_record(OWNER, text("sessionId")?)
            .map(|()| Value::Null)
            .map_err(message),
        "summarize" => {
            let mut record = manager
                .record_for_summary(&state.db, OWNER, text("sessionId")?)
                .map_err(message)?;
            let saved = selected(
                &app,
                text("connectionId")?,
                serde_json::from_value(input["modelSelection"].clone()).map_err(message)?,
            )
            .await?;
            let provider =
                create_provider(connections::provider_config(&saved)?).map_err(message)?;
            summarize_live_record(&mut record, &*provider, completion(&saved)).await?;
            state.db.save_live_record(OWNER, &record).map_err(message)?;
            Ok(json!(record))
        }
        _ => Err("Unknown phone Live action".into()),
    }
}
