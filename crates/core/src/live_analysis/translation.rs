//! Dedicated audio translation streams have no chat turns, tools or playback.
//! Keep their bilingual captions in the normal meeting log.
use super::{
    native::{handshake, receive, receive_frame, send, Reconnect, TranslationCaption},
    protocol::{audio, Decoder},
    socket::{LinkError, Socket},
    Input, LiveOptions, LivePhase, NativeLiveConfig, NativeLiveProtocol, Session, B64,
};
use base64::Engine;
use futures::{stream::FuturesUnordered, SinkExt, StreamExt};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::{sync::mpsc, time::Instant};
use tokio_tungstenite::tungstenite::Message;

fn setup(protocol: NativeLiveProtocol, options: &LiveOptions) -> Result<Value, String> {
    let meeting = options
        .meeting
        .as_ref()
        .ok_or("Missing translation settings")?;
    if protocol == NativeLiveProtocol::OpenAiRealtime {
        let target = match meeting.language.as_str() {
            "zh-CN" | "zh-TW" => "zh",
            language @ ("en" | "es" | "fr" | "de" | "ja" | "ko" | "pt" | "ru") => language,
            _ => return Err("Unsupported OpenAI translation language".into()),
        };
        // Translation has no prompt, voice or tool parameters. The dedicated
        // source transcription model is required for bilingual subtitles.
        return Ok(json!({"type":"session.update","session":{"audio":{
            "input":{"transcription":{"model":protocol.route().translation_transcriber}},
            "output":{"language":target}
        }}}));
    }
    let target = match meeting.language.as_str() {
        "zh-CN" => "zh-Hans",
        "zh-TW" => "zh-Hant",
        "pt" => "pt-BR",
        language => language,
    };
    let mut packet = json!({"setup":{
        "model":format!("models/{}",protocol.route().translator.as_deref().ok_or("Missing translation model")?),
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

async fn openai_handshake(
    socket: &mut Socket,
    config: &NativeLiveConfig,
    setup: &Value,
) -> Result<Option<Instant>, LinkError> {
    let mut created = false;
    loop {
        let event = receive(socket, config).await?;
        let session = &event["session"];
        match event["type"].as_str() {
            Some("session.created") if !created => {
                if session["type"] != "translation" || session["model"] != config.model.trim() {
                    return Err("Expected an OpenAI translation session".into());
                }
                send(socket, setup.clone())
                    .await
                    .map_err(LinkError::interrupted)?;
                created = true;
            }
            Some("session.updated") if created => {
                if session["audio"]["output"]["language"]
                    != setup["session"]["audio"]["output"]["language"]
                {
                    return Err("OpenAI did not confirm the requested translation language".into());
                }
                // OpenAI advertises a Unix expiry instead of a GoAway event.
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                return Ok(session["expires_at"].as_u64().and_then(|expires| {
                    let remaining = expires.checked_sub(now).filter(|secs| *secs > 30)?;
                    Instant::now().checked_add(Duration::from_secs(remaining - 20))
                }));
            }
            Some("error") => {
                return Err(config
                    .safe_error(
                        event["error"]["message"]
                            .as_str()
                            .unwrap_or("Translation setup failed"),
                    )
                    .into())
            }
            Some("session.closed") => return Err("OpenAI closed translation during setup".into()),
            _ => {}
        }
    }
}

struct Stream {
    socket: Socket,
    source: TranslationCaption,
    translated: TranslationCaption,
    sent_audio: bool,
    renew_at: Option<Instant>,
    offset_ms: u64,
}

impl Stream {
    async fn start(
        mut socket: Socket,
        config: &NativeLiveConfig,
        setup: &Value,
    ) -> Result<Self, LinkError> {
        let renew_at = if config.protocol == NativeLiveProtocol::OpenAiRealtime {
            tokio::time::timeout(
                Duration::from_secs(10),
                openai_handshake(&mut socket, config, setup),
            )
            .await
            .map_err(|_| {
                LinkError::interrupted("OpenAI did not acknowledge translation settings")
            })??
        } else {
            handshake(&mut socket, config, &mut Decoder::new(false), setup.clone()).await?;
            None
        };
        Ok(Self {
            socket,
            source: TranslationCaption::default(),
            translated: TranslationCaption::default(),
            sent_audio: false,
            renew_at,
            offset_ms: 0,
        })
    }

    async fn push(&mut self, config: &NativeLiveConfig, pcm: &[u8]) -> Result<(), LinkError> {
        let packet = if config.protocol == NativeLiveProtocol::OpenAiRealtime {
            json!({"type":"session.input_audio_buffer.append","audio":B64.encode(pcm)})
        } else {
            audio(config.protocol, pcm)
        };
        send(&mut self.socket, packet)
            .await
            .map_err(LinkError::interrupted)?;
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
        if config.protocol == NativeLiveProtocol::OpenAiRealtime {
            let (caption, role) = match event["type"].as_str() {
                Some("session.input_transcript.delta") => (&mut self.source, "user"),
                Some("session.output_transcript.delta") => (&mut self.translated, "assistant"),
                Some("session.closed") => return Err("OpenAI ended the translation stream".into()),
                _ => return Ok(()),
            };
            if let Some(text) = event["delta"].as_str() {
                let at_ms = event["elapsed_ms"]
                    .as_u64()
                    .map(|ms| ms.saturating_add(self.offset_ms));
                caption.append(session, role, text, at_ms);
            }
            return Ok(());
        }
        let content = &event["serverContent"];
        for (caption, key, role) in [
            (&mut self.source, "inputTranscription", "user"),
            (&mut self.translated, "outputTranscription", "assistant"),
        ] {
            let item = &content[key];
            if let Some(text) = item["text"].as_str() {
                caption.append(session, role, text, None);
            }
            if item["finished"] == true || content["turnComplete"] == true {
                caption.finish(session, role);
            }
        }
        Ok(())
    }

    async fn flush(&mut self, session: &Session, config: &NativeLiveConfig) -> Result<(), String> {
        if config.protocol == NativeLiveProtocol::OpenAiRealtime {
            send(&mut self.socket, json!({"type":"session.close"})).await?;
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                let event = tokio::time::timeout_at(deadline, receive(&mut self.socket, config))
                    .await
                    .map_err(|_| "OpenAI did not confirm translation closure")??;
                if event["type"] == "session.closed" {
                    return Ok(());
                }
                self.accept(session, config, &event)?;
            }
        }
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

    fn finish_captions(&mut self, session: &Session) {
        self.source.finish(session, "user");
        self.translated.finish(session, "assistant");
    }

    async fn finish(&mut self, session: &Session, config: &NativeLiveConfig) -> Result<(), String> {
        let result = self.flush(session, config).await;
        self.finish_captions(session);
        let _ = tokio::time::timeout(Duration::from_secs(1), self.socket.close(None)).await;
        result
    }

    async fn retire(&mut self, session: &Session, config: &NativeLiveConfig) {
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
    mut socket: Option<Socket>,
    mut input: mpsc::Receiver<Input>,
    mut reconnect: Reconnect,
) -> Result<(), String> {
    let setup = setup(config.protocol, options)?;
    // Keep retries bounded even when a server accepts every handshake and
    // immediately drops the new connection. Only a stable stream resets it.
    let delays = [500, 1000, 2000, 4000, 8000, 8000, 8000];
    let mut failures = 0;
    loop {
        let open = async {
            let socket = match socket.take() {
                Some(socket) => socket,
                None => reconnect.open(config).await?,
            };
            Stream::start(socket, config, &setup).await
        };
        let opened = tokio::select! {
            biased;
            _ = session.cancel.cancelled() => return Ok(()),
            result = open => result,
        };
        let failure = match opened {
            Ok(mut active) => {
                if failures > 0 {
                    active.offset_ms = session.started.elapsed().as_millis() as u64;
                }
                session.phase(LivePhase::Listening, None);
                let ready = Instant::now();
                let result = drive(
                    session,
                    config,
                    &setup,
                    &mut active,
                    &mut input,
                    &mut reconnect,
                )
                .await;
                let Err(error) = result else { return Ok(()) };
                if !session.reconnect_translation {
                    return Err(error.message);
                }
                active.finish_captions(session);
                if ready.elapsed() >= Duration::from_secs(30) {
                    failures = 0;
                }
                error
            }
            Err(error) => error,
        };
        if !session.reconnect_translation || !failure.transient || failures == delays.len() {
            return Err(failure.message);
        }
        if session.cancel.is_cancelled() {
            return Ok(());
        }
        session.phase(LivePhase::Connecting, None);
        // A failed write has ambiguous delivery. Neither previous input nor
        // audio captured during this gap may cross onto the new socket.
        while input.try_recv().is_ok() {}
        let wait = Duration::from_millis(delays[failures]);
        failures += 1;
        tokio::select! {
            _ = session.cancel.cancelled() => return Ok(()),
            _ = tokio::time::sleep(wait) => {}
        }
    }
}

async fn drive(
    session: &Session,
    config: &NativeLiveConfig,
    setup: &Value,
    active: &mut Stream,
    input: &mut mpsc::Receiver<Input>,
    reconnect: &mut Reconnect,
) -> Result<(), LinkError> {
    let mut replacing = FuturesUnordered::new();
    let mut draining = FuturesUnordered::new();
    let mut last_input = Instant::now();
    let mut probe_at = last_input + Duration::from_secs(10);
    let mut awaiting_pong = false;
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
                return result.map_err(Into::into);
            }
            Some(()) = draining.next(), if !draining.is_empty() => {}
            Some(replacement) = replacing.next(), if !replacing.is_empty() => {
                let mut next: Stream = replacement?;
                next.offset_ms = session.started.elapsed().as_millis() as u64;
                let mut previous = std::mem::replace(active, next);
                probe_at = Instant::now() + Duration::from_secs(10);
                awaiting_pong = false;
                draining.push(async move { previous.retire(session, config).await });
            }
            command = input.recv() => {
                let Some(Input::Audio(pcm)) = command else {
                    return Err("Translation accepts only microphone audio".into());
                };
                active.push(config, &pcm).await?;
                last_input = Instant::now();
            }
            result = receive_frame(&mut active.socket, config) => {
                probe_at = Instant::now() + Duration::from_secs(10);
                awaiting_pong = false;
                let Some(event) = result? else { continue };
                active.accept(session, config, &event)?;
                if config.protocol == NativeLiveProtocol::GeminiLive && event.get("goAway").is_some() {
                    active.renew_at = Some(Instant::now());
                }
            }
            _ = tokio::time::sleep_until(probe_at), if session.reconnect_translation => {
                // A network change can leave TCP half-open. Probe an otherwise
                // silent connection without fabricating billable speech.
                if awaiting_pong {
                    return Err(LinkError::interrupted("Translation connection timed out"));
                }
                tokio::time::timeout(Duration::from_secs(3), active.socket.send(Message::Ping(Default::default())))
                    .await.map_err(|_| LinkError::interrupted("Translation connection timed out"))?
                    .map_err(|_| LinkError::interrupted("Translation connection interrupted"))?;
                awaiting_pong = true;
                probe_at = Instant::now() + Duration::from_secs(5);
            }
            _ = tokio::time::sleep_until(active.renew_at.unwrap_or(last_input)),
                if active.renew_at.is_some() && replacing.is_empty() && draining.is_empty() => {
                // Warm the next socket while the old one still receives
                // PCM. Never replay a packet or copy old meeting history.
                let mut next = match &mut *reconnect {
                    Reconnect::Provider => Reconnect::Provider,
                    #[cfg(test)]
                    Reconnect::Fixture(next) => Reconnect::Fixture(next.take()),
                };
                replacing.push(async move { Stream::start(next.open(config).await?, config, setup).await });
            }
            _ = tokio::time::sleep_until(last_input + Duration::from_secs(100)), if replacing.is_empty() => {
                // Leave room before the 120-second idle cutoff. A muted
                // microphone must not generate billable synthetic silence.
                active.retire(session, config).await;
                let pcm = tokio::select! {
                    _ = session.cancel.cancelled() => return Ok(()),
                    Some(Input::Audio(pcm)) = input.recv() => pcm,
                };
                *active = tokio::select! {
                    _ = session.cancel.cancelled() => return Ok(()),
                    result = async { Stream::start(reconnect.open(config).await?, config, setup).await } => result?,
                };
                probe_at = Instant::now() + Duration::from_secs(10);
                awaiting_pong = false;
                active.offset_ms = session.started.elapsed().as_millis() as u64;
                active.push(config, &pcm).await?;
                last_input = Instant::now();
            }
        }
    }
}

#[cfg(test)]
#[path = "translation_recovery_tests.rs"]
mod recovery_tests;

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
    async fn openai_translation_uses_its_own_endpoint_and_drains_late_captions() {
        let protocol = NativeLiveProtocol::OpenAiRealtime;
        let model = "gpt-realtime-translate";
        let config = || NativeLiveConfig {
            protocol,
            model: model.into(),
            api_key: "test-token".into(),
            base_url: None,
        };
        let request = config().request().unwrap();
        assert_eq!(
            request.uri().to_string(),
            "wss://api.openai.com/v1/realtime/translations?model=gpt-realtime-translate"
        );
        assert_eq!(request.headers()["Authorization"], "Bearer test-token");
        assert!(protocol.validate_voice(model, Some("marin")).is_err());
        assert!(NativeLiveConfig {
            base_url: Some("https://proxy.example/v1".into()),
            ..config()
        }
        .request()
        .is_err());
        assert!(NativeLiveConfig {
            protocol: NativeLiveProtocol::GeminiLive,
            ..config()
        }
        .request()
        .is_err());
        assert!(NativeLiveConfig {
            api_key: String::new(),
            ..config()
        }
        .request()
        .is_err());
        assert!(
            !protocol.supports_function_tools(model)
                && !protocol.supports_session_delegation(model)
        );
        let manager = LiveSessionManager::default();
        assert!(manager
            .start("test", LiveRoute::Native(config()), LiveOptions::default())
            .is_err());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (client, server) = tokio::join!(fixture_live_socket(url), async {
            tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await
        });
        let mut server = server.unwrap();
        let call = manager
            .start(
                "test",
                LiveRoute::NativeSocket {
                    config: config(),
                    socket: Box::new(client.unwrap()),
                },
                LiveOptions {
                    meeting: Some(
                        serde_json::from_value(json!({"skill":"translate","language":"zh-CN"}))
                            .unwrap(),
                    ),
                    purpose: "Keep local".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        let mut events = manager.subscribe("test", &call.id).unwrap();
        assert_eq!(call.sample_rate, 24000);
        assert!(manager
            .frame("test", &call.id, "image/png", "ignored")
            .is_err());
        assert!(manager
            .transcript("test", &call.id, "bad", "ignore", false, true)
            .is_err());
        let packet = |v: Value| Message::Text(v.to_string().into());
        let parse = |m: Message| serde_json::from_str::<Value>(m.to_text().unwrap()).unwrap();
        let replay = async {
            server.send(packet(json!({"type":"session.created","session":{"type":"translation","model":model}}))).await.unwrap();
            let update = parse(server.next().await.unwrap().unwrap());
            assert_eq!(
                update,
                json!({"type":"session.update","session":{"audio":{
                    "input":{"transcription":{"model":"gpt-realtime-whisper"}},
                    "output":{"language":"zh"}
                }}})
            );
            manager.audio("test", &call.id, vec![1, 0]).unwrap();
            server
                .send(packet(
                    json!({"type":"session.updated","session":update["session"]}),
                ))
                .await
                .unwrap();
            assert_eq!(
                parse(server.next().await.unwrap().unwrap()),
                json!({"type":"session.input_audio_buffer.append","audio":"AQA="})
            );
            for event in [
                json!({"type":"session.input_transcript.delta","delta":"hi","elapsed_ms":200}),
                json!({"type":"session.output_transcript.delta","delta":"你","elapsed_ms":400}),
                json!({"type":"session.output_audio.delta","delta":"AAAB"}),
                json!({"type":"session.input_transcript.delta","delta":" there","elapsed_ms":200}),
            ] {
                server.send(packet(event)).await.unwrap();
            }
            let (result, ()) = tokio::join!(manager.stop("test", &call.id), async {
                assert_eq!(
                    parse(server.next().await.unwrap().unwrap()),
                    json!({"type":"session.close"})
                );
                server.send(packet(json!({"type":"session.output_transcript.delta","delta":"好","elapsed_ms":400}))).await.unwrap();
                server
                    .send(packet(json!({"type":"session.closed"})))
                    .await
                    .unwrap();
            });
            let ended = result.unwrap();
            assert_eq!(ended.phase, LivePhase::Stopped);
            assert_eq!(ended.entries.len(), 2);
            assert_eq!(ended.entries[0].text, "hi there");
            assert_eq!(ended.entries[0].at_ms, 200);
            assert_eq!(ended.entries[1].text, "你好");
            assert_eq!(ended.entries[1].at_ms, 400);
            assert!(ended.entries.iter().all(|e| e.complete));
            while let Ok(event) = events.try_recv() {
                assert!(!matches!(event.kind, LiveEventKind::OutputAudio { .. }));
            }
        };
        tokio::time::timeout(Duration::from_secs(8), replay)
            .await
            .unwrap();
    }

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
        assert!(config()
            .protocol
            .validate_voice(&config().model, Some("Kore"))
            .is_err());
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
