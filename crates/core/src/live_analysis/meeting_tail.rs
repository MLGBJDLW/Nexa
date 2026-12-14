//! Finish audio already accepted by an ordinary native meeting. Do not start
//! another model response or run any actions while the microphone is stopping.
use super::{
    protocol, receive, send, Decoder, Input, NativeEvent, NativeLiveConfig, NativeLiveProtocol,
    Session, Socket,
};
use serde_json::json;
use std::time::Duration;
use tokio::sync::mpsc;

/// The same text accumulator spans normal playback and the final socket
/// drain. Only a completed response may replace the previous document.
pub(super) struct Draft<'a> {
    settings: Option<&'a crate::live_analysis::MeetingSettings>,
    id: String,
    text: String,
    text_complete: bool,
}

impl<'a> Draft<'a> {
    pub(super) fn new(settings: Option<&'a crate::live_analysis::MeetingSettings>) -> Self {
        Self {
            settings: settings.filter(|s| s.rolling()),
            id: String::new(),
            text: String::new(),
            text_complete: false,
        }
    }

    pub(super) fn clear(&mut self) {
        self.text.clear();
        self.id.clear();
        self.text_complete = false;
    }

    pub(super) fn finish_turn(
        &mut self,
        session: &Session,
        protocol: NativeLiveProtocol,
        event: &serde_json::Value,
    ) {
        // OpenAI and Qwen close a text part even when the enclosing response
        // was cancelled or ran out of tokens. Only a matching successful
        // response can commit it. Gemini closes the turn in serverContent.
        let confirmed = if protocol == NativeLiveProtocol::GeminiLive {
            event
                .pointer("/serverContent/turnComplete")
                .and_then(|v| v.as_bool())
                == Some(true)
        } else {
            event.pointer("/response/status").and_then(|v| v.as_str()) == Some("completed")
                && event
                    .pointer("/response/id")
                    .and_then(|v| v.as_str())
                    .is_none_or(|response| self.id.strip_prefix("output:") == Some(response))
        };
        if let Some(settings) = self.settings.filter(|_| confirmed && self.text_complete) {
            if !self.text.trim().is_empty()
                && self.text.chars().count() <= crate::live_analysis::MAX_ENTRY_CHARS
            {
                session.publish_result(settings, &self.text);
            }
        }
        self.clear();
    }

    pub(super) fn entry(
        &mut self,
        session: &Session,
        id: &str,
        role: &str,
        text: &str,
        append: bool,
        complete: bool,
    ) {
        if self.settings.is_none() || role != "assistant" {
            session.entry(id, role, text, append, complete);
            return;
        }
        if self.id != id || !append {
            id.clone_into(&mut self.id);
            self.text.clear();
        }
        if self.text.len() <= crate::live_analysis::MAX_ENTRY_CHARS * 4 {
            self.text.push_str(text);
        }
        self.text_complete = complete;
    }
}

pub(super) struct Pending<'a> {
    pub(super) draft: Draft<'a>,
    pub(super) audio: bool,
    pub(super) commits: usize,
    pub(super) transcripts: usize,
}

impl Pending<'_> {
    pub(super) async fn finish(
        mut self,
        session: &Session,
        config: &NativeLiveConfig,
        socket: &mut Socket,
        decoder: &mut Decoder,
        mut input: mpsc::Receiver<Input>,
    ) {
        let drain = async {
            input.close();
            while let Some(item) = input.recv().await {
                if let Input::Audio(pcm) = item {
                    send(socket, protocol::audio(config.protocol, &pcm)).await?;
                    self.audio = true;
                }
            }
            let gemini = config.protocol == NativeLiveProtocol::GeminiLive;
            if self.audio {
                let end = if gemini {
                    json!({"realtimeInput":{"audioStreamEnd":true}})
                } else {
                    self.commits += 1;
                    json!({"type":"input_audio_buffer.commit"})
                };
                send(socket, end).await?;
            }
            while (gemini && self.audio)
                || self.commits > 0
                || self.transcripts > 0
                || !self.draft.text.is_empty()
            {
                let value = receive(socket, config).await?;
                // OpenAI's automatic VAD can seal the buffer just before our
                // explicit commit. Still await the original item's transcript.
                if config.protocol == NativeLiveProtocol::OpenAiRealtime
                    && value["error"]["code"] == "input_audio_buffer_commit_empty"
                {
                    self.commits = self.commits.saturating_sub(1);
                    continue;
                }
                for event in decoder.parse(config.protocol, &value) {
                    match event {
                        NativeEvent::AudioCommitted => {
                            self.commits = self.commits.saturating_sub(1);
                            self.transcripts += 1;
                        }
                        NativeEvent::Entry {
                            id,
                            role,
                            text,
                            append,
                            complete,
                        } => {
                            self.draft
                                .entry(session, &id, role, &text, append, complete);
                            if role == "user" && complete {
                                self.transcripts = self.transcripts.saturating_sub(1);
                            }
                        }
                        NativeEvent::Interrupted => self.draft.clear(),
                        NativeEvent::TurnComplete => {
                            self.draft.finish_turn(session, config.protocol, &value);
                            if gemini {
                                self.audio = false;
                            }
                        }
                        NativeEvent::Error(message) => return Err(config.safe_error(&message)),
                        _ => {}
                    }
                }
            }
            Ok::<_, String>(())
        };
        let reason = match tokio::time::timeout(Duration::from_secs(6), drain).await {
            Ok(Ok(())) => return,
            Ok(Err(message)) => message,
            Err(_) => "Timed out waiting for final microphone captions".into(),
        };
        session.entry(
            "meeting:tail",
            "notice",
            &format!("{reason}. The last words may be incomplete."),
            false,
            true,
        );
    }
}

#[cfg(test)]
#[tokio::test]
async fn stop_after_one_packet_collects_the_last_native_meeting_caption() {
    use crate::live_analysis::{
        tests::fixture_live_socket, LiveOptions, LivePhase, LiveRoute, LiveSessionManager,
    };
    use futures::{SinkExt, StreamExt};
    use serde_json::Value;
    use tokio_tungstenite::tungstenite::Message;
    use NativeLiveProtocol::{GeminiLive, OpenAiRealtime, QwenRealtime};
    for protocol in [OpenAiRealtime, GeminiLive, QwenRealtime] {
        let manager = LiveSessionManager::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (client, peer) = tokio::join!(fixture_live_socket(url), async {
            tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await
        });
        let mut peer = peer.unwrap();
        let live = manager
            .start(
                "phone",
                LiveRoute::NativeSocket {
                    config: NativeLiveConfig {
                        protocol,
                        model: "fixture".into(),
                        api_key: "fixture".into(),
                        base_url: None,
                    },
                    socket: Box::new(client.unwrap()),
                },
                LiveOptions {
                    meeting: Some(
                        serde_json::from_value(json!({"skill":"minutes","language":"en"})).unwrap(),
                    ),
                    interval: Duration::from_secs(30),
                    ..Default::default()
                },
            )
            .unwrap();
        tokio::time::timeout(Duration::from_secs(4), async {
            let packet = |v: Value| Message::Text(v.to_string().into());
            if protocol == QwenRealtime {
                peer.send(packet(json!({"type":"session.created"}))).await.unwrap();
            }
            peer.next().await.unwrap().unwrap();
            peer.send(packet(if protocol == GeminiLive {json!({"setupComplete":{}})} else {json!({"type":"session.updated"})})).await.unwrap();
            while manager.input_state("phone", &live.id).unwrap().1 == LivePhase::Connecting {
                tokio::task::yield_now().await;
            }
            manager.audio("phone",&live.id,vec![2; live.sample_rate as usize / 5]).unwrap();
            if protocol == GeminiLive {
                peer.next().await.unwrap().unwrap();
                peer.send(packet(json!({"serverContent":{"modelTurn":{"parts":[{"text":"Before "}]}}}))).await.unwrap();
                while manager.input_state("phone", &live.id).unwrap().1 != LivePhase::Analyzing {
                    tokio::task::yield_now().await;
                }
            }
            let service = async {
                if protocol != GeminiLive { peer.next().await.unwrap().unwrap(); }
                let end = peer.next().await.unwrap().unwrap();
                if protocol == GeminiLive {
                    assert_eq!(end,packet(json!({"realtimeInput":{"audioStreamEnd":true}})));
                    peer.send(packet(json!({"serverContent":{"inputTranscription":{"text":"last words"},"modelTurn":{"parts":[{"text":"and after"}]},"turnComplete":true}}))).await.unwrap();
                } else {
                    assert_eq!(end,packet(json!({"type":"input_audio_buffer.commit"})));
                    let kind = if protocol == OpenAiRealtime { "response.output_text.done" } else { "response.text.done" };
                    for (id,status) in [("good","completed"), ("limit","incomplete"), ("stop","cancelled")] {
                        peer.send(packet(json!({"type":"response.created","response":{"id":id}}))).await.unwrap();
                        peer.send(packet(json!({"type":kind,"response_id":id,"text":id}))).await.unwrap();
                        peer.send(packet(json!({"type":"response.done","response":{"id":id,"status":status}}))).await.unwrap();
                    }
                    peer.send(packet(json!({"type":"input_audio_buffer.committed","item_id":"a"}))).await.unwrap();
                    peer.send(packet(json!({"type":"conversation.item.input_audio_transcription.completed","item_id":"a","transcript":"last words"}))).await.unwrap();
                }
            };
            let (ended, ()) = tokio::join!(manager.stop("phone", &live.id),service);
            let ended=ended.unwrap();
            assert_eq!(ended.phase,LivePhase::Stopped);
            assert!(ended.entries.iter().any(|e|e.complete && e.role=="user" && e.text=="last words"));
            if protocol == GeminiLive {
                assert_eq!(json!(ended)["meetingResult"]["text"], "Before and after");
            } else {
                assert_eq!(json!(ended)["meetingResult"]["text"], "good");
            }
            assert!(!ended.entries.iter().any(|e| e.role == "assistant"));
        }).await.unwrap();
    }
}
