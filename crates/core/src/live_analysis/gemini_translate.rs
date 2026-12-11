//! Gemini Live Translate is an audio-only stream. It has no chat turns, tools,
//! or resumable history. Keep its bilingual captions in the normal meeting log.
use super::{
    native::{handshake, receive, send, Reconnect},
    protocol::{audio, Decoder},
    socket::Socket,
    Input, LiveOptions, LivePhase, NativeLiveConfig, Session, MAX_ENTRY_CHARS,
};
use futures::{stream::FuturesUnordered, StreamExt};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::{sync::mpsc, time::Instant};

fn setup(options: &LiveOptions) -> Result<Value, String> {
    let meeting = options
        .meeting
        .as_ref()
        .ok_or("Missing translation settings")?;
    let target = match meeting.language.as_str() {
        "zh-CN" => "zh-Hans",
        "zh-TW" => "zh-Hant",
        "pt" => "pt-BR",
        language => language,
    };
    let mut packet = json!({"setup":{
        "model":"models/gemini-4-live-translate",
        "inputAudioTranscription":{}, "outputAudioTranscription":{},
        "generationConfig":{
            "responseModalities":["AUDIO"],
            "translationConfig":{"targetLanguageCode":target, "echoTargetLanguage":false},
            // The provider requires audio output. A fixed voice avoids
            // replicating the speakers. Only the captions are consumed.
            "speechConfig":{"voiceConfig":{"prebuiltVoiceConfig":{"voiceName":"Kore"}}}
        }
    }});
    if !options.purpose.trim().is_empty() {
        packet["setup"]["systemInstruction"] = json!({"parts":[{"text":format!(
            "Use this terminology and context when translating to {target}: {}", options.purpose.trim()
        )}]});
    }
    Ok(packet)
}

#[derive(Default)]
struct Caption {
    id: String,
    len: usize,
}

impl Caption {
    fn append(&mut self, session: &Session, role: &str, mut text: &str) {
        while !text.is_empty() {
            if self.id.is_empty() {
                self.id = format!("translate:{role}:{}", uuid::Uuid::new_v4().simple());
            }
            let end = text
                .char_indices()
                .nth(MAX_ENTRY_CHARS - self.len)
                .map_or(text.len(), |(end, _)| end);
            self.len += text[..end].chars().count();
            session.entry(&self.id, role, &text[..end], true, false);
            text = &text[end..];
            if self.len == MAX_ENTRY_CHARS {
                self.finish(session, role);
            }
        }
    }

    fn finish(&mut self, session: &Session, role: &str) {
        if self.len > 0 {
            session.entry(&self.id, role, "", true, true);
            *self = Self::default();
        }
    }
}

struct Stream {
    socket: Socket,
    source: Caption,
    translated: Caption,
    sent_audio: bool,
}

impl Stream {
    async fn start(
        mut socket: Socket,
        config: &NativeLiveConfig,
        setup: &Value,
    ) -> Result<Self, String> {
        handshake(&mut socket, config, &mut Decoder::new(false), setup.clone()).await?;
        Ok(Self {
            socket,
            source: Caption::default(),
            translated: Caption::default(),
            sent_audio: false,
        })
    }

    async fn push(&mut self, config: &NativeLiveConfig, pcm: &[u8]) -> Result<(), String> {
        send(&mut self.socket, audio(config.protocol, pcm)).await?;
        self.sent_audio = true;
        Ok(())
    }

    fn accept(
        &mut self,
        session: &Session,
        config: &NativeLiveConfig,
        event: &Value,
    ) -> Result<(), String> {
        if let Some(error) = event.get("error") {
            return Err(
                config.safe_error(error["message"].as_str().unwrap_or("Translation failed"))
            );
        }
        let content = &event["serverContent"];
        for (caption, key, role) in [
            (&mut self.source, "inputTranscription", "user"),
            (&mut self.translated, "outputTranscription", "assistant"),
        ] {
            let item = &content[key];
            if let Some(text) = item["text"].as_str() {
                caption.append(session, role, text);
            }
            if item["finished"] == true || content["turnComplete"] == true {
                caption.finish(session, role);
            }
        }
        Ok(())
    }

    async fn flush(&mut self, session: &Session, config: &NativeLiveConfig) -> Result<(), String> {
        if self.sent_audio {
            send(
                &mut self.socket,
                json!({"realtimeInput":{"audioStreamEnd":true}}),
            )
            .await?;
            // There is no separate stream-end acknowledgment. Bound the wait
            // for trailing captions even when no speech was detected.
            let deadline = Instant::now() + Duration::from_secs(5);
            while let Ok(event) =
                tokio::time::timeout_at(deadline, receive(&mut self.socket, config)).await
            {
                let event = event?;
                self.accept(session, config, &event)?;
                if event["serverContent"]["turnComplete"] == true {
                    break;
                }
            }
        }
        Ok(())
    }

    async fn finish(mut self, session: &Session, config: &NativeLiveConfig) -> Result<(), String> {
        let result = self.flush(session, config).await;
        self.source.finish(session, "user");
        self.translated.finish(session, "assistant");
        let _ = tokio::time::timeout(Duration::from_secs(1), self.socket.close(None)).await;
        result
    }

    async fn retire(self, session: &Session, config: &NativeLiveConfig) {
        // A provider deadline on the previous socket must not end the new one.
        if self.finish(session, config).await.is_err() {
            session.entry(
                &uuid::Uuid::new_v4().to_string(),
                "notice",
                "The previous translation stream closed early. Its final captions may be incomplete.",
                false,
                true,
            );
        }
    }
}

pub(super) async fn run(
    session: &Session,
    config: &NativeLiveConfig,
    options: &LiveOptions,
    socket: Socket,
    mut input: mpsc::Receiver<Input>,
    mut reconnect: Reconnect,
) -> Result<(), String> {
    let setup = setup(options)?;
    let mut active = tokio::select! {
        _ = session.cancel.cancelled() => return Ok(()),
        result = Stream::start(socket, config, &setup) => result?,
    };
    session.phase(LivePhase::Listening, None);
    let mut replacing = FuturesUnordered::new();
    let mut draining = FuturesUnordered::new();
    let mut last_input = Instant::now();
    loop {
        tokio::select! {
            _ = session.cancel.cancelled() => {
                input.close();
                while let Some(Input::Audio(pcm)) = input.recv().await {
                    active.push(config, &pcm).await?;
                }
                let (result, ()) = tokio::join!(active.finish(session, config), async {
                    while draining.next().await.is_some() {}
                });
                return result;
            }
            Some(()) = draining.next(), if !draining.is_empty() => {}
            Some(replacement) = replacing.next(), if !replacing.is_empty() => {
                let previous = std::mem::replace(&mut active, replacement?);
                draining.push(previous.retire(session, config));
            }
            command = input.recv() => {
                let Some(Input::Audio(pcm)) = command else {
                    return Err("Gemini Live Translate accepts only microphone audio".into());
                };
                active.push(config, &pcm).await?;
                last_input = Instant::now();
            }
            result = receive(&mut active.socket, config) => {
                let event = result?;
                active.accept(session, config, &event)?;
                if event.get("goAway").is_some() && replacing.is_empty() && draining.is_empty() {
                    // Warm the next socket while the old one still receives
                    // PCM. Never replay a packet or copy old meeting history.
                    let mut next = match &mut reconnect {
                        Reconnect::Provider => Reconnect::Provider,
                        #[cfg(test)]
                        Reconnect::Fixture(next) => Reconnect::Fixture(next.take()),
                    };
                    let setup = &setup;
                    replacing.push(async move { Stream::start(next.open(config).await?, config, setup).await });
                }
            }
            _ = tokio::time::sleep_until(last_input + Duration::from_secs(100)), if replacing.is_empty() => {
                // Leave room before the 120-second idle cutoff. A muted
                // microphone must not generate billable synthetic silence.
                active.retire(session, config).await;
                let pcm = tokio::select! {
                    _ = session.cancel.cancelled() => return Ok(()),
                    Some(Input::Audio(pcm)) = input.recv() => pcm,
                };
                active = tokio::select! {
                    _ = session.cancel.cancelled() => return Ok(()),
                    result = async { Stream::start(reconnect.open(config).await?, config, &setup).await } => result?,
                };
                active.push(config, &pcm).await?;
                last_input = Instant::now();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live_analysis::{
        tests::fixture_live_socket, LiveEventKind, LiveRoute, LiveSessionManager,
        NativeLiveProtocol,
    };
    use futures::SinkExt;
    use tokio_tungstenite::tungstenite::Message;

    #[tokio::test]
    async fn gemini_translation_rotates_without_replay_and_flushes_both_transcripts() {
        let config = || NativeLiveConfig {
            protocol: NativeLiveProtocol::GeminiLive,
            model: "gemini-4-live-translate".into(),
            api_key: "test".into(),
            base_url: None,
        };
        let manager = LiveSessionManager::default();
        assert!(manager
            .start("test", LiveRoute::Native(config()), LiveOptions::default())
            .is_err());
        assert!(!config().protocol.supports_function_tools(&config().model));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let pair = || async {
            let url = format!("ws://{}", listener.local_addr().unwrap());
            let (client, server) = tokio::join!(fixture_live_socket(url), async {
                tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await
            });
            (Box::new(client.unwrap()), server.unwrap())
        };
        let (socket, mut first) = pair().await;
        let (replacement, mut second) = pair().await;
        let call = manager
            .start(
                "test",
                LiveRoute::ResumableSocket {
                    config: config(),
                    socket,
                    replacement,
                },
                LiveOptions {
                    meeting: Some(
                        serde_json::from_value(json!({"skill":"translate","language":"zh-TW"}))
                            .unwrap(),
                    ),
                    purpose: "Keep Nexa untranslated".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(call.sample_rate, 16000);
        assert!(manager
            .frame("test", &call.id, "image/png", "ignored")
            .is_err());
        assert!(manager
            .transcript("test", &call.id, "bad", "ignore", false, true)
            .is_err());
        let mut events = manager.subscribe("test", &call.id).unwrap();
        let packet = |v: Value| Message::Text(v.to_string().into());
        let parse = |m: Message| serde_json::from_str::<Value>(m.to_text().unwrap()).unwrap();
        let replay = async {
            let initial = parse(first.next().await.unwrap().unwrap());
            let start = &initial["setup"];
            assert_eq!(start["model"], "models/gemini-4-live-translate");
            assert_eq!(
                start["generationConfig"]["translationConfig"],
                json!({"targetLanguageCode":"zh-Hant","echoTargetLanguage":false})
            );
            assert_eq!(
                start["generationConfig"]["speechConfig"]["voiceConfig"]["prebuiltVoiceConfig"]
                    ["voiceName"],
                "Kore"
            );
            assert_eq!(start["inputAudioTranscription"], json!({}));
            assert_eq!(start["outputAudioTranscription"], json!({}));
            for field in [
                "tools",
                "sessionResumption",
                "contextWindowCompression",
                "historyConfig",
            ] {
                assert!(start.get(field).is_none());
            }
            manager.audio("test", &call.id, vec![1, 0]).unwrap();
            first
                .send(packet(json!({"setupComplete":{}})))
                .await
                .unwrap();
            assert_eq!(
                parse(first.next().await.unwrap().unwrap()),
                audio(config().protocol, &[1, 0])
            );
            first.send(packet(json!({"serverContent":{"inputTranscription":{"text":"hello"},"outputTranscription":{"text":"你"},"modelTurn":{"parts":[{"inlineData":{"mimeType":"audio/pcm;rate=24000","data":"AAAA"}}]}}}))).await.unwrap();
            first
                .send(packet(json!({"goAway":{"timeLeft":"50s"}})))
                .await
                .unwrap();
            assert_eq!(parse(second.next().await.unwrap().unwrap()), initial);
            second
                .send(packet(json!({"setupComplete":{}})))
                .await
                .unwrap();
            let flush = json!({"realtimeInput":{"audioStreamEnd":true}});
            assert_eq!(parse(first.next().await.unwrap().unwrap()), flush);
            first.send(packet(json!({"serverContent":{"outputTranscription":{"text":"好"},"turnComplete":true}}))).await.unwrap();
            manager.audio("test", &call.id, vec![2, 0]).unwrap();
            assert_eq!(
                parse(second.next().await.unwrap().unwrap()),
                audio(config().protocol, &[2, 0])
            );
            let (result, ()) = tokio::join!(manager.stop("test", &call.id), async {
                assert_eq!(parse(second.next().await.unwrap().unwrap()), flush);
                second.send(packet(json!({"serverContent":{"inputTranscription":{"text":"end"},"outputTranscription":{"text":"結束"},"turnComplete":true}}))).await.unwrap();
            });
            let ended = result.unwrap();
            assert_eq!(ended.phase, LivePhase::Stopped);
            assert_eq!(ended.entries.len(), 4);
            for (role, text) in [
                ("user", "hello"),
                ("assistant", "你好"),
                ("user", "end"),
                ("assistant", "結束"),
            ] {
                assert!(ended
                    .entries
                    .iter()
                    .any(|e| e.role == role && e.text == text && e.complete));
            }
            while let Ok(event) = events.try_recv() {
                assert!(!matches!(event.kind, LiveEventKind::OutputAudio { .. }));
            }
        };
        tokio::time::timeout(Duration::from_secs(8), replay)
            .await
            .unwrap();
    }
}
