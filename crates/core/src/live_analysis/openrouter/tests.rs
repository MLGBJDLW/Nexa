use super::*;
use crate::live_analysis::{
    delegation, native,
    protocol::{Decoder, NativeEvent},
    socket, voice_input, LiveMode,
};
use base64::Engine;
use std::time::{Duration, Instant};

const MODEL: &str = "openai/gpt-realtime-2.1-mini";
const DUPLEX: &str = "google/gemini-live-duplex-1";
const BASE: &str = "https://openrouter.ai/api/v1";

fn config(model: &str) -> NativeLiveConfig {
    NativeLiveConfig {
        protocol: ROUTER,
        api_key: "fixture-secret".into(),
        model: model.into(),
        base_url: Some(BASE.into()),
    }
}

#[test]
fn openrouter_live_fixed_destination_and_reviewed_catalog_only() {
    use crate::llm::ProviderType::OpenRouter;
    assert_eq!(ROUTER.mode(), LiveMode::OpenRouterRealtime);
    assert_eq!(serde_json::to_value(ROUTER).unwrap(), "openRouterRealtime");
    assert_eq!(ROUTER.sample_rate(), 24000);
    assert!(NativeLiveProtocol::duplex_catalog(OpenRouter, None, false).is_empty());
    let catalog = NativeLiveProtocol::duplex_catalog(OpenRouter, Some(BASE), true);
    assert!(catalog[&ROUTER].contains(&DUPLEX));
    assert!(catalog[&ROUTER].contains(&MODEL));
    for model in &catalog[&ROUTER] {
        let request = config(model).request().unwrap();
        assert!(!request.uri().to_string().contains("provider="));
        let request = config(model).request_with_transcription(true).unwrap();
        let url = url::Url::parse(&request.uri().to_string()).unwrap();
        assert_eq!(url.scheme(), "wss");
        assert_eq!(url.host_str(), Some("openrouter.ai"));
        assert_eq!(url.path(), "/api/alpha/realtime");
        assert_eq!(
            url.query_pairs().count(),
            1 + usize::from(correlated(model))
        );
        let provider = url
            .query_pairs()
            .find(|(key, _)| key == "provider")
            .map(|(_, value)| value.into_owned());
        assert_eq!(
            provider.as_deref(),
            correlated(model).then_some(r#"{"only":["openai"]}"#)
        );
        assert_eq!(url.query_pairs().next().unwrap().1, *model);
        assert_eq!(request.headers()["Authorization"], "Bearer fixture-secret");
        assert!(!url.as_str().contains("fixture-secret"));
        assert!(validate_options(
            model,
            &LiveOptions {
                voice_conversation: true,
                ..Default::default()
            }
        )
        .is_ok());
    }
    for invalid in [
        "https://openrouter.ai.invalid/api/v1",
        "http://openrouter.ai/api/v1",
        "https://openrouter.ai/api/v1?model=other",
        "https://openrouter.ai:444/api/v1",
        "https://name@openrouter.ai/api/v1",
        "https://openrouter.ai/api/alpha/realtime",
    ] {
        let mut cfg = config(MODEL);
        cfg.base_url = Some(invalid.into());
        assert!(cfg.request().is_err());
        assert!(!NativeLiveProtocol::for_connection(OpenRouter, Some(invalid)).contains(&ROUTER));
    }
    assert!(ROUTER
        .connection_endpoint(Some(BASE), Some("wss://example.invalid"))
        .is_err());
    assert!(config("openai/unknown").request().is_err());
    assert!(config("openai/gpt-realtime-2.1-mini?provider=other")
        .request()
        .is_err());
}

#[test]
fn openrouter_live_voice_keeps_workspace_routing_but_input_only_requires_asr() {
    let mut options = LiveOptions {
        voice_conversation: true,
        ..Default::default()
    };
    for input_only in [false, true] {
        options.input_only = input_only;
        let required = transcribe(&options);
        assert_eq!(required, input_only);
        let cfg = config(MODEL);
        let mut packet = cfg.setup("hello", true, false);
        configure_transcription(&cfg, &mut packet, required);
        assert_eq!(
            packet
                .pointer("/session/audio/input/transcription")
                .is_some(),
            required
        );
        assert_eq!(
            cfg.request_with_transcription(required)
                .unwrap()
                .uri()
                .to_string()
                .contains("provider="),
            required
        );
    }
    let cfg = config("x-ai/grok-voice");
    let mut packet = cfg.setup("hello", true, false);
    configure_transcription(&cfg, &mut packet, false);
    assert_eq!(
        packet["session"]["audio"]["input"]["transcription"],
        json!({})
    );
}

#[test]
fn openrouter_live_model_specific_media_and_tools() {
    let image = Frame {
        captured: None,
        received: Instant::now(),
        sequence: 1,
        desktop_number: None,
        mime_type: "image/jpeg".into(),
        data: "cGl4ZWxz".into(),
    };
    assert_eq!(
        protocol::audio(ROUTER, &[1, 2]),
        json!({"type":"input_audio_buffer.append","audio":"AQI="})
    );
    for model in ["openai/gpt-realtime-2.1", MODEL] {
        let cfg = config(model);
        assert!(voice_input::supported(ROUTER, model));
        let packet = cfg.setup("hello", true, true);
        assert_eq!(packet["session"]["type"], "realtime");
        assert_eq!(
            packet["session"]["audio"]["input"]["transcription"]["model"],
            "gpt-transcribe"
        );
        assert_eq!(packet["session"]["tools"][0]["type"], "function");
        assert_eq!(
            cfg.frame_event(&image, "f1").unwrap()["item"]["content"][0]["type"],
            "input_image"
        );
    }
    for model in [
        DUPLEX,
        "google/gemini-live-1",
        "google/gemini-3.8-live",
        "google/gemini-4-live",
    ] {
        let cfg = config(model);
        assert!(!voice_input::supported(ROUTER, model));
        assert!(!cfg.gemini_duplex());
        assert!(!cfg.supports_truncate());
        assert_eq!(
            cfg.frame_event(&image, "f1").unwrap(),
            json!({"type":"input_video_buffer.append","video":"cGl4ZWxz"})
        );
        let setup = cfg.setup("hello", true, true);
        assert_eq!(setup["session"]["output_modalities"], json!(["audio"]));
        assert!(setup["session"]["audio"]["input"]
            .get("turn_detection")
            .is_none());
        assert_eq!(accepts_text(model), model != DUPLEX);
    }
    for model in [
        "x-ai/grok-voice",
        "elevenlabs/realtime-v1-max",
        "meta/muse-realtime-voice-1.0",
    ] {
        let cfg = config(model);
        assert_eq!(
            cfg.setup("hello", true, false)["session"]["audio"]["input"]["transcription"],
            json!({})
        );
        assert!(cfg.frame_event(&image, "f").is_none());
    }
    for model in [
        "qwen/qwen3.8-omni-flash-realtime",
        "fish-audio/realtime-1-mini",
        "microsoft/azure-realtime",
    ] {
        assert!(
            config(model).setup("hello", true, false)["session"]["audio"]["input"]
                .get("transcription")
                .is_none()
        );
    }
    assert!(config("openai/gpt-live-1.2").uses_gpt_live());
}

#[test]
fn openrouter_live_google_calls_are_immediate_and_ga_cancellations_discard_calls() {
    let call = json!({"type":"response.function_call_arguments.done","name":"read","call_id":"call","arguments":"{}"});
    let transcript = json!({"type":"conversation.item.input_audio_transcription.completed","item_id":null,"transcript":"hello"});
    let mut decoder = Decoder::new(true);
    decoder.configure_router(&config(DUPLEX));
    assert!(matches!(
        decoder.parse(ROUTER, &call).as_slice(),
        [NativeEvent::ToolCall { .. }]
    ));
    let result = delegation::tool_result(&config(DUPLEX), "read", "call", Ok("done"), true);
    assert_eq!(result["item"]["type"], "function_call_output");
    let id = |events: Vec<NativeEvent>| match events.as_slice() {
        [NativeEvent::Entry { id, .. }] => id.clone(),
        _ => panic!("missing transcript"),
    };
    assert_ne!(
        id(decoder.parse(ROUTER, &transcript)),
        id(decoder.parse(ROUTER, &transcript))
    );
    for kind in [
        "openrouter.session.started",
        "openrouter.session.cost",
        "openrouter.keepalive",
    ] {
        assert!(decoder.parse(ROUTER, &json!({"type":kind})).is_empty());
    }
    let mut standard = Decoder::new(true);
    standard.configure_router(&config(MODEL));
    assert!(standard.parse(ROUTER, &call).is_empty());
    assert!(matches!(
        standard
            .parse(
                ROUTER,
                &json!({"type":"response.done","response":{"status":"cancelled"}})
            )
            .as_slice(),
        [NativeEvent::TurnComplete]
    ));
}

#[tokio::test]
async fn openrouter_live_ignored_required_option_cannot_authorize_caller_input() {
    use crate::live_analysis::tests::fixture_live_socket;
    use futures::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    for require_asr in [false, true] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (client, server) = tokio::join!(fixture_live_socket(url), async {
            tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await
        });
        let mut peer = server.unwrap();
        let mut socket = client.unwrap();
        let cfg = config(MODEL);
        let mut setup = cfg.setup("hello", true, false);
        configure_transcription(&cfg, &mut setup, require_asr);
        let mut decoder = Decoder::new(true);
        let (result, ()) = tokio::join!(
            native::handshake(&mut socket, &cfg, &mut decoder, setup),
            async {
                let packet = peer.next().await.unwrap().unwrap();
                let payload: Value = serde_json::from_str(packet.to_text().unwrap()).unwrap();
                assert_eq!(
                    payload
                        .pointer("/session/audio/input/transcription")
                        .is_some(),
                    require_asr
                );
                peer.send(Message::Text(
                    json!({"type":"error","error":{"code":"session_option_ignored"}})
                        .to_string()
                        .into(),
                ))
                .await
                .unwrap();
                peer.send(Message::Text(
                    json!({"type":"session.updated"}).to_string().into(),
                ))
                .await
                .unwrap();
            }
        );
        assert_eq!(result.is_err(), require_asr);
    }
}

#[tokio::test]
async fn openrouter_live_duplex_loopback_streams_while_speaking_and_closes() {
    use crate::live_analysis::{
        tests::fixture_live_socket, LiveEventKind, LiveRoute, LiveSessionManager,
    };
    use futures::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    tokio::time::timeout(Duration::from_secs(8), async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (client, server) = tokio::join!(fixture_live_socket(url), async {
            tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await
        });
        let mut peer = server.unwrap();
        let manager = LiveSessionManager::default();
        let opened = manager
            .start(
                "fixture",
                LiveRoute::NativeSocket {
                    config: config(DUPLEX),
                    socket: Box::new(client.unwrap()),
                },
                LiveOptions {
                    voice_conversation: true,
                    interval: Duration::from_secs(1),
                    ..Default::default()
                },
            )
            .unwrap();
        let id = &opened.id;
        let mut events = manager.subscribe("fixture", id).unwrap();
        assert!(!opened.text_input);
        let parse =
            |packet: Message| serde_json::from_str::<Value>(packet.to_text().unwrap()).unwrap();
        let setup = parse(peer.next().await.unwrap().unwrap());
        assert_eq!(setup["type"], "session.update");
        for msg in [
            json!({"type":"openrouter.session.started","session_id":"test"}),
            json!({"type":"openrouter.keepalive"}),
            json!({"type":"session.updated"}),
            json!({"type":"response.created","response":{"id":"r"}}),
            json!({"type":"response.output_audio.delta","item_id":"part","delta":"AQI="}),
        ] {
            peer.send(Message::Text(msg.to_string().into()))
                .await
                .unwrap();
        }
        loop {
            if let LiveEventKind::OutputAudio { data, .. } = events.recv().await.unwrap().kind {
                assert_eq!(data, "AQI=");
                break;
            }
        }
        assert!(manager
            .text("fixture", id, "unsupported".into())
            .await
            .is_err());
        manager.audio("fixture", id, vec![0, 0]).unwrap();
        let audio = parse(peer.next().await.unwrap().unwrap());
        assert_eq!(audio, protocol::audio(ROUTER, &[0, 0]));
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode_image(&image::RgbImage::new(32, 32))
            .unwrap();
        let encoded = base64::engine::general_purpose::STANDARD.encode(jpeg);
        manager
            .frame("fixture", id, "image/jpeg", &encoded)
            .unwrap();
        let video = parse(peer.next().await.unwrap().unwrap());
        assert_eq!(
            video,
            json!({"type":"input_video_buffer.append","video":encoded})
        );
        peer.send(Message::Text(
            json!({"type":"input_audio_buffer.speech_started"})
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
        while !matches!(
            events.recv().await.unwrap().kind,
            LiveEventKind::PlaybackInterrupted
        ) {}
        manager.stop("fixture", id).await.unwrap();
        assert!(matches!(
            peer.next().await.unwrap().unwrap(),
            Message::Close(_)
        ));
    })
    .await
    .unwrap();
}

/// Opt-in only. This test can incur realtime charges. It never loads a chat,
/// records the microphone, captures the screen, or writes returned audio.
#[tokio::test]
#[ignore = "uses the selected OpenRouter API account and may incur charges"]
async fn openrouter_live_configured_audio() {
    if std::env::var("NEXA_TEST_OPENROUTER_LIVE").as_deref() != Ok("1") {
        return;
    }
    let model = std::env::var("NEXA_TEST_OPENROUTER_MODEL").unwrap_or_else(|_| MODEL.into());
    assert!(
        ROUTER.profile(&model).is_some(),
        "Choose a reviewed realtime model"
    );
    let mut cfg = config(&model);
    cfg.api_key = {
        let path = dirs::config_dir().unwrap().join("com.nexa.desktop/nexa.db");
        let conn = rusqlite::Connection::open_with_flags(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .expect("Settings unavailable");
        crate::private_database::unlock(&conn, &path).expect("Cannot unlock settings");
        conn.execute_batch("PRAGMA query_only=ON").unwrap();
        let id: String = conn.query_row(
            "SELECT id FROM agent_configs WHERE provider='openrouter' AND rtrim(base_url,'/')=?1
             AND length(api_key)>0 GROUP BY provider HAVING count(*)=1", [BASE], |row| row.get(0))
            .expect("Expected one saved official OpenRouter connection");
        let saved = crate::conversation::agent_config_on_connection(&conn, &id)
            .unwrap_or_else(|_| panic!("Saved connection unavailable"));
        assert!(
            saved.provider == "openrouter"
                && saved.base_url.as_deref().map(|v| v.trim_end_matches('/')) == Some(BASE)
        );
        saved.api_key
    };
    if !accepts_text(&model)
        || std::env::var("NEXA_TEST_OPENROUTER_HANDSHAKE_ONLY").as_deref() == Ok("1")
    {
        cfg.test_handshake(&[], None)
            .await
            .expect("OpenRouter handshake failed");
        println!("openrouter_live model={model} handshake=ok");
        return;
    }
    let started = Instant::now();
    let roundtrip = std::env::var("NEXA_TEST_OPENROUTER_AUDIO_ROUNDTRIP").as_deref() == Ok("1");
    assert!(
        !roundtrip || correlated(&model),
        "Choose a model with correlated input transcription"
    );
    let transcribe =
        roundtrip || std::env::var("NEXA_TEST_OPENROUTER_TRANSCRIPTION").as_deref() == Ok("1");
    let mut socket = socket::connect_for(&cfg, transcribe)
        .await
        .expect("OpenRouter connection failed");
    let mut decoder = Decoder::new(true);
    let mut packet = cfg.setup("Answer briefly.", true, false);
    if !transcribe {
        without_transcription(&mut packet);
    } else if roundtrip {
        // Match the Fast microphone's explicit-turn boundaries. Only the
        // generated greeting is re-submitted. No local input device is opened.
        packet["session"]["audio"]["input"]["turn_detection"] = Value::Null;
    }
    native::handshake(&mut socket, &cfg, &mut decoder, packet)
        .await
        .expect("OpenRouter session configuration failed");
    let handshake = started.elapsed().as_millis();
    let result = tokio::time::timeout(Duration::from_secs(25), async {
        native::send(&mut socket, protocol::text(ROUTER, "Say hello once.")).await?;
        native::send(&mut socket, json!({"type":"response.create"})).await?;
        let mut first_audio = None;
        let mut greeting = Vec::new();
        let mut submitted = None;
        let mut acknowledged: Option<String> = None;
        let mut final_id = None;
        loop {
            let packet = native::receive(&mut socket, &cfg)
                .await
                .map_err(String::from)?;
            for event in decoder.parse(ROUTER, &packet) {
                match event {
                    NativeEvent::OutputAudio { data, .. } => {
                        let bytes = base64::engine::general_purpose::STANDARD
                            .decode(data)
                            .map_err(|_| "Malformed audio".to_string())?;
                        if !bytes.is_empty() && bytes.len() % 2 == 0 {
                            let time =
                                *first_audio.get_or_insert_with(|| started.elapsed().as_millis());
                            if !roundtrip {
                                return Ok::<_, String>((time, bytes.len(), None));
                            }
                            if greeting.len() + bytes.len() > 6 * 48_000 {
                                return Err("Generated greeting exceeds six seconds".into());
                            }
                            greeting.extend(bytes);
                        }
                    }
                    NativeEvent::Error(error) => return Err(cfg.safe_error(&error)),
                    NativeEvent::TurnComplete
                        if roundtrip
                            && first_audio.is_some()
                            && submitted.is_none()
                            && packet["response"]["status"] == "completed" =>
                    {
                        submitted = Some(Instant::now());
                        for pcm in greeting.chunks(24_000) {
                            native::send(&mut socket, protocol::audio(ROUTER, pcm)).await?;
                        }
                        native::send(&mut socket, json!({"type":"input_audio_buffer.commit"}))
                            .await?;
                    }
                    NativeEvent::AudioCommitted if submitted.is_some() => {
                        let item = packet["item_id"]
                            .as_str()
                            .filter(|id| !id.is_empty() && id.len() <= 256)
                            .ok_or("Missing commit ID")?;
                        acknowledged = Some(format!("input:{item}"));
                    }
                    NativeEvent::Entry {
                        id,
                        role: "user",
                        complete: true,
                        text,
                        ..
                    } if submitted.is_some() && !text.trim().is_empty() => {
                        final_id = Some(id);
                    }
                    NativeEvent::TurnComplete => return Err("No audio before response.done".into()),
                    _ => {}
                }
                if let Some(at) = submitted {
                    if acknowledged.is_some() && acknowledged == final_id {
                        return Ok((
                            first_audio.unwrap(),
                            greeting.len(),
                            Some(at.elapsed().as_millis()),
                        ));
                    }
                }
            }
        }
    })
    .await;
    tokio::time::timeout(Duration::from_secs(2), socket.close(None))
        .await
        .unwrap()
        .unwrap();
    let (first_audio, bytes, asr_ms) = result
        .expect("OpenRouter audio timed out")
        .expect("No audio");
    println!("openrouter_live model={model} handshake_ms={handshake} first_audio_ms={first_audio} pcm_bytes={bytes} correlated_asr_ms={asr_ms:?}");
}
