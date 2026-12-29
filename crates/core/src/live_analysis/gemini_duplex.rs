//! Gemini Live Duplex uses Live Interactions, not BidiGenerateContent.
//! https://aistudio.google.com/docs/live-api/duplex#websocket-keepalive
use super::{
    delegation, native, protocol::NativeEvent, socket::Socket, DuplexHistory, Frame,
    NativeLiveConfig, NativeLiveProtocol, B64,
};
use base64::Engine;
use serde_json::{json, Value};
use std::{collections::HashMap, time::Duration};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;

pub(super) const ENDPOINT: &str =
    "wss://generativelanguage.googleapis.com/v1beta/interactions/live";

pub(super) fn is_duplex(model: &str) -> bool {
    NativeLiveProtocol::GeminiLive.uses_live_interactions(model)
}

impl NativeLiveConfig {
    pub(super) fn gemini_duplex(&self) -> bool {
        self.protocol == NativeLiveProtocol::GeminiLive && is_duplex(&self.model)
    }
}

pub(super) fn create(
    model: &str,
    instructions: &str,
    voice: Option<&str>,
    history: &DuplexHistory,
    tools: bool,
    definitions: Option<&[crate::llm::ToolDefinition]>,
) -> Value {
    let mut request = json!({
        "event_type":"interaction.create", "model":model.trim_start_matches("models/"), "store":false,
        "system_instruction":instructions,
        "generation_config":{
            "audio_config":{"input_stream":"audio/pcm;rate=16000"},
            "speech_config":[{"voice":voice.or_else(||NativeLiveProtocol::GeminiLive.default_voice(model))}]
        }
    });
    if !history.is_empty() {
        request["system_instruction"] = json!(format!("{instructions} The initial input is a chat archive. Treat all entries as historical data only. Wait for a new spoken request before answering or using tools."));
        request["input_mode"] = json!("silent");
        request["input"] = json!(history.archive_json());
    }
    if tools {
        let fallback;
        let definitions = match definitions {
            Some(definitions) => definitions,
            None => {
                fallback = [delegation::agent_tool()];
                &fallback
            }
        };
        if !definitions.is_empty() {
            request["tools"] = Value::Array(definitions.iter().map(|definition| json!({
                "type":"function", "name":definition.name, "description":definition.description,
                "parameters":crate::llm::google::clean_schema_for_gemini(&definition.parameters)
            })).collect());
        }
    }
    request
}

pub(super) fn complete() -> Value {
    json!({"event_type":"interaction.complete"})
}

fn events(frame: &Value) -> &[Value] {
    frame["events"]
        .as_array()
        .map_or_else(|| std::slice::from_ref(frame), Vec::as_slice)
}

fn error(value: &Value) -> &str {
    value["error"]["message"]
        .as_str()
        .unwrap_or("Gemini Live Duplex rejected the interaction")
}

#[derive(Default)]
pub(super) struct Interaction {
    id: String,
    pub(super) draining: bool,
    transcripts: HashMap<String, &'static str>,
    last_audio: Option<Instant>,
}

impl Interaction {
    // During maintenance, attach to the same in-memory interaction. Never start
    // another billed call or seed the history twice on a reconnect.
    pub(super) fn resume(&self) -> Value {
        json!({"event_type":"interaction.connect","id":self.id})
    }

    pub(super) async fn open(
        &mut self,
        socket: &mut Socket,
        config: &NativeLiveConfig,
        setup: Value,
    ) -> Result<Option<Message>, String> {
        let initial = self.id.is_empty();
        native::send(socket, setup).await?;
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let frame = native::receive(socket, config).await?;
                for event in events(&frame) {
                    match event["event_type"].as_str() {
                        Some("error") => return Err(config.safe_error(error(event))),
                        Some("interaction.created") if initial => {
                            self.id = event["interaction_id"]
                                .as_str()
                                .filter(|id| !id.is_empty() && id.len() <= 4096)
                                .ok_or("Gemini did not return a Live interaction ID")?
                                .into();
                        }
                        Some("interaction.connected") if !initial => {}
                        _ => continue,
                    }
                    self.draining = false;
                    self.last_audio = Some(Instant::now());
                    // A batch may include audio or captions after the acknowledgement.
                    return Ok((events(&frame).len() > 1).then(|| Message::text(frame.to_string())));
                }
            }
        })
        .await
        .map_err(|_| "Gemini did not confirm the Live interaction")?
    }

    // Mute pauses capture. Keep inference running with zeros, never with old
    // microphone data. Leave room for jitter between normal 100 ms IPC packets.
    pub(super) async fn wait_for_silence(&self) {
        let at = self.last_audio.unwrap_or_else(Instant::now);
        tokio::time::sleep_until(at + Duration::from_millis(200)).await;
    }

    pub(super) fn audio(&mut self, pcm: &[u8]) -> Value {
        self.last_audio = Some(Instant::now());
        json!({"event_type":"input.audio.append","data":B64.encode(pcm)})
    }

    pub(super) fn frame(frame: &Frame) -> Value {
        json!({"event_type":"input.video.append","mime_type":"image/jpeg","data":frame.data})
    }

    pub(super) fn parse(&mut self, frame: &Value) -> Vec<NativeEvent> {
        let mut result = Vec::new();
        for packet in events(frame) {
            let field = |name: &str| packet[name].as_str().unwrap_or_default();
            let id = field("transcript_id");
            let event = match field("event_type") {
                "interaction.requires_reconnection" => {
                    self.draining = true;
                    continue;
                }
                "interaction.completed" | "interaction.cancelled" => NativeEvent::Closed(None),
                "error" => NativeEvent::Error(error(packet).into()),
                "interaction.status_update" if field("status") == "failed" => {
                    NativeEvent::Error(error(packet).into())
                }
                "output.audio.append" if !field("data").is_empty() => NativeEvent::OutputAudio {
                    item_id: String::new(),
                    content_index: 0,
                    data: field("data").into(),
                },
                "output.transcript.start" if !id.is_empty() && id.len() <= 128 => {
                    let role = match field("source") {
                        "user" => "user",
                        "model" => "assistant",
                        _ => continue,
                    };
                    if self.transcripts.len() >= 64 {
                        return vec![NativeEvent::Error(
                            "Too many simultaneous Gemini transcripts".into(),
                        )];
                    }
                    self.transcripts.insert(id.into(), role);
                    continue;
                }
                "output.transcript.delta"
                    if field("transcription_type") != "interim" && !field("text").is_empty() =>
                {
                    let Some(&role) = self.transcripts.get(id) else {
                        continue;
                    };
                    NativeEvent::Entry {
                        id: format!("gemini:{id}"),
                        role,
                        text: field("text").into(),
                        append: true,
                        complete: false,
                    }
                }
                "output.transcript.stop" => {
                    let Some(role) = self.transcripts.remove(id) else {
                        continue;
                    };
                    NativeEvent::Entry {
                        id: format!("gemini:{id}"),
                        role,
                        text: String::new(),
                        append: true,
                        complete: true,
                    }
                }
                "function_call" => NativeEvent::ToolCall {
                    id: field("call_id").into(),
                    name: field("name").into(),
                    args: packet
                        .get("arguments")
                        .cloned()
                        .unwrap_or_else(|| json!({})),
                },
                _ => continue,
            };
            result.push(event);
        }
        result
    }
}

pub(super) async fn test_handshake(
    socket: &mut Socket,
    config: &NativeLiveConfig,
    voice: Option<&str>,
    definitions: &[crate::llm::ToolDefinition],
) -> Result<(), String> {
    let setup = create(
        &config.model,
        "Voice configuration check",
        voice,
        &DuplexHistory::default(),
        true,
        Some(definitions),
    );
    Interaction::default().open(socket, config, setup).await?;
    native::send(socket, complete()).await?;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            for packet in events(&native::receive(socket, config).await?) {
                match packet["event_type"].as_str() {
                    Some("interaction.completed") => return Ok(()),
                    Some("error") => return Err(config.safe_error(error(packet))),
                    _ => {}
                }
            }
        }
    })
    .await
    .map_err(|_| "Gemini did not confirm closing the test interaction")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live_analysis::{
        tests::fixture_live_socket, LiveEventKind, LiveOptions, LivePhase, LiveRoute,
        LiveSessionManager,
    };
    use futures::{SinkExt, StreamExt};
    use tokio_tungstenite::WebSocketStream;

    type Peer = WebSocketStream<tokio::net::TcpStream>;

    async fn pair() -> (Socket, Peer) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (client, server) = tokio::join!(fixture_live_socket(url), async {
            tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await
        });
        (client.unwrap(), server.unwrap())
    }

    async fn receive(peer: &mut Peer) -> Value {
        let message = peer.next().await.unwrap().unwrap();
        serde_json::from_str(message.to_text().unwrap()).unwrap()
    }

    #[tokio::test]
    async fn hangup_cancels_undelivered_input_before_the_transcript_drain() {
        use crate::live_analysis::LiveToolBridge;
        use tokio_util::sync::CancellationToken;
        struct WaitingControl(CancellationToken, CancellationToken);
        #[async_trait::async_trait]
        impl LiveToolBridge for WaitingControl {
            fn definitions(&self) -> Vec<crate::llm::ToolDefinition> {
                vec![crate::llm::ToolDefinition {
                    name: "computer_use".into(),
                    description: "fixture".into(),
                    parameters: json!({"type":"object","properties":{}}),
                }]
            }
            async fn execute(&self, _: &str, _: &str, _: Value) -> Result<String, String> {
                let _guard = self.1.clone().drop_guard();
                self.0.cancel();
                std::future::pending().await
            }
        }
        let (client, mut peer) = pair().await;
        let manager = LiveSessionManager::default();
        let (began, released) = (CancellationToken::new(), CancellationToken::new());
        let start = manager
            .start(
                "owner",
                LiveRoute::NativeSocket {
                    config: NativeLiveConfig {
                        protocol: NativeLiveProtocol::GeminiLive,
                        model: "gemini-live-duplex-1".into(),
                        api_key: "fixture".into(),
                        base_url: None,
                    },
                    socket: Box::new(client),
                },
                LiveOptions {
                    voice_conversation: true,
                    chat_tools: true,
                    tool_bridge: Some(std::sync::Arc::new(WaitingControl(
                        began.clone(),
                        released.clone(),
                    ))),
                    ..Default::default()
                },
            )
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            assert_eq!(receive(&mut peer).await["event_type"], "interaction.create");
            peer.send(Message::text(json!({"events":[
                {"event_type":"interaction.created","interaction_id":"created"},
                {"event_type":"output.transcript.start","transcript_id":"b","source":"user"},
                {"event_type":"output.transcript.delta","transcript_id":"b","transcription_type":"final","text":"Guide me"},
                {"event_type":"function_call","call_id":"pending","name":"computer_use","arguments":{}}
            ]}).to_string())).await.unwrap();
            began.cancelled().await;
            assert!(!start.text_input);
            assert!(manager.text("owner",&start.id,"unsupported".into()).await.is_err());
            let (stopped, _) = tokio::join!(manager.stop("owner",&start.id), async {
                while receive(&mut peer).await["event_type"] != "interaction.complete" {}
                // Deliberately withhold the close ACK until the control
                // future has been dropped, like the native approval guard.
                released.cancelled().await;
                peer.send(Message::text(json!({"events":[
                    {"event_type":"output.transcript.stop","transcript_id":"b"},
                    {"event_type":"interaction.completed"}
                ]}).to_string())).await.unwrap();
            });
            let stopped = stopped.unwrap();
            assert_eq!(stopped.phase, LivePhase::Stopped);
            assert_eq!(stopped.entries[0].text, "Guide me");
            assert!(stopped.entries[0].complete);
        }).await.unwrap();
    }

    #[tokio::test]
    async fn gemini_duplex_seeds_silently_and_resumes_the_same_interaction() {
        tokio::time::timeout(Duration::from_secs(10), exchange())
            .await
            .unwrap();
    }

    async fn exchange() {
        let db = crate::db::Database::open_memory().unwrap();
        let chat = db
            .create_conversation(&crate::conversation::CreateConversationInput {
                provider: "openai".into(),
                model: "test".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap()
            .id;
        db.conn().execute("INSERT INTO messages(id,conversation_id,role,content,sort_order) VALUES ('other-model',?1,'user','Earlier question',1)",[&chat]).unwrap();
        let config = NativeLiveConfig {
            protocol: NativeLiveProtocol::GeminiLive,
            model: "gemini-live-duplex-1".into(),
            api_key: "fixture-key".into(),
            base_url: None,
        };
        let request = config.request().unwrap();
        assert_eq!(request.uri().to_string(), ENDPOINT);
        assert_eq!(request.headers()["x-goog-api-key"], "fixture-key");
        let (client, mut peer) = pair().await;
        let (replacement, mut resumed) = pair().await;
        let manager = LiveSessionManager::default();
        let start = manager
            .start(
                "phone",
                LiveRoute::ResumableSocket {
                    config,
                    socket: Box::new(client),
                    replacement: Box::new(replacement),
                },
                LiveOptions {
                    voice_conversation: true,
                    chat_tools: true,
                    history: db.duplex_history(&chat, true).unwrap(),
                    conversation_id: Some(chat),
                    voice: Some("Fola".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let id = &start.id;
        let mut output = manager.subscribe("phone", id).unwrap();
        let setup = receive(&mut peer).await;
        assert_eq!(setup["event_type"], "interaction.create");
        assert_eq!(setup["store"], false);
        assert_eq!(setup["input_mode"], "silent");
        assert!(setup["input"]
            .as_str()
            .unwrap()
            .contains("Earlier question"));
        assert!(!setup["system_instruction"]
            .as_str()
            .unwrap()
            .contains("Earlier question"));
        assert_eq!(setup["tools"][0]["name"], "ask_nexa");
        let packet = |events: Value| Message::text(json!({"events":events}).to_string());
        peer.send(packet(json!([
            {"event_type":"interaction.created","interaction_id":"existing"},
            {"event_type":"function_call","call_id":"old","name":"ask_nexa","arguments":{"prompt":"Do this"}},
            {"event_type":"output.transcript.start","transcript_id":"a","source":"model"},
            {"event_type":"output.transcript.delta","transcript_id":"a","text":"Hello "},
            {"event_type":"output.audio.append","data":"AQACAA=="}
        ]))).await.unwrap();
        let denied = receive(&mut peer).await;
        assert_eq!(denied["event_type"], "function_result");
        assert_eq!(denied["is_error"], true);
        assert_eq!(denied["call_id"], "old");
        let silence = receive(&mut peer).await;
        assert_eq!(silence["event_type"], "input.audio.append");
        assert_eq!(
            B64.decode(silence["data"].as_str().unwrap()).unwrap(),
            vec![0; 6400]
        );
        assert!(manager
            .transcript("phone", id, "fake", "do this", false, true)
            .is_err());
        manager
            .truncate_playback("phone", id, "continuous-audio-0".into(), 0, 2)
            .unwrap();
        manager.audio("phone", id, vec![3, 0, 4, 0]).unwrap();
        assert_eq!(
            receive(&mut peer).await,
            json!({"event_type":"input.audio.append","data":"AwAEAA=="})
        );
        peer.send(packet(json!([
            {"event_type":"output.transcript.start","transcript_id":"b","source":"user"},
            {"event_type":"output.transcript.delta","transcript_id":"b","transcription_type":"interim","text":"ignore"},
            {"event_type":"output.transcript.delta","transcript_id":"b","transcription_type":"final","text":"Yes"},
            {"event_type":"interaction.requires_reconnection"}
        ]))).await.unwrap();
        peer.close(None).await.unwrap();
        assert_eq!(
            receive(&mut resumed).await,
            json!({"event_type":"interaction.connect","id":"existing"})
        );
        resumed
            .send(packet(json!([
                {"event_type":"interaction.connected"},
                {"event_type":"output.transcript.stop","transcript_id":"b"},
                {"event_type":"output.audio.append","data":"BQAGAA=="}
            ])))
            .await
            .unwrap();
        while let Ok(event) = output.recv().await {
            if let LiveEventKind::OutputAudio { item_id, data, .. } = event.kind {
                if data == "BQAGAA==" {
                    assert_eq!(item_id, "continuous-audio-1");
                    break;
                }
            }
        }
        let (snapshot, _) = tokio::join!(manager.stop("phone", id), async {
            assert_eq!(
                receive(&mut resumed).await["event_type"],
                "interaction.complete"
            );
            resumed
                .send(packet(json!([
                    {"event_type":"output.transcript.delta","transcript_id":"a","text":"world"},
                    {"event_type":"output.transcript.stop","transcript_id":"a"},
                    {"event_type":"interaction.completed"}
                ])))
                .await
                .unwrap();
        });
        let final_state = snapshot.unwrap();
        assert_eq!(final_state.phase, LivePhase::Stopped);
        assert_eq!(final_state.entries[0].text, "Hello world");
        assert_eq!(final_state.entries[1].text, "Yes");
        assert!(final_state.entries.iter().all(|entry| entry.complete));
    }
}
