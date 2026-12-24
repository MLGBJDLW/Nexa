use super::*;
use crate::error::CoreError;
use crate::llm::{CompletionResponse, FinishReason, ProviderStreamEvent, StreamChunk};
use async_trait::async_trait;
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};

pub(super) async fn fixture_live_socket(url: String) -> Result<socket::Socket, String> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let client = socket::client_builder().no_proxy().build().unwrap();
    socket::upgrade(&client, url.into_client_request().unwrap()).await
}

#[test]
fn duplex_history_is_bounded_scoped_and_never_replays_a_tool_call() {
    use crate::{conversation::CreateConversationInput, db::Database};
    let db = Database::open_memory().unwrap();
    let make = || {
        db.create_conversation(&CreateConversationInput {
            provider: "openai".into(),
            model: "test".into(),
            system_prompt: None,
            collection_context: None,
            project_id: None,
            persona_id: None,
        })
        .unwrap()
        .id
    };
    let chat = make();
    let other = make();
    let add = |id: &str,
               conversation: &str,
               role: &str,
               text: &str,
               order: i64,
               kind: Option<&str>| {
        db.conn().execute("INSERT INTO messages(id,conversation_id,role,content,sort_order,display_artifact_kind) VALUES(?1,?2,?3,?4,?5,?6)",
            rusqlite::params![id,conversation,role,text,order,kind]).unwrap();
    };
    add(
        "duplex:earlier-call:goal",
        &chat,
        "user",
        "What did we name the file?",
        1,
        None,
    );
    add(
        "a",
        &chat,
        "assistant",
        "The file was called lake.txt.",
        2,
        None,
    );
    add("t", &chat, "tool", "Created lake.txt", 3, None);
    add(
        "private",
        &chat,
        "user",
        "internal runtime detail",
        4,
        Some("replayableRuntimeContext"),
    );
    add("other", &other, "user", "other chat", 1, None);
    let history = db.duplex_history(&chat, true).unwrap();
    let cfg = |protocol, model: &str| NativeLiveConfig {
        protocol,
        model: model.into(),
        base_url: None,
        api_key: String::new(),
    };
    let gpt = cfg(NativeLiveProtocol::OpenAiRealtime, "gpt-live-1.1");
    let mut setup = json!({"session":{}});
    history.setup(&gpt, &mut setup);
    let items = setup["session"]["input"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["content"][0]["type"], "input_text");
    assert_eq!(items[1]["content"][0]["type"], "output_text");
    assert!(items[2]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("Created lake.txt"));
    assert!(items.iter().all(|i| i["type"] == "message"));
    assert!(
        !setup.to_string().contains("other chat")
            && !setup.to_string().contains("internal runtime detail")
    );
    assert!(history.after_setup(&gpt).is_empty());
    for (protocol, model) in [
        (NativeLiveProtocol::OpenAiRealtime, "gpt-realtime-2.1"),
        (NativeLiveProtocol::GeminiLive, "gemini-3.8-live"),
        (NativeLiveProtocol::GeminiLive, "gemini-4-live"),
        (NativeLiveProtocol::GeminiLive, "gemini-live-1"),
        (
            NativeLiveProtocol::QwenAudioLive,
            "qwen-audio-3.1-realtime-flash",
        ),
        (
            NativeLiveProtocol::QwenRealtime,
            "qwen-audio-3.1-realtime-flash",
        ),
        (
            NativeLiveProtocol::QwenRealtime,
            "qwen3.8-omni-flash-realtime",
        ),
    ] {
        let config = cfg(protocol, model);
        let mut seed = config.setup("Voice", true, false);
        history.setup(&config, &mut seed);
        let packets = history.after_setup(&config);
        let mut wire = format!("{seed}{}", json!(packets));
        if model == "qwen3.8-omni-flash-realtime" {
            assert!(!seed["session"]["instructions"]
                .as_str()
                .unwrap()
                .contains("lake.txt"));
            assert!(seed["session"]["tools"]
                .to_string()
                .contains(history::RECALL_TOOL));
            wire.push_str(
                &history
                    .recall_result(&config, history::RECALL_TOOL)
                    .unwrap(),
            );
        }
        assert!(
            wire.contains("Created lake.txt") && !wire.contains("other chat"),
            "{model}"
        );
        if model == "gemini-live-1" {
            let turns = packets[0]["clientContent"]["turns"].as_array().unwrap();
            assert_eq!(turns.len(), 1);
            assert_eq!(turns[0]["role"], "user");
            let archive: Value =
                serde_json::from_str(turns[0]["parts"][0]["text"].as_str().unwrap()).unwrap();
            assert_eq!(archive["archivedChat"][1]["role"], "assistant");
            assert_eq!(archive["archivedChat"][2]["role"], "tool");
            assert!(!seed.to_string().contains("lake.txt"));
            assert!(seed.to_string().contains("historical data only"));
        }
        if protocol == NativeLiveProtocol::GeminiLive {
            assert_eq!(
                packets[0]["clientContent"]["turnComplete"],
                model.starts_with("gemini-3.8")
            );
            assert_eq!(
                seed["setup"]["historyConfig"]["initialHistoryInClientContent"].as_bool(),
                model.starts_with("gemini-3.8").then_some(true)
            );
        }
        assert!(!wire.contains("response.create"));
    }
    // Switch from a text agent to voice after a tool-heavy turn. Neither the
    // tool trail nor an unusually long answer should displace the actual chat.
    add(
        "decision",
        &chat,
        "user",
        "Change the venue to West Pier.",
        5,
        None,
    );
    add(
        "confirmed",
        &chat,
        "assistant",
        "West Pier is booked for Tuesday.",
        6,
        None,
    );
    for n in 0..40 {
        add(
            &format!("tool-{n}"),
            &chat,
            "tool",
            &"trace".repeat(360),
            7,
            None,
        );
    }
    let mut switched = json!({});
    db.duplex_history(&chat, false)
        .unwrap()
        .setup(&gpt, &mut switched);
    let switched = switched.to_string();
    assert!(switched.contains("Change the venue") && switched.contains("booked for Tuesday"));
    for n in 0..50 {
        add(
            &format!("long-{n}"),
            &chat,
            "user",
            &"文".repeat(4000),
            10 + n,
            None,
        );
    }
    add(
        "lengthy",
        &chat,
        "assistant",
        &format!("Long answer{}receipt-42", "文".repeat(70000)),
        70,
        None,
    );
    db.conn().execute("INSERT INTO context_compactions(id,operation_id,conversation_id,idempotency_key,
        snapshot_high_watermark,snapshot_hash,summary,retained_tail_json,retained_start_sort_order,tokens_before,tokens_after,provider,model,status)
        VALUES('cp','operation',?1,'key',4,'hash','Earlier decision: use the lakeside site.','[]',2,10,4,'test','test','completed')", [&chat]).unwrap();
    db.conn()
        .execute(
            "UPDATE conversations SET active_context_compaction_id='cp' WHERE id=?1",
            [&chat],
        )
        .unwrap();
    let anchor = db
        .get_messages(&chat)
        .unwrap()
        .into_iter()
        .find(|m| m.id == "duplex:earlier-call:goal")
        .unwrap();
    let run = db.create_live_tool_turn(&anchor, "lake-task").unwrap();
    db.finish_agent_task_run(
        &run.run_id,
        "completed",
        Some("Old lake task result"),
        None,
        None,
    )
    .unwrap();
    let mut bounded = json!({});
    db.duplex_history(&chat, false)
        .unwrap()
        .setup(&gpt, &mut bounded);
    let items = bounded["session"]["input"].as_array().unwrap();
    let text = bounded.to_string();
    assert!(
        text.contains("use the lakeside site")
            && text.contains("What did we name")
            && text.contains("receipt-42")
            && text.contains("Old lake task result")
    );
    assert!(
        items
            .iter()
            .map(|m| m["content"][0]["text"].as_str().unwrap().chars().count())
            .sum::<usize>()
            <= 8000
    );
    db.conn().execute("UPDATE context_compactions SET retained_tail_json='[\"removed-message\"]' WHERE id='cp'", []).unwrap();
    let mut stale = json!({});
    db.duplex_history(&chat, false)
        .unwrap()
        .setup(&gpt, &mut stale);
    assert!(!stale.to_string().contains("use the lakeside site"));
    let fresh_summary = format!(
        "{}\nRetain the later design task.",
        crate::context_history::FRESH_HISTORY_HEADER
    );
    db.conn()
        .execute(
            "UPDATE context_compactions SET summary=?1, retained_tail_json='[\"long-49\"]',
        retained_start_sort_order=59,snapshot_high_watermark=60 WHERE id='cp'",
            [fresh_summary],
        )
        .unwrap();
    let mut fresh = json!({});
    db.duplex_history(&chat, true)
        .unwrap()
        .setup(&gpt, &mut fresh);
    let text = fresh.to_string();
    assert!(text.contains("later design task") && text.contains("receipt-42"));
    assert!(!text.contains("What did we name") && !text.contains("Old lake task result"));
    db.conn()
        .execute(
            "UPDATE conversations SET parent_conversation_id=?1 WHERE id=?2",
            [&chat, &other],
        )
        .unwrap();
    assert!(db.duplex_history(&other, true).is_err());
}

#[test]
fn duplex_voices_use_the_model_and_the_negotiated_protocol() {
    use NativeLiveProtocol::*;
    let cases = [
        (
            OpenAiRealtime,
            "gpt-live-1.1",
            "pearl",
            "/session/audio/output/voice",
        ),
        (
            OpenAiRealtime,
            "gpt-realtime-2.1",
            "cedar",
            "/session/audio/output/voice",
        ),
        (
            GeminiLive,
            "gemini-3.8-live",
            "Kore",
            "/setup/generationConfig/speechConfig/voiceConfig/prebuiltVoiceConfig/voiceName",
        ),
        (
            GeminiLive,
            "gemini-4-live",
            "New catalog voice",
            "/setup/generationConfig/speechConfig/voiceConfig/prebuiltVoiceConfig/voiceName",
        ),
        (
            QwenRealtime,
            "qwen3.8-omni-flash-realtime",
            "Zane",
            "/session/audio/output/voice",
        ),
        (
            QwenRealtime,
            "qwen3.5-omni-flash-realtime",
            "Tina",
            "/session/voice",
        ),
        (
            QwenRealtime,
            "qwen-audio-3.1-realtime-flash",
            "longanlingxin_v3.1",
            "/session/voice",
        ),
        (
            QwenRealtime,
            "qwen-audio-3.0-realtime-plus",
            "longanlufeng",
            "/session/voice",
        ),
        (
            QwenAudioLive,
            "qwen-audio-3.1-realtime-flash",
            "wulong",
            "/session/voice",
        ),
    ];
    for (protocol, model, voice, path) in cases {
        protocol.validate_voice(model, Some(voice)).unwrap();
        let mut packet = json!({});
        protocol.apply_voice(model, &mut packet, Some(voice));
        assert_eq!(packet.pointer(path).unwrap(), voice);
    }
    assert!(QwenAudioLive
        .validate_voice("qwen-audio-3.1-realtime-flash", Some("longanqian_v3.1"))
        .is_err());
    assert!(OpenAiRealtime
        .validate_voice("gpt-realtime-2.1", Some("quartz"))
        .is_err());
    assert!(GeminiLive
        .validate_voice("gemini-3.8-live", Some("wrong model voice"))
        .is_err());
    let mut custom = json!({});
    OpenAiRealtime.apply_voice("gpt-realtime", &mut custom, Some("voice_example"));
    assert_eq!(
        custom["session"]["audio"]["output"]["voice"],
        json!({"id":"voice_example"})
    );
}

#[tokio::test]
async fn gemini_reconnects_only_at_a_resumable_checkpoint_without_replaying_media_or_history() {
    use tokio_tungstenite::tungstenite::Message;
    let packet = |value: Value| Message::Text(value.to_string().into());
    for resumable in [true, false] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let pair = || async {
            let (client, server) = tokio::join!(fixture_live_socket(url.clone()), async {
                tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await
            });
            (Box::new(client.unwrap()), server.unwrap())
        };
        let (socket, mut first) = pair().await;
        let (replacement, mut second) = pair().await;
        let protocol = NativeLiveProtocol::GeminiLive;
        let config = NativeLiveConfig {
            protocol,
            model: protocol.default_model().into(),
            api_key: "test".into(),
            base_url: None,
        };
        let manager = LiveSessionManager::default();
        let call = manager
            .start(
                "desktop",
                LiveRoute::ResumableSocket {
                    config,
                    socket,
                    replacement,
                },
                LiveOptions {
                    voice_conversation: true,
                    voice: Some("Kore".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let initial: Value =
            serde_json::from_str(first.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(initial["setup"]["sessionResumption"], json!({}));
        first
            .send(packet(json!({"setupComplete":{}})))
            .await
            .unwrap();
        until(|| manager.input_state("desktop", &call.id).unwrap().1 == LivePhase::Listening).await;
        first.send(packet(json!({"sessionResumptionUpdate":{"resumable":true,"newHandle":"only-this-session"}}))).await.unwrap();
        if !resumable {
            first
                .send(packet(
                    json!({"sessionResumptionUpdate":{"resumable":false}}),
                ))
                .await
                .unwrap();
        }
        first.send(Message::Close(None)).await.unwrap();
        if !resumable {
            until(|| {
                manager
                    .input_state("desktop", &call.id)
                    .unwrap()
                    .1
                    .is_terminal()
            })
            .await;
            assert_eq!(
                manager.input_state("desktop", &call.id).unwrap().1,
                LivePhase::Error
            );
            continue;
        }
        let resume = tokio::time::timeout(Duration::from_secs(5), second.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let resumed: Value = serde_json::from_str(resume.to_text().unwrap()).unwrap();
        assert_eq!(
            resumed["setup"]["sessionResumption"]["handle"],
            "only-this-session"
        );
        assert_eq!(
            resumed["setup"]["generationConfig"],
            initial["setup"]["generationConfig"]
        );
        assert!(resumed["setup"].get("historyConfig").is_none());
        manager.audio("desktop", &call.id, vec![1, 0]).unwrap();
        second
            .send(packet(json!({"setupComplete":{}})))
            .await
            .unwrap();
        until(|| manager.input_state("desktop", &call.id).unwrap().1 == LivePhase::Listening).await;
        manager.audio("desktop", &call.id, vec![2, 0]).unwrap();
        let fresh = tokio::time::timeout(Duration::from_secs(5), second.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(fresh.to_text().unwrap()).unwrap(),
            protocol::audio(protocol, &[2, 0])
        );
        let session = manager.stop("desktop", &call.id).await.unwrap();
        assert_eq!(session.phase, LivePhase::Stopped);
        assert!(!serde_json::to_string(&session)
            .unwrap()
            .contains("only-this-session"));
    }
}

fn png(value: u8) -> String {
    let image = image::RgbImage::from_pixel(8, 8, image::Rgb([value, value, value]));
    let mut buffer = Cursor::new(Vec::new());
    image
        .write_to(&mut buffer, image::ImageFormat::Png)
        .unwrap();
    B64.encode(buffer.into_inner())
}

#[tokio::test]
async fn live_wss_uses_a_connect_proxy_and_validates_the_upstream_tls_handshake() {
    use std::io::{BufRead, BufReader, Write};
    use tokio_tungstenite::tungstenite::{self, client::IntoClientRequest, Message};

    let rcgen::CertifiedKey { cert, key_pair } =
        rcgen::generate_simple_self_signed(vec!["voice.invalid".into()]).unwrap();
    let server_config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![cert.der().clone()],
        rustls::pki_types::PrivatePkcs8KeyDer::from(key_pair.serialize_der()).into(),
    )
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy =
        reqwest::Proxy::https(format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let client = socket::client_builder()
        .use_rustls_tls()
        .add_root_certificate(reqwest::Certificate::from_der(cert.der()).unwrap())
        .proxy(proxy)
        .build()
        .unwrap();
    let peer = tokio::spawn(async move {
        let (tcp, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let mut tcp = tcp.into_std().unwrap();
        tokio::task::spawn_blocking(move || {
            tcp.set_nonblocking(false).unwrap();
            tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut headers = BufReader::new(&tcp)
                .lines()
                .map(Result::unwrap)
                .take_while(|l| !l.is_empty())
                .collect::<Vec<_>>();
            assert_eq!(headers.remove(0), "CONNECT voice.invalid:443 HTTP/1.1");
            assert!(!headers.join(" ").contains("fixture-key"));
            tcp.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .unwrap();
            let tls = rustls::ServerConnection::new(Arc::new(server_config)).unwrap();
            let stream = rustls::StreamOwned::new(tls, tcp);
            #[allow(
                clippy::result_large_err,
                reason = "tungstenite fixes the callback error type to a complete HTTP response"
            )]
            let mut websocket = tungstenite::accept_hdr(
                stream,
                |request: &tungstenite::handshake::server::Request, response| {
                    assert_eq!(
                        request.uri().path_and_query().unwrap().as_str(),
                        "/live?key=fixture-key"
                    );
                    Ok(response)
                },
            )
            .unwrap();
            websocket.send(Message::Text("ready".into())).unwrap();
        })
        .await
        .unwrap();
    });
    let request = "wss://voice.invalid/live?key=fixture-key"
        .into_client_request()
        .unwrap();
    let mut ws = tokio::time::timeout(Duration::from_secs(8), socket::upgrade(&client, request))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        ws.next().await.unwrap().unwrap().to_text().unwrap(),
        "ready"
    );
    peer.await.unwrap();
}

#[tokio::test]
async fn live_upgrade_rejects_invalid_accept_and_redirects() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let cases = [
        ("101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: incorrect", "invalid WebSocket handshake"),
        ("307 Temporary Redirect\r\nLocation: http://127.0.0.1:1/elsewhere", "HTTP 307"),
    ];
    for (response, expected) in cases {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/live", listener.local_addr().unwrap());
        let server = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(stream.read_u8().await.unwrap());
            }
            let reply = format!("HTTP/1.1 {response}\r\nContent-Length: 0\r\n\r\n");
            stream.write_all(reply.as_bytes()).await.unwrap();
        };
        let (result, ()) = tokio::join!(fixture_live_socket(url), server);
        let Err(error) = result else {
            panic!("the invalid upgrade should be rejected");
        };
        assert!(error.contains(expected), "{error}");
    }
}

#[tokio::test]
#[ignore = "opens a Gemini Live session using NEXA_GEMINI_LIVE_TEST_KEY"]
async fn google_live_provider_acknowledges_the_selected_model() {
    let config = NativeLiveConfig {
        protocol: NativeLiveProtocol::GeminiLive,
        api_key: std::env::var("NEXA_GEMINI_LIVE_TEST_KEY").expect("Set NEXA_GEMINI_LIVE_TEST_KEY"),
        model: std::env::var("NEXA_GEMINI_LIVE_TEST_MODEL")
            .unwrap_or_else(|_| "gemini-4-live".into()),
        base_url: None,
    };
    let definition = crate::llm::ToolDefinition {
        name: "read_selection".into(),
        description: "Read the current selection".into(),
        parameters: json!({"type":"object","properties":{}}),
    };
    config.test_handshake(&[definition], None).await.unwrap();
}

#[tokio::test]
async fn gemini_setup_reports_the_provider_close_code_and_redacts_the_key() {
    use tokio_tungstenite::tungstenite::{
        protocol::{frame::coding::CloseCode, CloseFrame},
        Message,
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (client, server) = tokio::join!(
        fixture_live_socket(format!("ws://{}", listener.local_addr().unwrap())),
        async { tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await }
    );
    let manager = LiveSessionManager::default();
    let opened = manager
        .start(
            "desktop",
            LiveRoute::NativeSocket {
                config: NativeLiveConfig {
                    protocol: NativeLiveProtocol::GeminiLive,
                    model: "gemini-4-live".into(),
                    api_key: "fixture+/key".into(),
                    base_url: None,
                },
                socket: Box::new(client.unwrap()),
            },
            LiveOptions::default(),
        )
        .unwrap();
    let mut peer = server.unwrap();
    let setup: Value =
        serde_json::from_str(peer.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
    assert_eq!(setup["setup"]["model"], "models/gemini-4-live");
    peer.send(Message::Close(Some(CloseFrame {
        code: CloseCode::Policy,
        reason: "Model unavailable for fixture+/key (fixture%2B%2Fkey)".into(),
    })))
    .await
    .unwrap();
    until(|| manager.snapshot("desktop", &opened.id).unwrap().phase == LivePhase::Error).await;
    let error = manager
        .snapshot("desktop", &opened.id)
        .unwrap()
        .error
        .unwrap();
    for detail in ["setup", "gemini-4-live", "1008", "Model unavailable"] {
        assert!(error.contains(detail), "{error}");
    }
    assert!(!error.contains("fixture"), "{error}");
}

#[test]
fn qwen_audio_live_plays_a_replayed_reply_prefix_once() {
    let mut decoder = protocol::Decoder::new(true);
    let audio = |from, to, pcm: &str| {
        json!({
            "type": "session.output_audio.delta", "start_ms": from, "end_ms": to, "delta": pcm
        })
    };
    let prefix = audio(400, 420, "AwAEAA==");
    let next = audio(420, 440, "BQAGAA==");
    let played: Vec<_> = [prefix.clone(), prefix.clone(), next, prefix]
        .iter()
        .flat_map(|packet| decoder.parse(NativeLiveProtocol::QwenAudioLive, packet))
        .filter_map(|event| match event {
            protocol::NativeEvent::OutputAudio { data, .. } => Some(data),
            _ => None,
        })
        .collect();
    assert_eq!(played, ["AwAEAA==", "BQAGAA=="]);
    // One millisecond of 24 kHz mono PCM overlaps the previous packet.
    let overlap = audio(439, 441, &B64.encode([0u8; 96]));
    assert!(
        matches!(decoder.parse(NativeLiveProtocol::QwenAudioLive, &overlap).as_slice(),
        [protocol::NativeEvent::OutputAudio { data, .. }] if data == &B64.encode([0u8; 48]))
    );

    let mut omni = protocol::Decoder::new(true);
    let chunk = |id| json!({"type":"response.audio.delta","item_id":"reply","event_id":id,"delta":"AwAEAA=="});
    for (id, expected) in [("first", 1), ("first", 0), ("next", 1), ("first", 0)] {
        assert_eq!(
            omni.parse(NativeLiveProtocol::QwenRealtime, &chunk(id))
                .len(),
            expected
        );
    }
}

async fn until(mut condition: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !condition() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("condition should become true");
}

#[test]
fn native_live_protocols_keep_credentials_and_modalities_scoped() {
    let openai = NativeLiveConfig {
        protocol: NativeLiveProtocol::OpenAiRealtime,
        api_key: "private-test-key".into(),
        model: "gpt-realtime-2.1".into(),
        base_url: None,
    };
    assert_eq!(
        openai.setup("Observe", false, false)["session"]["audio"]["input"]["format"]["rate"],
        24000
    );
    assert!(!openai
        .setup("Observe", false, false)
        .to_string()
        .contains("private-test-key"));
    assert!(openai
        .request()
        .unwrap()
        .headers()
        .contains_key("Authorization"));
    let private = NativeLiveConfig {
        base_url: Some("https://private.example/v1".into()),
        ..openai
    };
    assert!(private.request().is_err());
    let google = NativeLiveConfig {
        protocol: NativeLiveProtocol::GeminiLive,
        api_key: "key".into(),
        model: "gemini-3.8-live".into(),
        base_url: None,
    };
    assert_eq!(google.protocol.default_model(), "gemini-3.8-live");
    assert!(
        google.setup("Observe", false, false)["setup"]["generationConfig"]
            .get("thinkingConfig")
            .is_none()
    );
    assert_eq!(
        google.setup("Observe", false, false)["setup"]["generationConfig"]["responseModalities"],
        json!(["AUDIO"])
    );
    assert!(google.setup("Observe", false, false)["setup"]
        .get("outputAudioTranscription")
        .is_some());
    assert_eq!(
        protocol::audio(google.protocol, &[0, 0])["realtimeInput"]["audio"]["mimeType"],
        "audio/pcm;rate=16000"
    );
    let prompt = |meeting| {
        let response = protocol::respond(google.protocol, meeting).unwrap();
        assert_eq!(response["clientContent"]["turnComplete"], true);
        response["clientContent"]["turns"][0]["parts"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(prompt(false).contains("summarize"));
    assert!(prompt(true).contains("meeting task") && !prompt(true).contains("summarize"));
    assert!(validate_pcm(&[0]).is_err());
    assert!(validate_pcm(&vec![0; MAX_AUDIO_BYTES + 2]).is_err());
    let qwen = NativeLiveConfig {
        protocol: NativeLiveProtocol::QwenRealtime,
        api_key: "qwen-test-key".into(),
        model: "qwen3.5-omni-flash-realtime".into(),
        base_url: Some("wss://workspace.cn-beijing.maas.aliyuncs.com/api-ws/v1/realtime".into()),
    };
    assert_eq!(
        qwen.setup("Observe", false, false)["session"]["modalities"],
        json!(["text"])
    );
    assert!(qwen
        .request()
        .unwrap()
        .headers()
        .contains_key("Authorization"));
    let voice = qwen.setup("Converse", true, false);
    assert!(voice["session"].get("tools").is_none());
    let tools = qwen.setup("Converse", true, true);
    assert_eq!(
        tools["session"]["tools"][0]["function"]["name"],
        delegation::TOOL
    );
    let google_tools = google.setup("Converse", true, true);
    assert_eq!(
        google_tools["setup"]["tools"][0]["functionDeclarations"][0]["behavior"],
        "NON_BLOCKING"
    );
    assert_eq!(voice["session"]["modalities"], json!(["text", "audio"]));
    assert_eq!(voice["session"]["turn_detection"]["type"], "semantic_vad");
    assert!(google.schedules_tool_results());
    let extended = NativeLiveConfig {
        model: "gemini-3.8-live-extended-thinking".into(),
        ..google
    };
    assert!(extended.non_blocking_tools());
    assert!(!extended.schedules_tool_results());
    assert_eq!(
        voice["session"]["input_audio_transcription"]["model"],
        "qwen3-asr-flash-realtime"
    );
    let workspace = "https://workspace.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1";
    let socket = "wss://workspace.ap-southeast-1.maas.aliyuncs.com/api-ws/v1/realtime";
    let provider = crate::llm::ProviderType::AlibabaModelStudio;
    assert!(NativeLiveProtocol::duplex_catalog(provider, Some(workspace), false).is_empty());
    assert!(
        NativeLiveProtocol::duplex_catalog(provider, Some("https://private.example/v1"), true)
            .is_empty()
    );
    let workspace_models = NativeLiveProtocol::duplex_catalog(provider, Some(workspace), true);
    assert!(workspace_models[&qwen.protocol].contains(&"qwen3.8-omni-flash-realtime"));
    // Mobile and desktop can save the same first-party key under a compatible
    // chat adapter. Resolve it by its exact HTTPS origin and documented path.
    for adapter in [
        crate::llm::ProviderType::OpenAi,
        crate::llm::ProviderType::Custom,
    ] {
        assert_eq!(
            NativeLiveProtocol::duplex_catalog(adapter, Some(workspace), true),
            workspace_models
        );
        let compatible = "https://generativelanguage.googleapis.com/v1beta/openai/";
        let google_models = NativeLiveProtocol::duplex_catalog(adapter, Some(compatible), true);
        for base in [
            "https://generativelanguage.googleapis.com",
            "https://generativelanguage.googleapis.com/v1/",
        ] {
            assert_eq!(
                NativeLiveProtocol::duplex_catalog(adapter, Some(base), true),
                google_models
            );
        }
        assert!(google_models[&NativeLiveProtocol::GeminiLive].contains(&"gemini-3.8-live"));
        assert!(google_models[&NativeLiveProtocol::GeminiLive].contains(&"gemini-4-live"));
        assert!(google_models[&NativeLiveProtocol::GeminiLive].contains(&"gemini-live-1"));
        assert!(NativeLiveConfig {
            protocol: NativeLiveProtocol::GeminiLive,
            base_url: Some(compatible.into()),
            model: "gemini-3.8-live".into(),
            api_key: "mobile-fixture".into()
        }
        .request()
        .is_ok());
        for rejected in [
            "https://generativelanguage.googleapis.com/other",
            "https://workspace.cn-hongkong.maas.aliyuncs.com/compatible-mode/v1",
            "https://generativelanguage.googleapis.com.example.org/v1beta/openai",
            "https://proxy.example/v1",
        ] {
            assert!(NativeLiveProtocol::duplex_catalog(adapter, Some(rejected), true).is_empty());
        }
    }
    assert!(
        !NativeLiveProtocol::duplex_catalog(provider, None, true)[&qwen.protocol]
            .contains(&"qwen3.8-omni-flash-realtime")
    );
    assert_eq!(
        qwen_live_destination(Some(workspace), None).unwrap(),
        socket
    );
    assert!(qwen_live_destination(
        Some(workspace),
        Some(&socket.replace("workspace.", "other."))
    )
    .is_err());
    assert!(qwen_live_destination(
        Some(workspace),
        Some(&socket.replace("ap-southeast-1", "cn-beijing"))
    )
    .is_err());
    assert_eq!(
        qwen_live_destination(
            Some("https://dashscope-intl.aliyuncs.com/compatible-mode/v1"),
            None
        )
        .unwrap(),
        "wss://dashscope-intl.aliyuncs.com/api-ws/v1/realtime"
    );
    assert!(qwen_live_destination(
        Some("https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1"),
        None
    )
    .is_err());
    for url in [
        "wss://evil.cn-beijing.maas.aliyuncs.com.attacker.test/api-ws/v1/realtime",
        "ws://workspace.cn-beijing.maas.aliyuncs.com/api-ws/v1/realtime",
        "wss://workspace.cn-beijing.maas.aliyuncs.com/api-ws/v1/realtime?key=secret",
        "wss://user@workspace.cn-beijing.maas.aliyuncs.com/api-ws/v1/realtime",
    ] {
        assert!(
            protocol::verified_qwen_endpoint(NativeLiveProtocol::QwenRealtime, url).is_err(),
            "{url}"
        );
    }
    let events = protocol::Decoder::default().parse(
        NativeLiveProtocol::QwenRealtime,
        &json!({"type":"response.text.delta","response_id":"q1","delta":"你好"}),
    );
    assert!(
        matches!(&events[0],protocol::NativeEvent::Entry {text,complete:false,..} if text=="你好")
    );
}

#[test]
fn duplex_decoders_preserve_qwen_hypotheses_and_gemini_turn_boundaries() {
    use protocol::NativeEvent;
    let mut decoder = protocol::Decoder::new(true);
    let realtime = NativeLiveProtocol::OpenAiRealtime;
    decoder.parse(
        realtime,
        &json!({"type":"response.created","response":{"id":"cancel-me"}}),
    );
    assert!(decoder
        .parse(
            realtime,
            &json!({"type":"response.function_call_arguments.done","response_id":"cancel-me",
        "call_id":"dont-launch","name":"delegate_agent_task","arguments":"{}"})
        )
        .is_empty());
    let cancelled = decoder.parse(
        realtime,
        &json!({"type":"response.done","response":{"id":"cancel-me","status":"cancelled"}}),
    );
    assert!(!cancelled
        .iter()
        .any(|e| matches!(e, NativeEvent::ToolCall { .. })));
    assert!(decoder.parse(realtime, &json!({
        "type":"response.done","response":{"id":"cancel-me","status":"completed","output":[
            {"type":"function_call","call_id":"too-late","name":"computer_use","arguments":"{}"}
        ]}
    })).is_empty());
    let qwen = decoder.parse(NativeLiveProtocol::QwenRealtime, &json!({
        "type":"conversation.item.input_audio_transcription.delta","item_id":"u","text":"turn ","stash":"left"
    }));
    assert!(
        matches!(&qwen[..], [NativeEvent::Entry { text, append:false, .. }] if text == "turn left")
    );
    let gemini = NativeLiveProtocol::GeminiLive;
    let output = decoder.parse(gemini, &json!({"serverContent":{
        "outputTranscription":{"text":"hello"},
        "modelTurn":{"parts":[{"thought":true,"text":"hidden"},{"inlineData":{"mimeType":"audio/pcm;rate=24000","data":"AAA="}}]}
    }}));
    assert!(output.iter().any(|e| matches!(e, NativeEvent::OutputAudio {item_id,data,..} if item_id == "assistant:0" && data == "AAA=")));
    assert!(output
        .iter()
        .any(|e| matches!(e, NativeEvent::Entry {text,..} if text == "hello")));
    let interrupted = decoder.parse(gemini, &json!({"serverContent":{"interrupted":true}}));
    assert!(matches!(&interrupted[..], [NativeEvent::Interrupted]));
    let end = decoder.parse(gemini, &json!({"serverContent":{"turnComplete":true}}));
    assert!(end
        .iter()
        .any(|e| matches!(e, NativeEvent::Entry {id, complete:false,..} if id == "assistant:0")));
    let next = decoder.parse(
        gemini,
        &json!({"serverContent":{"outputTranscription":{"text":"next"}}}),
    );
    assert!(next
        .iter()
        .any(|e| matches!(e, NativeEvent::Entry {id,..} if id == "assistant:1")));
}

#[tokio::test]
async fn gpt_live_primary_socket_keeps_audio_duplex_and_drains_before_stop() {
    for host_delegate in [false, true] {
        gpt_live_duplex_with_delegate(host_delegate).await;
    }
}

async fn gpt_live_duplex_with_delegate(host_delegate: bool) {
    use tokio_tungstenite::tungstenite::Message;
    struct HostDelegate;
    #[async_trait]
    impl LiveToolBridge for HostDelegate {
        fn definitions(&self) -> Vec<crate::llm::ToolDefinition> {
            panic!("GPT Live has no function schemas")
        }
        async fn execute(&self, _: &str, _: &str, _: Value) -> Result<String, String> {
            panic!("GPT Live has no function calls")
        }
        fn delegate_session_task(
            &self,
            id: String,
            speech: String,
        ) -> Option<futures::future::BoxFuture<'_, Result<String, String>>> {
            Some(Box::pin(async move {
                assert_eq!((id.as_str(), speech.as_str()), ("d1", "Wait"));
                Ok("accepted run-1".into())
            }))
        }
    }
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
    db.conn().execute("INSERT INTO messages(id,conversation_id,role,content,sort_order) VALUES
        ('prior-task',?1,'user','Create the chart',0), ('prior-result',?1,'tool','Saved chart.svg',1)", [&chat]).unwrap();
    let history = db.duplex_history(&chat, true).unwrap();
    let executor = crate::db_executor::DatabaseExecutor::new(db.clone(), 1).unwrap();
    // Hold the checkpoint lane through a completed caption and the next PCM frame.
    let (entered, blocked) = tokio::sync::oneshot::channel();
    let (release, gate) = std::sync::mpsc::channel();
    let busy = executor.clone();
    let occupied = tokio::spawn(async move {
        busy.write_control(move |_| {
            entered.send(()).unwrap();
            gate.recv_timeout(Duration::from_secs(10)).unwrap();
            Ok(())
        })
        .await
        .unwrap()
    });
    blocked.await.unwrap();
    let expected = if host_delegate {
        "accepted run-1".into()
    } else {
        "任务已暂停。🐉".repeat(140)
    };
    let (model, voice) = if host_delegate {
        ("gpt-live-1.2", "tanyang")
    } else {
        ("gpt-live-1.1", "quartz")
    };
    let client_result = expected.clone();
    let (confirmed, receipt) = tokio::sync::oneshot::channel();
    let config = NativeLiveConfig {
        protocol: NativeLiveProtocol::OpenAiRealtime,
        model: model.into(),
        api_key: "fixture-private-key".into(),
        base_url: None,
    };
    let request = config.request().unwrap();
    assert_eq!(
        request.uri().to_string(),
        "wss://api.openai.com/v1/live/sessions"
    );
    assert!(request.headers().contains_key("Authorization"));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (client, server) = tokio::join!(fixture_live_socket(format!("ws://{address}")), async {
        tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await
    });
    let (mut tx, rx) = server.unwrap().split();
    let peer = tokio::spawn(async move {
        let mut events = rx.map(|message| {
            serde_json::from_str::<Value>(message.unwrap().to_text().unwrap()).unwrap()
        });
        let message = |value: Value| Message::Text(value.to_string().into());
        let setup = events.next().await.unwrap();
        assert_eq!(setup["type"], "session.start");
        assert_eq!(setup["session"]["model"], model);
        assert_eq!(setup["session"]["audio"]["output"]["voice"], voice);
        let history = setup["session"]["input"].as_array().unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0]["content"][0]["text"], "Create the chart");
        assert!(history[1]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Saved chart.svg"));
        assert!(history.iter().all(|item| item["type"] == "message"));
        assert!(setup["session"].get("tools").is_none());
        assert_eq!(
            setup["session"]["audio"]["format"],
            json!({"type":"audio/pcm","rate":24000})
        );
        assert!(!setup.to_string().contains("fixture-private-key"));
        tx.send(message(
            json!({"type":"session.started","session":{"id":"provider-session"}}),
        ))
        .await
        .unwrap();
        assert_eq!(
            events.next().await.unwrap(),
            json!({"type":"session.input_audio.append","audio":"AQACAA=="})
        );
        // The provider can fill the socket before the renderer starts reading.
        for _ in 0..160 {
            tx.feed(message(
                json!({"type":"session.output_audio.delta","delta":"AAABAA=="}),
            ))
            .await
            .unwrap();
        }
        for (kind, delta) in [
            ("session.output_transcript.delta", "Nice "),
            ("session.output_audio.delta", "AQACAA=="),
        ] {
            tx.send(message(json!({"type":kind,"delta":delta})))
                .await
                .unwrap();
        }
        // Microphone remains open while playing. Only the new microphone frame
        // may reach the provider, even after a client-side playback cutoff.
        assert_eq!(
            events.next().await.unwrap(),
            json!({"type":"session.input_audio.append","audio":"AwAEAA=="})
        );
        for (kind, delta) in [
            ("session.input_transcript.delta", "Wait"),
            ("session.output_audio.delta", "BQAGAA=="),
        ] {
            tx.send(message(json!({"type":kind,"delta":delta})))
                .await
                .unwrap();
        }
        for _ in 0..2 {
            tx.send(message(json!({"type":"session.delegation.created","delegation":{"id":"d1","target":"client","summary":"Do not use the provider rewrite."}}))).await.unwrap();
        }
        let mut combined = String::new();
        while combined.len() < expected.len() {
            let result = events.next().await.unwrap();
            assert_eq!(result["type"], "session.commentary.append");
            assert_eq!(result["delegation_id"], "d1");
            let part = result["content"].as_str().unwrap();
            assert!(!part.is_empty() && part.len() <= 500);
            combined.push_str(part);
        }
        assert_eq!(combined, expected);
        confirmed.send(()).unwrap();
        assert_eq!(events.next().await.unwrap()["type"], "session.close");
        for event in [
            json!({"type":"session.output_transcript.delta","delta":"Listening."}),
            json!({"type":"session.closed"}),
        ] {
            tx.send(message(event)).await.unwrap();
        }
    });
    let manager = LiveSessionManager::default();
    let started = manager
        .start(
            "phone",
            LiveRoute::NativeSocket {
                config,
                socket: Box::new(client.unwrap()),
            },
            LiveOptions {
                voice_conversation: true,
                chat_tools: true,
                conversation_id: Some(chat.clone()),
                history,
                voice: Some(voice.into()),
                tool_bridge: host_delegate
                    .then(|| Arc::new(HostDelegate) as Arc<dyn LiveToolBridge>),
                ..Default::default()
            },
        )
        .unwrap();
    let (emit, mut events) = tokio::sync::mpsc::unbounded_channel();
    let subscription = manager.subscribe("phone", &started.id).unwrap();
    until(|| manager.input_state("phone", &started.id).unwrap().1 == LivePhase::Listening).await;
    manager
        .audio("phone", &started.id, vec![1, 0, 2, 0])
        .unwrap();
    until(|| subscription.len() >= 32).await;
    tokio::time::sleep(Duration::from_millis(25)).await;
    let stream = tokio::spawn(forward_persisted_live_events(
        manager.clone(),
        "phone".into(),
        started.id.clone(),
        true,
        executor,
        subscription,
        move |event| {
            let _ = emit.send(event.clone());
        },
    ));
    assert!(manager
        .frame("phone", &started.id, "image/png", &png(1))
        .is_err());
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut received = 0;
        loop {
            if let LiveEventKind::OutputAudio { item_id, data, .. } =
                events.recv().await.unwrap().kind
            {
                if data == "AAABAA==" {
                    received += 1;
                    continue;
                }
                assert_eq!(
                    received, 160,
                    "the host lost audio before Web Audio could queue it"
                );
                if data == "BQAGAA==" {
                    assert_eq!(item_id, "live-audio-1");
                    break;
                }
                assert_eq!(data, "AQACAA==");
                manager
                    .playback_cutoff("phone", &started.id, item_id, 0, 10, true)
                    .unwrap();
                manager
                    .audio("phone", &started.id, vec![3, 0, 4, 0])
                    .unwrap();
            }
        }
    })
    .await
    .unwrap();
    release.send(()).unwrap();
    occupied.await.unwrap();
    if !host_delegate {
        until(|| {
            !manager
                .snapshot("phone", &started.id)
                .unwrap()
                .pending_delegations
                .is_empty()
        })
        .await;
        let pending = manager
            .snapshot("phone", &started.id)
            .unwrap()
            .pending_delegations;
        assert_eq!(pending[0].prompt, "Wait");
        assert!(manager
            .resolve_delegation("other", &started.id, "d1".into(), "Wrong caller".into())
            .is_err());
        manager
            .resolve_delegation("phone", &started.id, "d1".into(), client_result)
            .unwrap();
    }
    tokio::time::timeout(Duration::from_secs(5), receipt)
        .await
        .unwrap()
        .unwrap();
    until(|| {
        manager
            .snapshot("phone", &started.id)
            .unwrap()
            .pending_delegations
            .is_empty()
    })
    .await;
    let stopped = manager.stop("phone", &started.id).await.unwrap();
    assert_eq!(stopped.phase, LivePhase::Stopped);
    assert!(stopped
        .entries
        .iter()
        .any(|entry| entry.role == "user" && entry.text == "Wait" && entry.complete));
    assert!(stopped
        .entries
        .iter()
        .any(|entry| entry.role == "assistant" && entry.text == "Listening." && entry.complete));
    assert!(!serde_json::to_string(&stopped)
        .unwrap()
        .contains("BQAGAA=="));
    peer.await.unwrap();
    stream.await.unwrap();
    let mut reopened = json!({});
    let config = NativeLiveConfig {
        protocol: NativeLiveProtocol::OpenAiRealtime,
        model: "gpt-live-1.1".into(),
        api_key: String::new(),
        base_url: None,
    };
    db.duplex_history(&chat, true)
        .unwrap()
        .setup(&config, &mut reopened);
    let text = reopened.to_string();
    assert!(
        text.contains("Saved chart.svg") && text.contains("Listening.") && text.contains("Wait")
    );
    assert_eq!(text.matches("Create the chart").count(), 1);
    assert!(!text.contains("delegation.created"));
}

#[tokio::test]
async fn qwen_audio_live_workspace_socket_exchanges_pcm_frontend_calls_and_client_tasks() {
    qwen_audio_live_workspace_calls(true).await;
    qwen_audio_live_workspace_calls(false).await;
}

async fn qwen_audio_live_workspace_calls(host_delegation: bool) {
    use crate::llm::ToolDefinition;
    use tokio_tungstenite::tungstenite::Message;
    struct VoiceTools {
        host_delegation: bool,
    }
    #[async_trait]
    impl LiveToolBridge for VoiceTools {
        fn definitions(&self) -> Vec<ToolDefinition> {
            ["lookup_note", "delegate_agent_task"]
                .into_iter()
                .filter(|name| *name == "lookup_note" || self.host_delegation)
                .map(|name| ToolDefinition {
                    name: name.into(),
                    description: name.into(),
                    parameters: json!({"type":"object","properties":{}}),
                })
                .collect()
        }
        async fn execute(&self, _: &str, _: &str, _: Value) -> Result<String, String> {
            unreachable!()
        }
        async fn execute_for_speech(
            &self,
            _: &str,
            name: &str,
            _: Value,
            speech: Option<(String, String)>,
        ) -> Result<String, String> {
            assert_eq!(speech.unwrap().1, "Read my note.");
            Ok(format!("{name} finished"))
        }
    }
    let protocol = NativeLiveProtocol::QwenAudioLive;
    let config = |model: &str, region: &str| NativeLiveConfig {
        protocol,
        model: model.into(),
        api_key: "fixture-key".into(),
        base_url: protocol
            .connection_endpoint(
                Some(&format!(
                    "https://workspace.{region}.maas.aliyuncs.com/compatible-mode/v1"
                )),
                None,
            )
            .unwrap(),
    };
    let preview = config("qwen-audio-4.0-realtime-preview", "cn-beijing");
    let flash = config("qwen-audio-3.1-realtime-flash", "ap-southeast-1");
    for (cfg, region) in [(&preview, "cn-beijing"), (&flash, "ap-southeast-1")] {
        let request = cfg.request().unwrap();
        assert_eq!(request.uri().to_string(),format!("wss://workspace.{region}.maas.aliyuncs.com/api-ws/v1/live?model=qwen-audio-3.1-live"));
        assert_eq!(request.headers()["Authorization"], "Bearer fixture-key");
        let setup = cfg.setup("test", true, false);
        assert_eq!(setup["session"]["model"], cfg.model);
        assert!(setup["session"]["tools"].is_null());
    }
    assert!(flash.setup("test", true, false)["session"]["turn_detection"].is_null());
    assert!(protocol
        .connection_endpoint(
            Some("https://dashscope.aliyuncs.com/compatible-mode/v1"),
            None
        )
        .is_err());
    assert!(protocol
        .connection_endpoint(
            Some("https://workspace.cn-beijing.maas.aliyuncs.com/compatible-mode/v1"),
            Some("wss://other.cn-beijing.maas.aliyuncs.com/api-ws/v1/live")
        )
        .is_err());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (client, server) = tokio::join!(
        fixture_live_socket(format!("ws://{}", listener.local_addr().unwrap())),
        async { tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await }
    );
    let (mut tx, rx) = server.unwrap().split();
    let peer = tokio::spawn(async move {
        let mut events =
            rx.map(|m| serde_json::from_str::<Value>(m.unwrap().to_text().unwrap()).unwrap());
        let packet = |value: Value| Message::Text(value.to_string().into());
        tx.send(packet(json!({"type":"session.created"})))
            .await
            .unwrap();
        let setup = events.next().await.unwrap();
        assert_eq!(setup["type"], "session.update");
        assert!(setup["event_id"].as_str().is_some());
        let session = &setup["session"];
        assert_eq!(session["turn_detection"]["type"], "duplex");
        assert_eq!(session["delegation"]["type"], "client");
        assert_eq!(session["input_audio_format"], "pcm");
        assert_eq!(session["output_audio_format"], "pcm");
        assert_eq!(session["tools"][0]["name"], "lookup_note");
        tx.send(packet(json!({"type":"session.updated"})))
            .await
            .unwrap();
        assert_eq!(
            events.next().await.unwrap(),
            json!({"type":"session.input_audio.append","audio":"AQACAA=="})
        );
        let call = json!({"type":"session.event","event":{"type":"response.output_item.added","item":{"type":"function_call","name":"lookup_note","call_id":"same","arguments":"{}","status":"completed"}}});
        let task = json!({"type":"session.delegation.created","delegation_id":"same","offset_ms":400,"summary":"An untrusted rewrite."});
        for value in [
            json!({"type":"session.input_transcript.delta","delta":"Read my note.","end_ms":300}),
            call.clone(),
            call,
            task.clone(),
            task,
        ] {
            tx.send(packet(value)).await.unwrap();
        }
        let mut replies = [events.next().await.unwrap(), events.next().await.unwrap()];
        replies.sort_by_key(|v| v["type"].as_str().unwrap().to_owned());
        assert_eq!(
            replies[0],
            json!({"type":"session.commentary.append","delegation_id":"same","content":if host_delegation {"delegate_agent_task finished"} else {"client task finished"}})
        );
        assert_eq!(
            replies[1],
            json!({"type":"session.item.create","item":{"type":"function_call_output","call_id":"same","output":"lookup_note finished"}})
        );
        tx.send(packet(json!({"type":"session.output_audio.delta","delta":"AwAEAA==","start_ms":400,"end_ms":420}))).await.unwrap();
        let typed = events.next().await.unwrap();
        assert_eq!(typed["type"], "session.item.create");
        assert_eq!(typed["item"]["role"], "user");
        assert_eq!(
            typed["item"]["content"][0],
            json!({"type":"input_text","text":"Read next"})
        );
        let close = events.next().await.unwrap();
        assert_eq!(close["type"], "session.close");
        assert!(close["event_id"].is_string());
        tx.send(packet(
            json!({"type":"session.output_transcript.delta","delta":"Done."}),
        ))
        .await
        .unwrap();
        tx.send(packet(
            json!({"type":"session.closed","reason":"close_requested"}),
        ))
        .await
        .unwrap();
    });
    let manager = LiveSessionManager::default();
    let opened = manager
        .start(
            "phone",
            LiveRoute::NativeSocket {
                config: preview,
                socket: Box::new(client.unwrap()),
            },
            LiveOptions {
                voice_conversation: true,
                chat_tools: true,
                tool_bridge: Some(Arc::new(VoiceTools { host_delegation })),
                ..Default::default()
            },
        )
        .unwrap();
    let mut events = manager.subscribe("phone", &opened.id).unwrap();
    until(|| manager.input_state("phone", &opened.id).unwrap().1 == LivePhase::Listening).await;
    assert_eq!(protocol.sample_rate(), 16000);
    assert!(manager
        .frame("phone", &opened.id, "image/png", &png(1))
        .is_err());
    manager
        .audio("phone", &opened.id, vec![1, 0, 2, 0])
        .unwrap();
    if !host_delegation {
        let pending = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let LiveEventKind::Delegations { pending } = events.recv().await.unwrap().kind {
                    if !pending.is_empty() {
                        break pending;
                    }
                }
            }
        })
        .await
        .expect("local client delegation");
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].prompt, "Read my note.");
        manager
            .resolve_delegation(
                "phone",
                &opened.id,
                pending[0].id.clone(),
                "client task finished".into(),
            )
            .unwrap();
    }
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let LiveEventKind::OutputAudio { data, .. } = events.recv().await.unwrap().kind {
                assert_eq!(data, "AwAEAA==");
                break;
            }
        }
    })
    .await
    .unwrap();
    assert!(opened.text_input);
    manager
        .text("phone", &opened.id, "Read next".into())
        .await
        .unwrap();
    let ended = manager.stop("phone", &opened.id).await.unwrap();
    assert_eq!(ended.phase, LivePhase::Stopped);
    assert!(ended
        .entries
        .iter()
        .any(|e| e.text == "Done." && e.complete));
    peer.await.unwrap();
}

#[tokio::test]
async fn duplex_followup_tools_keep_the_original_spoken_request() {
    use tokio_tungstenite::tungstenite::Message;

    struct ReadSelection(Arc<Notify>, Arc<Notify>);
    #[async_trait]
    impl LiveToolBridge for ReadSelection {
        fn definitions(&self) -> Vec<crate::llm::ToolDefinition> {
            ["read_selection", "computer_use"]
                .into_iter()
                .map(|name| crate::llm::ToolDefinition {
                    name: name.into(),
                    description: "Read the current selection".into(),
                    parameters: json!({"type":"object","properties":{}}),
                })
                .collect()
        }
        async fn execute(&self, _: &str, _: &str, _: Value) -> Result<String, String> {
            unreachable!()
        }
        async fn execute_for_speech(
            &self,
            call: &str,
            _: &str,
            args: Value,
            speech: Option<(String, String)>,
        ) -> Result<String, String> {
            assert_eq!(args, json!({}));
            let (_, request) = speech.ok_or("Speech required")?;
            if call == "pending-control" {
                self.0.notify_one();
                return std::future::pending().await;
            }
            if call == "slow-read" {
                self.1.notified().await;
            }
            if call == "retryable" {
                return Err("Selection is not ready".into());
            }
            Ok(format!("{call} for {request}"))
        }
    }
    for protocol in [
        NativeLiveProtocol::OpenAiRealtime,
        NativeLiveProtocol::QwenRealtime,
        NativeLiveProtocol::GeminiLive,
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (client, server) = tokio::join!(
            fixture_live_socket(format!("ws://{}", listener.local_addr().unwrap())),
            async { tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await }
        );
        let manager = LiveSessionManager::default();
        let started_control = Arc::new(Notify::new());
        let release_read = Arc::new(Notify::new());
        let opened = manager
            .start(
                "desktop",
                LiveRoute::NativeSocket {
                    config: NativeLiveConfig {
                        protocol,
                        model: protocol.default_model().into(),
                        api_key: "fixture".into(),
                        base_url: None,
                    },
                    socket: Box::new(client.unwrap()),
                },
                LiveOptions {
                    tool_bridge: Some(Arc::new(ReadSelection(
                        started_control.clone(),
                        release_read.clone(),
                    ))),
                    voice_conversation: true,
                    chat_tools: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let mut peer = server.unwrap();
        let packet = |v: Value| Message::Text(v.to_string().into());
        let gemini = protocol == NativeLiveProtocol::GeminiLive;
        tokio::time::timeout(Duration::from_secs(5), async {
            if protocol == NativeLiveProtocol::QwenRealtime {
                peer.send(packet(json!({"type":"session.created"}))).await.unwrap();
            }
            let setup: Value = serde_json::from_str(peer.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
            if gemini {
                let function = &setup["setup"]["tools"][0]["functionDeclarations"][0];
                assert_eq!(function["name"], "read_selection");
                assert!(function.get("parametersJsonSchema").is_none());
            }
            let request = "Compare the two selections";
            let (ready, speech) = if gemini {
                (json!({"setupComplete":{}}), json!({"serverContent":{"inputTranscription":{"text":request}}}))
            } else {
                (json!({"type":"session.updated"}), json!({"type":"conversation.item.input_audio_transcription.completed","item_id":"speech","transcript":request}))
            };
            peer.send(packet(ready)).await.unwrap();
            peer.send(packet(speech)).await.unwrap();
            for id in ["first", "retryable", "second", "after-interruption"] {
                if id == "after-interruption" {
                    let control = if gemini {
                        json!({"toolCall":{"functionCalls":[
                            {"id":"pending-control","name":"computer_use","args":{}},
                            {"id":"slow-read","name":"read_selection","args":{}}
                        ]}})
                    } else {
                        json!({"type":"response.done","response":{"id":"control","status":"completed","output":[
                            {"type":"function_call","call_id":"pending-control","name":"computer_use","arguments":"{}"},
                            {"type":"function_call","call_id":"second-control","name":"computer_use","arguments":"{}"},
                            {"type":"function_call","call_id":"slow-read","name":"read_selection","arguments":"{}"}
                        ]}})
                    };
                    peer.send(packet(control)).await.unwrap();
                    started_control.notified().await;
                    if !gemini {
                        let busy = peer.next().await.unwrap().unwrap().into_text().unwrap();
                        assert!(busy.contains("second-control") && busy.contains("still active"));
                    }
                    let interrupt = if gemini {
                        json!({"serverContent":{"interrupted":true}})
                    } else {
                        json!({"type":"input_audio_buffer.speech_started"})
                    };
                    peer.send(packet(interrupt)).await.unwrap();
                    let interrupted = peer.next().await.unwrap().unwrap().into_text().unwrap();
                    assert!(interrupted.contains("pending-control") && interrupted.contains("Interrupted by the user"), "{interrupted}");
                    release_read.notify_one();
                    let late = peer.next().await.unwrap().unwrap().into_text().unwrap();
                    assert!(late.contains("slow-read"), "{late}");
                    if gemini {
                        assert!(interrupted.contains("SILENT") && late.contains("SILENT"));
                    }
                }
                if gemini {
                    if id == "second" {
                        // A filler and a model-only turn can complete before the next tool call.
                        for _ in 0..2 {
                            peer.send(packet(json!({"serverContent":{"turnComplete":true,"interactionStatus":"IN_PROGRESS"}}))).await.unwrap();
                        }
                    } else if id == "after-interruption" {
                        peer.send(packet(json!({"serverContent":{"interrupted":true}}))).await.unwrap();
                    }
                    let mut call = json!({"id":id,"name":"read_selection"});
                    if id != "second" { call["args"] = json!({}); }
                    peer.send(packet(json!({"toolCall":{"functionCalls":[call]}}))).await.unwrap();
                } else {
                    if id == "after-interruption" {
                        peer.send(packet(json!({"type":"response.created","response":{"id":"answer"}}))).await.unwrap();
                        peer.send(packet(json!({"type":"response.done","response":{"id":"answer","status":"completed","output":[]}}))).await.unwrap();
                        peer.send(packet(json!({"type":"input_audio_buffer.speech_started"}))).await.unwrap();
                    }
                    peer.send(packet(json!({"type":"response.created","response":{"id":id}}))).await.unwrap();
                    peer.send(packet(json!({"type":"response.done","response":{"id":id,"status":"completed","output":[{"type":"function_call","call_id":id,"name":"read_selection","arguments":"{}"}]}}))).await.unwrap();
                }
                let result: Value = serde_json::from_str(peer.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
                let output = if gemini {
                    let result = &result["toolResponse"]["functionResponses"][0];
                    assert_eq!(result["id"], id);
                    result["response"].clone()
                } else {
                    assert_eq!(result["item"]["call_id"], id);
                    let resume: Value = serde_json::from_str(peer.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
                    assert_eq!(resume["type"], "response.create");
                    serde_json::from_str(result["item"]["output"].as_str().unwrap()).unwrap()
                };
                let expected = match id {
                    "retryable" => json!({"error":"Selection is not ready"}),
                    "after-interruption" => json!({"error":"Speech required"}),
                    _ => json!({"result":format!("{id} for {request}")}),
                };
                assert_eq!(output, expected, "{protocol:?} {id}");
            }
            // An explicit typed correction interrupts generation but cannot
            // authorize a late function from that old response.
            let start = if gemini {
                json!({"serverContent":{"outputTranscription":{"text":"I will continue"}}})
            } else {
                json!({"type":"response.created","response":{"id":"old-answer"}})
            };
            peer.send(packet(start)).await.unwrap();
            until(|| manager.snapshot("desktop",&opened.id).unwrap().phase == LivePhase::Analyzing).await;
            let note = "改用右侧按钮，先不要点击";
            assert!(opened.text_input);
            assert!(manager.text("other", &opened.id, note.into()).await.is_err());
            assert!(manager.text("desktop", &opened.id, " ".into()).await.is_err());
            manager.text("desktop", &opened.id, note.into()).await.unwrap();
            let typed = manager.snapshot("desktop",&opened.id).unwrap();
            let user = typed.entries.iter().filter(|e|e.id.starts_with("typed:")).collect::<Vec<_>>();
            assert_eq!(user.len(),1);
            assert!(user[0].complete && user[0].text == note && user[0].role == "user");
            if !gemini {
                let abort: Value = serde_json::from_str(peer.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
                assert_eq!(abort["type"],"response.cancel");
                if protocol == NativeLiveProtocol::OpenAiRealtime {
                    assert_eq!(abort["response_id"],"old-answer");
                }
            }
            let text: Value = serde_json::from_str(peer.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(text, protocol::text(protocol, note));
            let call = json!({"type":"function_call","call_id":"fresh","name":"read_selection","arguments":"{}"});
            if gemini {
                peer.send(packet(json!({"serverContent":{"interrupted":true}}))).await.unwrap();
                peer.send(packet(json!({"serverContent":{"turnComplete":true,"interactionStatus":"IN_PROGRESS"}}))).await.unwrap();
                peer.send(packet(json!({"toolCall":{"functionCalls":[{"id":"fresh","name":"read_selection","args":{}}]}}))).await.unwrap();
            } else {
                peer.send(packet(json!({"type":"response.done","response":{"id":"old-answer","status":"completed","output":[
                    {"type":"function_call","call_id":"old","name":"read_selection","arguments":"{}"}
                ]}}))).await.unwrap();
                let resume: Value = serde_json::from_str(peer.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
                assert_eq!(resume["type"],"response.create");
                peer.send(packet(json!({"type":"response.created","response":{"id":"new-answer"}}))).await.unwrap();
                peer.send(packet(json!({"type":"response.done","response":{"id":"new-answer","status":"completed","output":[call]}}))).await.unwrap();
            }
            let reply = peer.next().await.unwrap().unwrap().into_text().unwrap();
            assert!(reply.contains(&format!("fresh for {note}")), "{protocol:?} {reply}");
        }).await.unwrap();
        manager.stop("desktop", &opened.id).await.unwrap();
    }
}

#[tokio::test]
async fn native_tool_calls_keep_capture_open_and_return_correlated_results() {
    use tokio_tungstenite::tungstenite::Message;
    for protocol in [
        NativeLiveProtocol::OpenAiRealtime,
        NativeLiveProtocol::QwenRealtime,
        NativeLiveProtocol::GeminiLive,
    ] {
        let gemini = protocol == NativeLiveProtocol::GeminiLive;
        let model = if gemini {
            "gemini-4-live"
        } else {
            protocol.default_model()
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (client, server) =
            tokio::join!(fixture_live_socket(format!("ws://{address}")), async {
                tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await
            });
        let (mut tx, rx) = server.unwrap().split();
        let peer = tokio::spawn(async move {
            let packet = |v: Value| Message::Text(v.to_string().into());
            let mut rx =
                rx.map(|v| serde_json::from_str::<Value>(v.unwrap().to_text().unwrap()).unwrap());
            if protocol == NativeLiveProtocol::QwenRealtime {
                tx.send(packet(json!({"type":"session.created"})))
                    .await
                    .unwrap();
            }
            let setup = rx.next().await.unwrap();
            let declaration = match protocol {
                NativeLiveProtocol::OpenAiRealtime | NativeLiveProtocol::QwenAudioLive => {
                    &setup["session"]["tools"][0]
                }
                NativeLiveProtocol::QwenRealtime => &setup["session"]["tools"][0]["function"],
                NativeLiveProtocol::GeminiLive => {
                    assert_eq!(setup["setup"]["model"], "models/gemini-4-live");
                    assert_eq!(
                        setup["setup"]["contextWindowCompression"],
                        json!({"slidingWindow": {}})
                    );
                    assert!(setup["setup"]["generationConfig"]
                        .get("thinkingConfig")
                        .is_none());
                    let function = &setup["setup"]["tools"][0]["functionDeclarations"][0];
                    assert_eq!(function["behavior"], "NON_BLOCKING");
                    function
                }
            };
            assert_eq!(declaration["name"], delegation::TOOL);
            tx.send(packet(if gemini {
                json!({"setupComplete":{}})
            } else {
                json!({"type":"session.updated"})
            }))
            .await
            .unwrap();
            let request = if gemini {
                json!({"toolCall":{"functionCalls":[{"id":"call-1","name":"ask_nexa","args":{"prompt":"Run the job"}}]}})
            } else {
                tx.send(packet(
                    json!({"type":"response.created","response":{"id":"r"}}),
                ))
                .await
                .unwrap();
                json!({"type":"response.function_call_arguments.done","call_id":"call-1","name":"ask_nexa","arguments":"{\"prompt\":\"Run the job\"}"})
            };
            tx.send(packet(request.clone())).await.unwrap();
            tx.send(packet(request.clone())).await.unwrap();
            if !gemini {
                let mut second = request;
                second["call_id"] = json!("call-2");
                tx.send(packet(second)).await.unwrap();
                tx.send(packet(
                    json!({"type":"response.done","response":{"id":"r","status":"completed"}}),
                ))
                .await
                .unwrap();
            }
            assert_eq!(rx.next().await.unwrap(), protocol::audio(protocol, &[0, 0]));
            let result = rx.next().await.unwrap();
            if gemini {
                let reply = &result["toolResponse"]["functionResponses"][0];
                assert_eq!(reply["id"], "call-1");
                assert_eq!(reply["response"]["result"], "The job started.");
                assert_eq!(reply["scheduling"], "WHEN_IDLE");
            } else {
                assert_eq!(
                    result["item"],
                    json!({"type":"function_call_output","call_id":"call-1","output":json!({"result":"The job started."}).to_string()})
                );
                assert_eq!(rx.next().await.unwrap()["item"]["call_id"], "call-2");
                assert_eq!(rx.next().await.unwrap()["type"], "response.create");
            }
        });
        let manager = LiveSessionManager::default();
        let opened = manager
            .start(
                "desktop",
                LiveRoute::NativeSocket {
                    config: NativeLiveConfig {
                        protocol,
                        api_key: "test".into(),
                        model: model.into(),
                        base_url: None,
                    },
                    socket: Box::new(client.unwrap()),
                },
                LiveOptions {
                    voice_conversation: true,
                    chat_tools: true,
                    ..Default::default()
                },
            )
            .unwrap();
        until(|| {
            manager
                .snapshot("desktop", &opened.id)
                .unwrap()
                .pending_delegations
                .len()
                == if gemini { 1 } else { 2 }
        })
        .await;
        manager.audio("desktop", &opened.id, vec![0, 0]).unwrap();
        manager
            .resolve_delegation(
                "desktop",
                &opened.id,
                "call-1".into(),
                "The job started.".into(),
            )
            .unwrap();
        if !gemini {
            until(|| {
                manager
                    .snapshot("desktop", &opened.id)
                    .unwrap()
                    .pending_delegations
                    .len()
                    == 1
            })
            .await;
            manager
                .resolve_delegation(
                    "desktop",
                    &opened.id,
                    "call-2".into(),
                    "Second result.".into(),
                )
                .unwrap();
        }
        tokio::time::timeout(Duration::from_secs(5), peer)
            .await
            .unwrap()
            .unwrap();
    }
}

#[tokio::test]
async fn live_host_reads_scoped_files_on_the_socket_without_a_renderer() {
    use crate::{conversation::CreateConversationInput, db::Database, workspace::Workspace};
    use tokio_tungstenite::tungstenite::Message;
    let db = Arc::new(Database::open_memory().unwrap());
    let chat = db
        .create_conversation(&CreateConversationInput {
            provider: "openai".into(),
            model: "test".into(),
            system_prompt: None,
            collection_context: None,
            project_id: None,
            persona_id: None,
        })
        .unwrap();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(
        folder.path().join("note.txt"),
        "evidence from the workspace",
    )
    .unwrap();
    let outside = tempfile::NamedTempFile::new().unwrap();
    let bridge = Arc::new(LocalLiveTools::new(db, chat.id).with_default_workspace(
        Workspace::validate(&[folder.path().display().to_string()]).unwrap(),
    ));
    assert!(bridge
        .execute("outside", "read_file", json!({"path":outside.path()}))
        .await
        .is_err());
    assert!(bridge
        .execute("write", "create_file", json!({"path":"note.txt"}))
        .await
        .is_err());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (socket, server) = tokio::join!(
        fixture_live_socket(format!("ws://{}", listener.local_addr().unwrap())),
        async { tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await }
    );
    let mut peer = server.unwrap();
    let manager = LiveSessionManager::default();
    let snapshot = manager
        .start(
            "desktop",
            LiveRoute::NativeSocket {
                config: NativeLiveConfig {
                    protocol: NativeLiveProtocol::GeminiLive,
                    model: "gemini-3.8-live-extended-thinking".into(),
                    api_key: "test".into(),
                    base_url: None,
                },
                socket: Box::new(socket.unwrap()),
            },
            LiveOptions {
                tool_bridge: Some(bridge),
                voice_conversation: true,
                chat_tools: true,
                ..Default::default()
            },
        )
        .unwrap();
    tokio::time::timeout(Duration::from_secs(8), async {
        let setup: Value = serde_json::from_str(peer.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        let funcs=setup["setup"]["tools"][0]["functionDeclarations"].as_array().unwrap();
        assert!(funcs.iter().any(|f|f["name"]=="read_file"));
        assert!(funcs.iter().all(|f| f["behavior"]=="NON_BLOCKING" && f["name"]!="ask_nexa"));
        for packet in [json!({"setupComplete":{}}), json!({"toolCall":{"functionCalls":[{"id":"read","name":"read_file","args":{"path":"note.txt"}}]}})] {
            peer.send(Message::Text(packet.to_string().into())).await.unwrap();
        }
        let reply: Value = serde_json::from_str(peer.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        let result = &reply["toolResponse"]["functionResponses"][0];
        assert_eq!(result["id"], "read");
        assert_eq!(result["name"], "read_file");
        assert!(result.get("scheduling").is_none());
        assert!(result["response"]["result"].as_str().unwrap().contains("evidence from the workspace"), "{reply}");
        let state = manager.snapshot("desktop",&snapshot.id).unwrap();
        assert!(state.pending_delegations.is_empty());
        assert!(state.entries.iter().any(|e| e.text == "read_file · completed"));
    }).await.unwrap();
    manager.stop("desktop", &snapshot.id).await.unwrap();
}

#[tokio::test]
async fn openai_voice_turns_use_vad_and_report_played_audio_without_saving_pcm() {
    use tokio_tungstenite::tungstenite::Message;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let setup: Value =
            serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(setup["session"]["output_modalities"], json!(["audio"]));
        assert_eq!(
            setup["session"]["audio"]["input"]["turn_detection"]["interrupt_response"],
            true
        );
        socket
            .send(Message::Text(
                json!({"type":"session.updated"}).to_string().into(),
            ))
            .await
            .unwrap();
        let audio: Value =
            serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(audio["type"], "input_audio_buffer.append");
        for event in [
            json!({"type":"input_audio_buffer.committed","item_id":"u"}),
            json!({"type":"response.created","response":{"id":"r"}}),
            json!({"type":"response.output_audio.delta","item_id":"a","content_index":0,"delta":"AQACAA=="}),
            json!({"type":"input_audio_buffer.speech_started","item_id":"u2"}),
            json!({"type":"response.output_audio.delta","item_id":"a","content_index":0,"delta":"AgADAA=="}),
            json!({"type":"response.done","response":{"id":"r","status":"cancelled"}}),
        ] {
            socket
                .send(Message::Text(event.to_string().into()))
                .await
                .unwrap();
        }
        let control: Value =
            serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(
            control,
            json!({"type":"conversation.item.truncate","item_id":"a","content_index":0,"audio_end_ms":0})
        );
        for event in [
            json!({"type":"response.created","response":{"id":"r2"}}),
            json!({"type":"response.output_audio.delta","item_id":"long","content_index":1,"delta":"AwAEAA=="}),
        ] {
            socket
                .send(Message::Text(event.to_string().into()))
                .await
                .unwrap();
        }
        let cancel: Value =
            serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(cancel["type"], "response.cancel");
        assert_eq!(cancel["response_id"], "r2");
        let cutoff: Value =
            serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(cutoff["type"], "conversation.item.truncate");
        assert_eq!(cutoff["item_id"], "long");
        assert_eq!(cutoff["content_index"], 1);
        assert_eq!(cutoff["audio_end_ms"], 17);
        for event in [
            json!({"type":"response.output_audio.delta","item_id":"long","content_index":1,"delta":"BAAFAA=="}),
            json!({"type":"response.done","response":{"id":"r2","status":"cancelled"}}),
            json!({"type":"response.created","response":{"id":"r3"}}),
            json!({"type":"response.output_audio.delta","item_id":"next","content_index":0,"delta":"BQAGAA=="}),
            json!({"type":"response.done","response":{"id":"r3","status":"completed"}}),
        ] {
            socket
                .send(Message::Text(event.to_string().into()))
                .await
                .unwrap();
        }
    });
    let socket = fixture_live_socket(format!("ws://{address}"))
        .await
        .unwrap();
    let manager = LiveSessionManager::default();
    let opened = manager
        .start(
            "phone",
            LiveRoute::NativeSocket {
                config: NativeLiveConfig {
                    protocol: NativeLiveProtocol::OpenAiRealtime,
                    model: "fixture".into(),
                    api_key: "fixture".into(),
                    base_url: None,
                },
                socket: Box::new(socket),
            },
            LiveOptions {
                voice_conversation: true,
                ..Default::default()
            },
        )
        .unwrap();
    let mut events = manager.subscribe("phone", &opened.id).unwrap();
    until(|| manager.input_state("phone", &opened.id).unwrap().1 == LivePhase::Listening).await;
    manager.audio("phone", &opened.id, vec![0; 4800]).unwrap();
    let mut chunks = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match events.recv().await.unwrap().kind {
                LiveEventKind::OutputAudio { item_id, data, .. } => {
                    chunks.push(data);
                    if item_id == "long" {
                        assert!(manager
                            .playback_cutoff("other", &opened.id, item_id.clone(), 1, 17, true)
                            .is_err());
                        manager
                            .playback_cutoff("phone", &opened.id, item_id, 1, 17, true)
                            .unwrap();
                    }
                }
                LiveEventKind::PlaybackInterrupted => {
                    assert!(manager
                        .truncate_playback("other", &opened.id, "a".into(), 0, 0)
                        .is_err());
                    manager
                        .truncate_playback("phone", &opened.id, "a".into(), 0, 0)
                        .unwrap();
                }
                LiveEventKind::State {
                    phase: LivePhase::Listening,
                    ..
                } if chunks.len() == 3 => break,
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(chunks, ["AQACAA==", "AwAEAA==", "BQAGAA=="]);
    assert!(manager
        .snapshot("phone", &opened.id)
        .unwrap()
        .entries
        .iter()
        .any(|entry| entry.id == "playback-overrun:long" && entry.role == "notice"));
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap();
    assert!(
        !serde_json::to_string(&manager.snapshot("phone", &opened.id).unwrap())
            .unwrap()
            .contains("AQACAA==")
    );
}

#[tokio::test]
async fn qwen_and_gemini_keep_listening_after_playback_falls_behind() {
    use tokio_tungstenite::tungstenite::Message;
    for (protocol, model) in [
        (
            NativeLiveProtocol::QwenRealtime,
            "qwen3.8-omni-flash-realtime",
        ),
        (
            NativeLiveProtocol::QwenRealtime,
            "qwen-audio-3.1-realtime-plus",
        ),
        (
            NativeLiveProtocol::GeminiLive,
            "gemini-3.8-live-extended-thinking",
        ),
    ] {
        let gemini = protocol == NativeLiveProtocol::GeminiLive;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (socket, server) =
            tokio::join!(fixture_live_socket(format!("ws://{address}")), async {
                tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await
            });
        let (mut send, mut receive) = server.unwrap().split();
        let peer = tokio::spawn(async move {
            if !gemini {
                send.send(Message::Text(
                    json!({"type":"session.created"}).to_string().into(),
                ))
                .await
                .unwrap();
            }
            let setup: Value =
                serde_json::from_str(receive.next().await.unwrap().unwrap().to_text().unwrap())
                    .unwrap();
            if gemini {
                assert_eq!(setup["setup"]["model"], format!("models/{model}"));
            } else {
                assert_eq!(
                    setup["session"]["turn_detection"]["type"],
                    if protocol.is_voice_only(model) {
                        "server_vad"
                    } else {
                        "semantic_vad"
                    }
                );
                assert_eq!(
                    setup["session"].get("input_audio_transcription").is_none(),
                    protocol.is_voice_only(model)
                );
            }
            let ready = if gemini {
                json!({"setupComplete":{}})
            } else {
                json!({"type":"session.updated"})
            };
            send.send(Message::Text(ready.to_string().into()))
                .await
                .unwrap();
            let _mic = receive.next().await.unwrap().unwrap();
            let audio = |item, pcm| {
                if gemini {
                    json!({"serverContent":{"modelTurn":{"parts":[{"inlineData":{"mimeType":"audio/pcm;rate=24000","data":pcm}}]}}})
                } else {
                    json!({"type":"response.audio.delta","item_id":item,"delta":pcm})
                }
            };
            let started = json!({"type":"response.created"});
            if !gemini {
                send.send(Message::Text(started.to_string().into()))
                    .await
                    .unwrap();
            }
            send.send(Message::Text(audio("long", "AQACAA==").to_string().into()))
                .await
                .unwrap();
            if !gemini {
                let cancel: Value =
                    serde_json::from_str(receive.next().await.unwrap().unwrap().to_text().unwrap())
                        .unwrap();
                assert_eq!(cancel["type"], "response.cancel");
            }
            // Gemini automatic VAD remains open. Neither protocol accepts an OpenAI audio cutoff.
            let mic: Value =
                serde_json::from_str(receive.next().await.unwrap().unwrap().to_text().unwrap())
                    .unwrap();
            if gemini {
                assert!(mic.pointer("/realtimeInput/audio/data").is_some());
            } else {
                assert_eq!(mic["type"], "input_audio_buffer.append");
            }
            let done = if gemini {
                json!({"serverContent":{"turnComplete":true}})
            } else {
                json!({"type":"response.done"})
            };
            let mut events = vec![audio("long", "AgADAA=="), done];
            if !gemini {
                events.push(started);
            }
            events.push(audio("next", "AwAEAA=="));
            for event in events {
                send.send(Message::Text(event.to_string().into()))
                    .await
                    .unwrap();
            }
        });
        let manager = LiveSessionManager::default();
        let opened = manager
            .start(
                "phone",
                LiveRoute::NativeSocket {
                    config: NativeLiveConfig {
                        protocol,
                        model: model.into(),
                        api_key: "fixture".into(),
                        base_url: None,
                    },
                    socket: Box::new(socket.unwrap()),
                },
                LiveOptions {
                    voice_conversation: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let mut events = manager.subscribe("phone", &opened.id).unwrap();
        until(|| manager.input_state("phone", &opened.id).unwrap().1 == LivePhase::Listening).await;
        manager.audio("phone", &opened.id, vec![0; 3200]).unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let LiveEventKind::OutputAudio { item_id, data, .. } =
                    events.recv().await.unwrap().kind
                {
                    if data == "AwAEAA==" {
                        break;
                    }
                    assert_eq!(data, "AQACAA==");
                    manager
                        .playback_cutoff("phone", &opened.id, item_id, 0, 0, true)
                        .unwrap();
                    manager.audio("phone", &opened.id, vec![0; 3200]).unwrap();
                }
            }
        })
        .await
        .unwrap();
        assert!(manager
            .snapshot("phone", &opened.id)
            .unwrap()
            .entries
            .iter()
            .any(|entry| entry.role == "notice" && entry.id.starts_with("playback-overrun:")));
        peer.await.unwrap();
    }
}

#[tokio::test]
async fn meeting_archive_survives_window_eviction_revisions_and_summary_races() {
    let db = crate::db::Database::open_memory().unwrap();
    let executor = crate::db_executor::DatabaseExecutor::new(db.clone(), 2).unwrap();
    let manager = LiveSessionManager::default();
    let observer = Arc::new(SlowObserver {
        requests: Default::default(),
        release: Default::default(),
    });
    let opened = manager
        .start(
            "phone",
            LiveRoute::Incremental {
                provider: observer.clone(),
                request: Default::default(),
            },
            LiveOptions {
                meeting: Some(
                    serde_json::from_value(json!({"skill":"minutes","language":"en"})).unwrap(),
                ),
                archive_db: Some(executor.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    // Two hours at one turn every three seconds, fed in bursts with no UI
    // subscriber. The socket's 64-event broadcast cannot be the archive source.
    for n in 0..2400 {
        let id = format!("speech:{n}");
        for (text, complete) in [
            ("interim".into(), false),
            (format!("Final evidence number {n}"), true),
        ] {
            manager
                .transcript("phone", &opened.id, &id, &text, false, complete)
                .unwrap();
        }
        if n % 256 == 255 {
            until(|| {
                db.conn()
                    .query_row("SELECT count(*) FROM live_record_entries", [], |row| {
                        row.get::<_, usize>(0)
                    })
                    .unwrap()
                    > n
            })
            .await;
        }
    }
    assert_eq!(
        manager.snapshot("phone", &opened.id).unwrap().entries.len(),
        MAX_ENTRIES
    );
    assert!(db.list_live_records("desktop", None).unwrap().is_empty());
    assert!(manager
        .stop_and_archive(&executor, "another-phone", &opened.id)
        .await
        .is_err());
    // Fail the first terminal transaction, after earlier checkpoints succeeded.
    // Retrying must preserve both the prefix and all final revisions.
    let attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    {
        use rusqlite::functions::FunctionFlags;
        let attempts = attempts.clone();
        let conn = db.conn();
        conn.create_scalar_function(
            "first_terminal_attempt",
            0,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_INNOCUOUS,
            move |_| Ok(attempts.fetch_add(1, Ordering::SeqCst) == 0),
        )
        .unwrap();
        conn.execute_batch(
            "CREATE TEMP TRIGGER fail_once BEFORE INSERT ON live_records
            WHEN NEW.started_at <> '' AND first_terminal_attempt()
            BEGIN SELECT RAISE(ABORT, 'simulated transient write failure'); END;",
        )
        .unwrap();
    }
    let stopped = manager
        .stop_and_archive(&executor, "phone", &opened.id)
        .await
        .unwrap();
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    assert_eq!(stopped.entries.len(), 2400);
    assert_eq!(stopped.metrics.omitted_entries, 0);
    assert!(stopped
        .entries
        .iter()
        .enumerate()
        .all(|(i, e)| e.complete && e.text == format!("Final evidence number {i}")));
    let mut record = manager
        .record_for_summary(&db, "desktop", &opened.id)
        .unwrap();
    let old = record.clone();
    manager
        .edit_meeting(
            &db,
            "desktop",
            &opened.id,
            serde_json::from_value(json!({
                "skill":"minutes","language":"en","notes":{"people":{"person":"Alice"},
                "edits":{"speech:0":{"speaker":"person","text":"Corrected opening"}}}
            }))
            .unwrap(),
        )
        .unwrap();
    record.summary = Some("Stale".into());
    assert!(db.save_live_record("phone", &record).is_err());
    db.save_live_record("phone", &old).unwrap();
    let mut record = db.load_live_record("phone", &opened.id).unwrap();
    assert!(record.summary.is_none());
    observer.requests.lock().unwrap().clear();
    summarize_live_record(&mut record, observer.as_ref(), persistent_chat_request())
        .await
        .unwrap();
    {
        let sent = observer.requests.lock().unwrap();
        assert!(sent.len() > 1);
        assert!(sent
            .iter()
            .all(|request| request.reasoning_effort.is_none()));
        assert!(sent[0].messages[1]
            .text_content()
            .contains("[Alice] Corrected opening"));
        let last = sent.last().unwrap().messages[1].text_content();
        assert!(last.contains("Final evidence number 2399") && last.contains("Earlier decision"));
    }
    db.save_live_record("desktop", &record).unwrap();
    db.delete_live_record("another-phone", &opened.id).unwrap();
    assert_eq!(
        db.load_live_record("phone", &opened.id)
            .unwrap()
            .snapshot
            .entries
            .len(),
        2400
    );
    db.delete_live_record("desktop", &opened.id).unwrap();
    assert!(db.save_live_record("phone", &record).is_err());
    let rows: usize = db
        .conn()
        .query_row("SELECT count(*) FROM live_record_entries", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn live_records_preserve_summary_and_enforce_device_ownership() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("live.db");
    let db = crate::db::Database::new(&path).unwrap();
    let record = LiveRecord {
        snapshot: LiveSnapshot {
            text_input: false,
            meeting_result: None,
            meeting: None,
            pending_delegations: vec![],
            conversation_id: None,
            voice_conversation: false,
            id: "record".into(),
            mode: LiveMode::Incremental,
            model: "qwen".into(),
            phase: LivePhase::Stopped,
            sample_rate: 16000,
            started_at: chrono::Utc::now().to_rfc3339(),
            sequence: 1,
            entries: vec![],
            metrics: LiveMetrics::default(),
            error: None,
        },
        summary: Some("Summary".into()),
    };
    db.save_live_record("phone-a", &record).unwrap();
    db.save_live_record(
        "phone-a",
        &LiveRecord {
            summary: None,
            ..record.clone()
        },
    )
    .unwrap();
    assert_eq!(
        db.load_live_record("phone-a", "record")
            .unwrap()
            .summary
            .as_deref(),
        Some("Summary")
    );
    assert!(db.load_live_record("phone-b", "record").is_err());
    assert!(db.list_live_records("phone-b", None).unwrap().is_empty());
    assert_eq!(db.list_live_records("desktop", None).unwrap().len(), 1);
    db.save_live_record(
        "desktop",
        &LiveRecord {
            summary: Some("Updated".into()),
            ..record.clone()
        },
    )
    .unwrap();
    assert_eq!(
        db.load_live_record("phone-a", "record")
            .unwrap()
            .summary
            .as_deref(),
        Some("Updated")
    );
    db.delete_live_record("phone-b", "record").unwrap();
    assert!(db.load_live_record("phone-a", "record").is_ok());
    db.delete_live_record("desktop", "record").unwrap();
    assert!(db.save_live_record("phone-a", &record).is_err());
    assert!(db.list_live_records("desktop", None).unwrap().is_empty());
    assert!(db.load_live_record("phone-a", "record").is_err());
    let mut older = record.clone();
    for n in 0..51 {
        older.snapshot.id = format!("archived-{n:02}");
        db.save_live_record("phone-a", &older).unwrap();
    }
    let first = db.list_live_records("phone-a", None).unwrap();
    assert_eq!(first.len(), 50);
    assert_eq!(first[49]["id"], "archived-01");
    let before = (older.snapshot.started_at, "archived-01".to_owned());
    let second = db.list_live_records("desktop", Some(before)).unwrap();
    assert_eq!(second.len(), 1);
    assert_eq!(second[0]["id"], "archived-00");

    // Simulate process loss after a committed batch and before the terminal event.
    let mut interrupted = record.snapshot.clone();
    interrupted.id = "interrupted".to_owned();
    interrupted.phase = LivePhase::Listening;
    interrupted.metrics.omitted_entries = 1;
    let turn = LiveEntry {
        id: "speech".into(),
        role: "user".into(),
        text: "Last committed words".into(),
        complete: false,
        at_ms: 4200,
        speaker_id: Some("track-1".into()),
    };
    db.save_live_batch(
        "phone-a",
        &interrupted,
        &HashMap::from([(turn.id.clone(), (0, turn))]),
    )
    .unwrap();
    drop(db);
    let db = crate::db::Database::new(&path).unwrap();
    let recovered = db
        .load_live_record("phone-a", "interrupted")
        .unwrap()
        .snapshot;
    assert_eq!(recovered.phase, LivePhase::Error);
    assert_eq!(recovered.entries[0].speaker_id.as_deref(), Some("track-1"));
    assert_eq!(recovered.entries[0].text, "Last committed words");
    assert_eq!(recovered.metrics.omitted_entries, 0);
    assert!(db.load_live_record("phone-b", "interrupted").is_err());
    assert!(db.load_live_record("desktop", "record").is_err());
}

#[tokio::test]
async fn stop_interrupts_a_model_that_never_finishes() {
    let manager = LiveSessionManager::default();
    let db = crate::db::Database::open_memory().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let opened = manager
        .start(
            "owner",
            LiveRoute::Incremental {
                provider: Arc::new(SlowObserver {
                    requests: requests.clone(),
                    release: Arc::new(Notify::new()),
                }),
                request: CompletionRequest {
                    model: "slow".into(),
                    ..Default::default()
                },
            },
            LiveOptions::default(),
        )
        .unwrap();
    manager
        .transcript("owner", &opened.id, "speech", "test", false, true)
        .unwrap();
    until(|| !requests.lock().unwrap().is_empty()).await;
    assert!(manager
        .record_for_summary(&db, "owner", &opened.id)
        .is_err());
    let stopped = tokio::time::timeout(
        Duration::from_millis(250),
        manager.stop("owner", &opened.id),
    )
    .await
    .expect("stop must interrupt the pending model request")
    .unwrap();
    assert_eq!(stopped.phase, LivePhase::Stopped);
    assert!(db.load_live_record("owner", &opened.id).is_err());
    let mut record = manager
        .record_for_summary(&db, "owner", &opened.id)
        .unwrap();
    assert_eq!(record.snapshot.phase, LivePhase::Stopped);
    assert!(manager
        .record_for_summary(&db, "another-phone", &opened.id)
        .is_err());
    record.summary = Some("Already summarized".into());
    db.save_live_record("owner", &record).unwrap();
    assert_eq!(
        manager
            .record_for_summary(&db, "owner", &opened.id)
            .unwrap()
            .summary,
        record.summary
    );
    assert!(manager
        .transcript("owner", &opened.id, "late", "late speech", false, true)
        .is_err());
}

#[tokio::test]
async fn native_live_streams_before_completion_and_replaces_pending_frames() {
    use tokio_tungstenite::tungstenite::Message;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let frame_payloads = Arc::new(Mutex::new(Vec::<String>::new()));
    let server_payloads = frame_payloads.clone();
    let audio_seen = Arc::new(AtomicU64::new(0));
    let server_audio = audio_seen.clone();
    let release = Arc::new(Notify::new());
    let server_release = release.clone();
    let server = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let setup: Value =
            serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(setup["type"], "session.update");
        socket
            .send(Message::Text(
                json!({"type":"session.updated"}).to_string().into(),
            ))
            .await
            .unwrap();
        let mut responses = 0;
        loop {
            tokio::select! {
                message = socket.next() => {
                    let Some(Ok(Message::Text(message))) = message else { break; };
                    let value: Value = serde_json::from_str(&message).unwrap();
                    match value["type"].as_str().unwrap_or_default() {
                        "conversation.item.create" => {
                            if let Some(image) = value.pointer("/item/content/0/image_url").and_then(Value::as_str) { server_payloads.lock().unwrap().push(image.into()); }
                        }
                        "input_audio_buffer.append" => {
                            server_audio.fetch_add(1, Ordering::SeqCst);
                            socket.send(Message::Text(json!({"type":"conversation.item.input_audio_transcription.delta","item_id":"speech","delta":"hello"}).to_string().into())).await.unwrap();
                        }
                        "response.create" => {
                            responses += 1;
                            socket.send(Message::Text(json!({"type":"response.output_text.delta","response_id":format!("r{responses}"),"delta":"Visible update"}).to_string().into())).await.unwrap();
                        }
                        _ => {}
                    }
                }
                _ = server_release.notified() => {
                    socket.send(Message::Text(json!({"type":"response.output_text.done","response_id":"r1","text":"Visible update"}).to_string().into())).await.unwrap();
                    socket.send(Message::Text(json!({"type":"response.done","response":{"status":"completed"}}).to_string().into())).await.unwrap();
                }
            }
        }
    });
    let socket = fixture_live_socket(format!("ws://{address}"))
        .await
        .unwrap();
    let manager = LiveSessionManager::default();
    let started = manager
        .start(
            "owner",
            LiveRoute::NativeSocket {
                config: NativeLiveConfig {
                    protocol: NativeLiveProtocol::OpenAiRealtime,
                    model: "fixture".into(),
                    api_key: "fixture".into(),
                    base_url: None,
                },
                socket: Box::new(socket),
            },
            LiveOptions {
                interval: Duration::from_secs(1),
                ..Default::default()
            },
        )
        .unwrap();
    until(|| manager.snapshot("owner", &started.id).unwrap().phase == LivePhase::Listening).await;
    assert!(manager.snapshot("other-device", &started.id).is_err());
    manager
        .frame("owner", &started.id, "image/png", &png(1))
        .unwrap();
    until(|| frame_payloads.lock().unwrap().len() == 1).await;
    manager.audio("owner", &started.id, vec![0; 4800]).unwrap();
    until(|| {
        manager
            .snapshot("owner", &started.id)
            .unwrap()
            .entries
            .iter()
            .any(|entry| entry.text == "hello" && !entry.complete)
    })
    .await;
    for value in 2..=4 {
        manager
            .frame("owner", &started.id, "image/png", &png(value))
            .unwrap();
    }
    assert_eq!(
        frame_payloads.lock().unwrap().len(),
        1,
        "No old-frame queue is drained during a response"
    );
    release.notify_one();
    until(|| frame_payloads.lock().unwrap().len() == 2).await;
    assert!(frame_payloads.lock().unwrap()[1].ends_with(&png(4)));
    let snapshot = manager.stop("owner", &started.id).await.unwrap();
    assert_eq!(snapshot.phase, LivePhase::Stopped);
    assert_eq!(snapshot.metrics.frames_replaced, 2);
    assert_eq!(snapshot.metrics.audio_ms, 100);
    assert!(manager
        .session("owner", &started.id)
        .unwrap()
        .frames
        .borrow()
        .is_none());
    assert!(manager.audio("owner", &started.id, vec![0; 2]).is_err());
    server.abort();
}

struct SlowObserver {
    requests: Arc<Mutex<Vec<CompletionRequest>>>,
    release: Arc<Notify>,
}

#[tokio::test]
async fn qwen_native_live_submits_audio_before_images_and_commits_each_observation() {
    use tokio_tungstenite::tungstenite::Message;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let server_seen = seen.clone();
    let server = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(tcp).await.unwrap();
        socket
            .send(Message::Text(
                json!({"type":"session.created"}).to_string().into(),
            ))
            .await
            .unwrap();
        let setup: Value =
            serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(setup["session"]["modalities"], json!(["text"]));
        assert!(setup["session"]["turn_detection"].is_null());
        socket
            .send(Message::Text(
                json!({"type":"session.updated"}).to_string().into(),
            ))
            .await
            .unwrap();
        while let Some(Ok(Message::Text(message))) = socket.next().await {
            let event: Value = serde_json::from_str(&message).unwrap();
            let kind = event["type"].as_str().unwrap_or_default();
            server_seen.lock().unwrap().push(kind.into());
            if kind == "input_audio_buffer.commit" {
                socket
                    .send(Message::Text(
                        json!({"type":"input_audio_buffer.committed","item_id":"q1"})
                            .to_string()
                            .into(),
                    ))
                    .await
                    .unwrap();
            }
            if kind == "response.create" {
                for event in [
                    json!({"type":"response.text.delta","response_id":"q1","delta":"发现会议结论"}),
                    json!({"type":"response.text.done","response_id":"q1","text":"发现会议结论"}),
                    json!({"type":"response.done","response":{"status":"completed"}}),
                ] {
                    socket
                        .send(Message::Text(event.to_string().into()))
                        .await
                        .unwrap();
                }
            }
        }
    });
    let socket = fixture_live_socket(format!("ws://{address}"))
        .await
        .unwrap();
    let manager = LiveSessionManager::default();
    let opened = manager
        .start(
            "phone",
            LiveRoute::NativeSocket {
                config: NativeLiveConfig {
                    protocol: NativeLiveProtocol::QwenRealtime,
                    model: "qwen".into(),
                    api_key: "fixture".into(),
                    base_url: None,
                },
                socket: Box::new(socket),
            },
            LiveOptions {
                interval: Duration::from_secs(1),
                ..Default::default()
            },
        )
        .unwrap();
    until(|| manager.input_state("phone", &opened.id).unwrap().1 == LivePhase::Listening).await;
    let mut jpeg = Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3]))
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .unwrap();
    manager
        .frame(
            "phone",
            &opened.id,
            "image/jpeg",
            &B64.encode(jpeg.into_inner()),
        )
        .unwrap();
    assert!(seen.lock().unwrap().is_empty());
    manager.audio("phone", &opened.id, vec![0; 3200]).unwrap();
    until(|| {
        manager
            .snapshot("phone", &opened.id)
            .unwrap()
            .entries
            .iter()
            .any(|entry| entry.text == "发现会议结论" && entry.complete)
    })
    .await;
    assert_eq!(
        &*seen.lock().unwrap(),
        &[
            "input_audio_buffer.append",
            "input_image_buffer.append",
            "input_audio_buffer.commit",
            "response.create"
        ]
    );
    manager.stop("phone", &opened.id).await.unwrap();
    server.abort();
}
fn persistent_chat_request() -> CompletionRequest {
    CompletionRequest {
        model: "gpt-6.3-astra".into(),
        provider_type: Some(crate::llm::ProviderType::OpenAi),
        reasoning_effort: Some(crate::llm::ReasoningEffort::Native("persistent".into())),
        tools: Some(vec![]),
        ..Default::default()
    }
}

#[async_trait]
impl LlmProvider for SlowObserver {
    fn name(&self) -> &str {
        "observer-fixture"
    }
    async fn list_models(&self) -> Result<Vec<String>, CoreError> {
        Ok(vec![])
    }
    async fn complete(&self, req: &CompletionRequest) -> Result<CompletionResponse, CoreError> {
        self.requests.lock().unwrap().push(req.clone());
        Ok(CompletionResponse {
            content: "Earlier decision".into(),
            finish_reason: FinishReason::Stop,
            usage: Default::default(),
            thinking: None,
            tool_calls: None,
            provider_replay: None,
        })
    }
    async fn health_check(&self) -> Result<(), CoreError> {
        Ok(())
    }
    async fn stream_events(
        &self,
        request: &CompletionRequest,
    ) -> Result<futures::stream::BoxStream<'_, ProviderStreamEvent>, CoreError> {
        let count = {
            let mut requests = self.requests.lock().unwrap();
            requests.push(request.clone());
            requests.len()
        };
        if request.model == "long-translation" {
            let deltas = long_translation();
            let last = deltas.len() - 1;
            return Ok(futures::stream::iter(deltas.into_iter().enumerate().map(
                move |(index, delta)| ProviderStreamEvent::Chunk {
                    chunk: Box::new(StreamChunk {
                        delta,
                        tool_call_delta: None,
                        finish_reason: (index == last).then_some(FinishReason::Stop),
                        usage: None,
                        thinking_delta: None,
                    }),
                },
            ))
            .boxed());
        }
        let release = self.release.clone();
        let wait = count == 1 || (request.model == "steering" && count == 2);
        Ok(futures::stream::once(async move {
            if wait {
                release.notified().await;
            }
            ProviderStreamEvent::Chunk {
                chunk: Box::new(StreamChunk {
                    delta: "Observed change".into(),
                    tool_call_delta: None,
                    finish_reason: Some(FinishReason::Stop),
                    usage: None,
                    thinking_delta: None,
                }),
            }
        })
        .boxed())
    }
}

fn long_translation() -> [String; 4] {
    // The first delta ends exactly on the limit. One mixed-language delta
    // then crosses two more rows, including a split just after an emoji.
    [
        "a".repeat(MAX_ENTRY_CHARS),
        "译🌐b".repeat(MAX_ENTRY_CHARS - 1),
        " final words".into(),
        String::new(),
    ]
}

#[tokio::test]
async fn long_incremental_translation_preserves_each_character_in_the_archive() {
    let db = crate::db::Database::open_memory().unwrap();
    let executor = crate::db_executor::DatabaseExecutor::new(db, 2).unwrap();
    let manager = LiveSessionManager::default();
    let opened = manager
        .start(
            "phone",
            LiveRoute::Incremental {
                provider: Arc::new(SlowObserver {
                    requests: Default::default(),
                    release: Default::default(),
                }),
                request: CompletionRequest {
                    model: "long-translation".into(),
                    ..Default::default()
                },
            },
            LiveOptions {
                meeting: Some(
                    serde_json::from_value(json!({"skill":"translate","language":"en"})).unwrap(),
                ),
                archive_db: Some(executor.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    manager
        .transcript("phone", &opened.id, "speech", "Translate", false, true)
        .unwrap();
    // The provider can seal the last utterance only when the microphone ends.
    // Stop immediately, before the next observation tick or any model output.
    let record = manager
        .stop_and_archive(&executor, "phone", &opened.id)
        .await
        .unwrap();
    let rows = &record.entries[1..];
    assert_eq!(rows.len(), 5);
    assert!(rows
        .iter()
        .all(|e| e.complete && e.role == "assistant" && e.text.chars().count() <= MAX_ENTRY_CHARS));
    assert_eq!(
        rows.iter().map(|e| e.text.as_str()).collect::<String>(),
        long_translation().concat()
    );
}

#[tokio::test]
async fn meeting_notes_replace_one_document_and_reject_a_stale_revision() {
    let manager = LiveSessionManager::default();
    let db = crate::db::Database::open_memory().unwrap();
    let observer = Arc::new(SlowObserver {
        requests: Default::default(),
        release: Default::default(),
    });
    let settings: MeetingSettings =
        serde_json::from_value(json!({"skill":"minutes","language":"en"})).unwrap();
    let live = manager
        .start(
            "owner",
            LiveRoute::Incremental {
                provider: observer.clone(),
                request: Default::default(),
            },
            LiveOptions {
                meeting: Some(settings.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    manager
        .transcript("owner", &live.id, "one", "Ship on Friday", false, true)
        .unwrap();
    observer.release.notify_one();
    let session = manager.session("owner", &live.id).unwrap();
    until(|| session.snapshot().meeting_result.is_some()).await;
    assert!(observer.requests.lock().unwrap()[0].messages[0]
        .text_content()
        .contains("REPLACES"));
    assert!(session.publish_result(&settings, "Updated notes"));
    manager
        .edit_meeting(&db, "owner", &live.id, settings.clone())
        .unwrap();
    assert!(!session.publish_result(&settings, "Obsolete draft"));
    let stopped = manager.stop("owner", &live.id).await.unwrap();
    assert_eq!(stopped.entries.len(), 1);
    assert_eq!(stopped.entries[0].text, "Ship on Friday");
    assert_eq!(json!(stopped)["meetingResult"]["text"], "Updated notes");
}

#[tokio::test]
async fn meeting_switches_to_translation_without_replaying_finalized_turns_or_waiting_for_minutes()
{
    let manager = LiveSessionManager::default();
    let db = crate::db::Database::open_memory().unwrap();
    let observer = Arc::new(SlowObserver {
        requests: Default::default(),
        release: Default::default(),
    });
    let opened = manager
        .start(
            "owner",
            LiveRoute::Incremental {
                provider: observer.clone(),
                request: persistent_chat_request(),
            },
            LiveOptions {
                meeting: Some(
                    serde_json::from_value(json!({"skill":"minutes","language":"en"})).unwrap(),
                ),
                ..Default::default()
            },
        )
        .unwrap();
    let submit = |id: &str, text: &str, complete| {
        manager.timed_transcript(
            "owner",
            &opened.id,
            LiveEntry {
                id: id.into(),
                text: text.into(),
                role: "user".into(),
                speaker_id: Some("1·1".into()),
                complete,
                at_ms: 3600,
            },
        )
    };
    submit("one", "First decision", true).unwrap();
    until(|| observer.requests.lock().unwrap().len() == 1).await;
    submit("one", "late interim", false).unwrap();
    submit("one", "First decision", true).unwrap();
    submit("two", "Consider", false).unwrap();
    let seen = Some((manager.snapshot("owner", &opened.id).unwrap().sequence, 0));
    assert!(manager
        .meeting_snapshot_since("owner", &opened.id, seen)
        .unwrap()
        .is_none());
    manager
        .edit_meeting(
            &db,
            "owner",
            &opened.id,
            serde_json::from_value(json!({"skill":"translate","language":"zh-CN"})).unwrap(),
        )
        .unwrap();
    // A speaker or skill edit changes only the notes revision.
    assert!(manager
        .meeting_snapshot_since("owner", &opened.id, seen)
        .unwrap()
        .is_some());
    submit("two", "Consider the deadline.", true).unwrap();
    observer.release.notify_one();
    until(|| observer.requests.lock().unwrap().len() == 2).await;
    let request = observer.requests.lock().unwrap()[1].clone();
    assert!(request.tools.is_none());
    assert!(request.reasoning_effort.is_none());
    assert!(request.messages[0].text_content().contains("zh-CN"));
    let speech = request.messages[1].text_content();
    assert!(speech.contains("[00:03] [1·1] Consider the deadline."));
    assert!(!speech.contains("First decision") && !speech.contains("Observed change"));
    let stopped = manager.stop("owner", &opened.id).await.unwrap();
    assert_eq!(stopped.entries[0].text, "First decision");
    assert!(submit("three", "late", true).is_err());
}

#[tokio::test]
async fn idle_capture_wakes_with_the_latest_frame_and_keeps_the_next_interval() {
    let (tx, mut rx) = watch::channel(None);
    let mut ticker = tokio::time::interval(Duration::from_secs(30));
    ticker.tick().await;
    for sequence in 1..=2 {
        tx.send_replace(Some(Frame {
            sequence,
            mime_type: "image/png".into(),
            data: png(sequence as u8),
        }));
    }
    tokio::time::timeout(
        Duration::from_secs(2),
        observation_tick(&mut ticker, &mut rx, true),
    )
    .await
    .expect("a first capture must not wait 30 seconds");
    assert_eq!(rx.borrow().as_ref().unwrap().sequence, 2);
    tx.send_replace(None);
    assert!(tokio::time::timeout(
        Duration::from_millis(20),
        observation_tick(&mut ticker, &mut rx, false),
    )
    .await
    .is_err());
}

#[tokio::test]
async fn slow_observer_consumes_latest_frame_and_speech_without_a_backlog() {
    let manager = LiveSessionManager::default();
    let db = crate::db::Database::open_memory().unwrap();
    let executor = crate::db_executor::DatabaseExecutor::new(db, 2).unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let release = Arc::new(Notify::new());
    let session = manager
        .start(
            "owner",
            LiveRoute::Incremental {
                provider: Arc::new(SlowObserver {
                    requests: requests.clone(),
                    release: release.clone(),
                }),
                request: CompletionRequest {
                    model: "steering".into(),
                    reasoning_effort: Some(crate::llm::ReasoningEffort::High),
                    ..persistent_chat_request()
                },
            },
            LiveOptions {
                archive_db: Some(executor),
                interval: Duration::from_secs(1),
                ..Default::default()
            },
        )
        .unwrap();
    manager
        .frame("owner", &session.id, "image/png", &png(1))
        .unwrap();
    until(|| requests.lock().unwrap().len() == 1).await;
    for number in 0..100 {
        manager
            .transcript(
                "owner",
                &session.id,
                "speech",
                &format!("speech {number}"),
                false,
                true,
            )
            .unwrap();
    }
    manager
        .frame("owner", &session.id, "image/png", &png(2))
        .unwrap();
    manager
        .frame("owner", &session.id, "image/png", &png(3))
        .unwrap();
    release.notify_one();
    until(|| requests.lock().unwrap().len() == 2).await;
    let request = requests.lock().unwrap()[1].clone();
    assert!(request.tools.is_none());
    assert_eq!(
        request.reasoning_effort,
        Some(crate::llm::ReasoningEffort::High)
    );
    assert!(request.messages[1].text_content().contains("speech 99"));
    assert!(request.messages[1].parts.iter().any(
        |part| matches!(part, crate::llm::ContentPart::Image { data, .. } if data == &png(3))
    ));
    // The second request is still blocked. Typing can supersede it without
    // another microphone, frame capture or full sampling interval.
    tokio::time::timeout(
        Duration::from_secs(5),
        manager.text(
            "owner",
            &session.id,
            "For reader@example.test. Which window changed?".into(),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    until(|| requests.lock().unwrap().len() == 3).await;
    let steered = requests.lock().unwrap()[2].clone();
    assert!(steered.tools.is_none());
    assert!(steered.messages[1].text_content().contains("speech 99"));
    assert!(!steered.messages[1].text_content().contains("example.test"));
    assert!(steered.messages[1]
        .text_content()
        .ends_with("Which window changed?"));
    assert!(steered.messages[1].has_images());
    let snapshot = manager.snapshot("owner", &session.id).unwrap();
    let typed = snapshot
        .entries
        .iter()
        .find(|e| e.id.starts_with("typed:"))
        .unwrap();
    assert!(!typed.text.contains("example.test"));
    assert!(typed.speaker_id.is_none());
    assert!(manager
        .transcript("owner", &session.id, &typed.id, "overwrite", false, true)
        .is_err());
    assert_eq!(
        manager.stop("owner", &session.id).await.unwrap().phase,
        LivePhase::Stopped
    );
    assert!(manager
        .text("owner", &session.id, "late".into())
        .await
        .is_err());
}

#[test]
fn legacy_subscription_voice_tasks_bind_the_full_chat_route() {
    use crate::{conversation::CreateConversationInput, db::Database};
    let db = Database::open_memory().unwrap();
    let save = |id: &str, provider: &str, model: &str, default: bool| {
        let input = serde_json::from_value(json!({
            "id": id, "name": id, "provider": provider, "apiKey": "",
            "model": model, "isDefault": default
        }))
        .unwrap();
        db.save_agent_config(&input).unwrap()
    };
    save("other", "open_ai", "other-model", true);
    for (provider, model) in [
        ("openai_codex", "codex-model"),
        ("github_copilot", "copilot-model"),
    ] {
        let profile = save(provider, provider, model, false);
        let chat = db
            .create_conversation(&CreateConversationInput {
                provider: provider.into(),
                model: model.into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        assert!(chat.agent_config_id.is_none());
        let (connection, selected) = db.live_delegation_route(&chat.id).unwrap();
        assert_eq!(connection, profile.id);
        assert_eq!(selected.model, model);
        db.conn()
            .execute(
                "UPDATE conversations SET model_selection_json=?2 WHERE id=?1",
                rusqlite::params![
                    chat.id,
                    json!({"model":model,"reasoningEffort":"high"}).to_string()
                ],
            )
            .unwrap();
        let (connection, selected) = db.live_delegation_route(&chat.id).unwrap();
        assert_eq!(connection, profile.id);
        assert_eq!(selected.reasoning_effort.as_deref(), Some("high"));
    }
}

#[test]
fn duplex_transcript_survives_disconnect_and_repeated_stop_in_the_bound_chat() {
    use crate::{conversation::CreateConversationInput, db::Database};
    use rusqlite::params;
    let db = Database::open_memory().unwrap();
    let input = CreateConversationInput {
        provider: "openai".into(),
        model: "test".into(),
        system_prompt: None,
        collection_context: None,
        project_id: None,
        persona_id: None,
    };
    let chat = db.create_conversation(&input).unwrap().id;
    let other = db.create_conversation(&input).unwrap().id;
    let entry = |id: &str, role: &str, text: &str, complete| LiveEntry {
        speaker_id: None,
        id: id.into(),
        role: role.into(),
        text: text.into(),
        complete,
        at_ms: 125,
    };
    let mut snapshot = LiveSnapshot {
        text_input: true,
        meeting_result: None,
        meeting: None,
        conversation_id: Some(chat.clone()),
        voice_conversation: true,
        id: "call-one".into(),
        mode: LiveMode::OpenAiRealtime,
        model: "test".into(),
        phase: LivePhase::Listening,
        sample_rate: 24000,
        started_at: chrono::Utc::now().to_rfc3339(),
        sequence: 1,
        entries: vec![
            entry("u1", "user", "Hello", true),
            entry("a1", "assistant", "He", false),
        ],
        metrics: Default::default(),
        pending_delegations: vec![],
        error: None,
    };
    db.save_duplex_transcript("phone", &snapshot).unwrap();
    let anchor = db
        .get_messages(&chat)
        .unwrap()
        .into_iter()
        .find(|row| row.role == crate::llm::Role::User)
        .unwrap();
    let launch = db.create_live_tool_turn(&anchor, "voice-1").unwrap();
    assert_eq!(launch.user_message_id, anchor.id);
    assert!(db.create_live_tool_turn(&anchor, "voice-1").unwrap().reused);
    snapshot.entries[1].text = "Hello back".into();
    snapshot.entries[1].complete = true;
    db.save_duplex_transcript("phone", &snapshot).unwrap();
    snapshot.entries.remove(0); // Earlier turns can fall out of the Live window.
    snapshot.entries.extend([
        entry("u2", "user", "Still here?", true),
        entry("a2", "assistant", "Yes", false), // Provider disconnected mid-reply.
        entry("n1", "notice", "Network disconnected", true),
    ]);
    snapshot.phase = LivePhase::Error;
    let mut record = LiveRecord {
        snapshot,
        summary: None,
    };
    db.save_live_record("phone", &record).unwrap();
    db.save_live_record("phone", &record).unwrap();
    let messages = db.get_messages(&chat).unwrap();
    assert_eq!(
        messages
            .iter()
            .map(|m| m.content.as_str())
            .collect::<Vec<_>>(),
        ["Hello", "Hello back", "Still here?", "Yes"]
    );
    assert_eq!(
        db.conversation_timeline_page(&chat, None, None, None, None)
            .unwrap()
            .messages
            .len(),
        4
    );
    assert!(db.get_messages(&other).unwrap().is_empty());
    assert!(db.list_live_records("desktop", None).unwrap().is_empty());
    db.conn()
        .execute(
            "UPDATE conversations SET parent_conversation_id=?1 WHERE id=?2",
            params![chat, other],
        )
        .unwrap();
    record.snapshot.conversation_id = Some(other.clone());
    record.snapshot.id = "call-two".into();
    assert!(db.save_live_record("phone", &record).is_err());
    record.snapshot.voice_conversation = false;
    assert!(db.save_live_record("desktop", &record).is_err());
    assert!(db.get_messages(&other).unwrap().is_empty());
}
