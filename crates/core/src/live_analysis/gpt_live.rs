//! The OpenAI Live primary socket is a continuous audio stream without response
//! items, VAD turn boundaries, or server-side playback truncation.
use super::{
    native, Input, LiveEventKind, LiveOptions, LivePhase, NativeLiveConfig, Session, B64,
    MAX_ENTRY_CHARS,
};
use base64::Engine;
use native::{receive, send};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Default)]
struct Captions {
    role: &'static str,
    id: String,
    chars: usize,
    sequence: u64,
}

impl Captions {
    fn finish(&self, session: &Session) {
        if !self.id.is_empty() {
            session.entry(&self.id, self.role, "", true, true);
        }
    }

    fn append(&mut self, session: &Session, role: &'static str, text: &str) {
        if text.is_empty() {
            return;
        }
        let len = text.chars().count();
        // Provider transcript fragments have no turn or transcript-done events.
        // Preserve delivery order across overlapping speakers and bounded entries.
        if self.role != role || self.chars + len > MAX_ENTRY_CHARS {
            self.finish(session);
            self.sequence += 1;
            self.id = format!("live-caption-{}", self.sequence);
            self.role = role;
            self.chars = 0;
        }
        session.entry(&self.id, role, text, true, false);
        self.chars += len;
    }
}

fn start_packet(config: &NativeLiveConfig, instructions: &str) -> Value {
    json!({
        "type":"session.start",
        "session":{
            "model":config.model,
            "instructions":instructions,
            "audio":{"format":{"type":"audio/pcm","rate":24000},"output":{"voice":"marin"}},
            "delegation":{"type":"client"}
        }
    })
}

pub(super) async fn test_handshake(
    socket: &mut native::Socket,
    config: &NativeLiveConfig,
) -> Result<(), String> {
    send(socket, start_packet(config, "Voice configuration check")).await?;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let packet = receive(socket).await?;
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
    mut socket: native::Socket,
    mut input: mpsc::Receiver<Input>,
) -> Result<(), String> {
    let instructions = format!(
        "Have a spoken conversation in the user's language. {} User's focus: {}",
        if options.chat_tools {
            super::delegation::INSTRUCTIONS
        } else {
            ""
        },
        options.purpose
    );
    send(&mut socket, start_packet(config, &instructions)).await?;
    let mut ready = false;
    let mut closing = false;
    let mut captions = Captions::default();
    let mut delegations = super::delegation::Delegations::default();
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
            message = receive(&mut socket) => {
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
                    "session.delegation.created" if ready && !closing && value.pointer("/delegation/target").and_then(Value::as_str) == Some("client") => {
                        if let Some(id) = value.pointer("/delegation/id").and_then(Value::as_str) {
                            if delegations.has_seen(id) { continue; }
                            let after_request = value["offset_ms"].as_u64().zip(last_user_end_ms)
                                .is_some_and(|(offset, end)| end > offset);
                            let prompt = session.snapshot().entries.into_iter().rev().find(|entry| entry.role == "user");
                            let outcome = if !options.chat_tools {
                                Err("This voice session has no chat agent attached.".to_string())
                            } else if let Some(entry) = prompt.filter(|_| user_revision != delegated_revision && !after_request) {
                                let result = delegations.request(session, id, &entry.text);
                                if result.is_ok() { delegated_revision = user_revision; }
                                result
                            } else {
                                Err("No matching user transcript reached the chat agent. Ask the caller to repeat the request.".into())
                            };
                            if let Err(error) = outcome {
                                send(&mut socket, json!({"type":"session.instructions.append","delegation_id":id,"content":error})).await?;
                            }
                        }
                    }
                    "session.closed" => { captions.finish(session); return Ok(()); }
                    "error" => return Err(config.safe_error(value.pointer("/error/message").and_then(Value::as_str).unwrap_or("GPT-Live rejected the session"))),
                    _ => {}
                }
            }
            command = input.recv(), if ready && !closing => match command {
                Some(Input::DelegationResult { id, result }) if session.finish_delegation(&id) => {
                    // Live accepts at most 500 tokens per context append. A UTF-8 byte
                    // bound also covers non-Latin speech without a model-specific tokenizer.
                    let content = if result.len() <= 480 { result } else {
                        let end = result.floor_char_boundary(420);
                        format!("{}… (Full result in chat.)", &result[..end])
                    };
                    send(&mut socket, json!({"type":"session.commentary.append","delegation_id":id,"content":content})).await?;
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
