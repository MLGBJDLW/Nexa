//! The OpenAI Live primary socket is a continuous audio stream without response
//! items, VAD turn boundaries, or server-side playback truncation.
use super::{
    native, socket::Socket, Input, LiveEventKind, LiveOptions, LivePhase, NativeLiveConfig,
    Session, B64,
};
use base64::Engine;
use futures::{stream::FuturesUnordered, StreamExt};
use native::{receive, send};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::sync::mpsc;

async fn send_result(socket: &mut Socket, id: &str, mut result: &str) -> Result<(), String> {
    // Each append is limited to 500 tokens. A UTF-8 byte bound also covers
    // un-tokenized non-Latin results. Preserve all text across ordered appends.
    loop {
        let end = result.floor_char_boundary(result.len().min(500));
        let (part, rest) = result.split_at(end);
        send(
            socket,
            json!({"type":"session.commentary.append","delegation_id":id,"content":part}),
        )
        .await?;
        if rest.is_empty() {
            return Ok(());
        }
        result = rest;
    }
}

fn start_packet(config: &NativeLiveConfig, instructions: &str, voice: Option<&str>) -> Value {
    let mut packet = json!({
        "type":"session.start",
        "session":{
            "model":config.model,
            "instructions":instructions,
            "audio":{"format":{"type":"audio/pcm","rate":24000},"output":{"voice":config.protocol.default_voice(&config.model)}},
            "delegation":{"type":"client"}
        }
    });
    if config.protocol == super::NativeLiveProtocol::OpenRouterRealtime {
        // The relay pins the upstream model in its URL. The OpenRouter slug
        // is not an OpenAI model id and must not override that selection.
        packet["session"].as_object_mut().unwrap().remove("model");
    }
    config
        .protocol
        .apply_voice(&config.model, &mut packet, voice);
    packet
}

pub(super) async fn test_handshake(
    socket: &mut Socket,
    config: &NativeLiveConfig,
    voice: Option<&str>,
) -> Result<(), String> {
    send(
        socket,
        start_packet(config, "Voice configuration check", voice),
    )
    .await?;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let packet = receive(socket, config).await?;
            match packet["type"].as_str() {
                Some("session.started") => send(socket, json!({"type":"session.close"})).await?,
                Some("session.closed") => return Ok(()),
                Some("error") => {
                    return Err(config.safe_error(
                        packet["error"]["message"]
                            .as_str()
                            .unwrap_or("Voice configuration failed"),
                    ))
                }
                _ => {}
            }
        }
    })
    .await
    .map_err(|_| "GPT-Live did not confirm the handshake")?
}

pub(super) async fn run(
    session: &Session,
    config: &NativeLiveConfig,
    options: &LiveOptions,
    mut socket: Socket,
    mut input: mpsc::Receiver<Input>,
) -> Result<(), String> {
    let chat_attached =
        options.chat_tools && options.voice_conversation && options.conversation_id.is_some();
    let instructions = format!(
        "Have a spoken conversation in the user's language. {} User's focus: {}",
        if chat_attached {
            super::delegation::INSTRUCTIONS
        } else {
            ""
        },
        options.purpose
    );
    let mut setup = start_packet(config, &instructions, options.voice.as_deref());
    options.history.setup(config, &mut setup);
    send(&mut socket, setup).await?;
    let mut ready = false;
    let mut closing = false;
    let mut captions = native::ContinuousCaptions::default();
    let mut delegations = super::delegation::Delegations::default();
    let mut host_tasks = FuturesUnordered::new();
    let mut user_revision: u64 = 0;
    let mut delegated_revision = 0;
    let mut last_user_end_ms: Option<u64> = None;
    let mut playback_id = String::from("live-audio-0");
    let mut playback_epoch = 0u64;
    let setup_deadline = tokio::time::sleep(Duration::from_secs(10));
    tokio::pin!(setup_deadline);
    loop {
        tokio::select! {
            _ = session.cancel.cancelled(), if !closing => {
                closing = true;
                if ready { send(&mut socket, json!({"type":"session.close"})).await?; }
            }
            _ = &mut setup_deadline, if !ready => return Err("GPT-Live did not acknowledge session.start".into()),
            message = async {
                session.wait_for_voice_capacity().await;
                receive(&mut socket, config).await
            } => {
                let value = message?;
                match value["type"].as_str().unwrap_or_default() {
                    "session.started" if !ready => {
                        ready = true;
                        if closing { send(&mut socket, json!({"type":"session.close"})).await?; }
                        else { session.phase(LivePhase::Listening, None); }
                    }
                    "session.output_audio.delta" if ready && !closing => {
                        if let Some(data) = value["delta"].as_str().filter(|data| !data.is_empty()) {
                            session.update(|_| LiveEventKind::OutputAudio {
                                item_id: playback_id.clone(), content_index: 0, data: data.into(),
                            });
                        }
                    }
                    "session.input_transcript.delta" | "session.output_transcript.delta" if ready => {
                        let role = if value["type"] == "session.input_transcript.delta" { "user" } else { "assistant" };
                        if let Some(text) = value["delta"].as_str() {
                            captions.append(session, role, text);
                            if role == "user" && !text.trim().is_empty() {
                                user_revision += 1;
                                last_user_end_ms = value["end_ms"].as_u64();
                            }
                        }
                    }
                    "session.delegation.created" if ready && !closing && (value.pointer("/delegation/target").and_then(Value::as_str) == Some("client")
                        || config.protocol == super::NativeLiveProtocol::OpenRouterRealtime && value.pointer("/delegation/target").is_none()) => {
                        if let Some(id) = value.pointer("/delegation/id").and_then(Value::as_str).or_else(|| {
                            (config.protocol == super::NativeLiveProtocol::OpenRouterRealtime).then(||value["id"].as_str()).flatten()
                        }) {
                            if delegations.has_seen(id) { continue; }
                            let after_request = value["offset_ms"].as_u64().zip(last_user_end_ms)
                                .is_some_and(|(offset, end)| end > offset);
                            let prompt = session.snapshot.lock().unwrap_or_else(|e| e.into_inner())
                                .entries.iter().rev().find(|entry| entry.role == "user").map(|entry| entry.text.clone());
                            let outcome = if !chat_attached {
                                Err("This voice session has no chat agent attached.".to_string())
                            } else if let Some(prompt) = prompt.filter(|_| user_revision != delegated_revision && !after_request) {
                                let host_task = options.tool_bridge.as_ref().and_then(|bridge|
                                    bridge.delegate_session_task(id.into(), prompt.clone()));
                                let result = if let Some(task) = host_task {
                                    delegations.claim(id, &prompt, host_tasks.len()).map(|claimed| {
                                        if claimed {
                                            let id = id.to_owned();
                                            host_tasks.push(async move { (id, task.await) });
                                        }
                                    })
                                } else {
                                    delegations.request(session, id, &prompt)
                                };
                                if result.is_ok() { delegated_revision = user_revision; }
                                result
                            } else {
                                Err("No matching user transcript reached the chat agent. Ask the caller to repeat the request.".into())
                            };
                            if let Err(error) = outcome {
                                if config.protocol == super::NativeLiveProtocol::OpenRouterRealtime {
                                    send_result(&mut socket, id, &error).await?;
                                } else {
                                    send(&mut socket, json!({"type":"session.instructions.append","delegation_id":id,"content":error})).await?;
                                }
                            }
                        }
                    }
                    "session.closed" => { captions.finish(session); return Ok(()); }
                    "error" => return Err(config.safe_error(value.pointer("/error/message").and_then(Value::as_str).unwrap_or("GPT-Live rejected the session"))),
                    _ => {}
                }
            }
            Some((id, result)) = host_tasks.next(), if !closing && !host_tasks.is_empty() => {
                send_result(&mut socket, &id, &result.unwrap_or_else(|error| error)).await?;
            }
            command = input.recv(), if ready && !closing => match command {
                Some(Input::DelegationResult { id, result }) if session.finish_delegation(&id) => {
                    send_result(&mut socket, &id, &result).await?;
                }
                Some(Input::Audio(pcm)) => send(&mut socket, json!({"type":"session.input_audio.append","audio":B64.encode(&pcm)})).await?,
                Some(Input::Truncate { item_id, .. }) if item_id == playback_id => {
                    // The device flushed its buffer. Later audio continues as a new
                    // local playback segment. Live has no cancel or truncate command.
                    playback_epoch += 1;
                    playback_id = format!("live-audio-{playback_epoch}");
                }
                Some(_) => {}
                None => { closing = true; send(&mut socket, json!({"type":"session.close"})).await?; }
            }
        }
    }
}
