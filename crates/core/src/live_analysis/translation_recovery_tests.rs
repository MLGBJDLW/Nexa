use super::*;
use crate::live_analysis::{tests::fixture_live_socket, LiveRoute, LiveSessionManager};
use tokio::{net::TcpListener, time::timeout};
use tokio_tungstenite::{accept_async, WebSocketStream};
use NativeLiveProtocol::{GeminiLive, OpenAiRealtime};

type Peer = WebSocketStream<tokio::net::TcpStream>;

async fn fixture(
    protocol: NativeLiveProtocol,
    retry: bool,
) -> (LiveSessionManager, String, Peer, Peer) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let pair = || async {
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (client, server) = tokio::join!(fixture_live_socket(url), async {
            accept_async(listener.accept().await.unwrap().0).await
        });
        (Box::new(client.unwrap()), server.unwrap())
    };
    let (socket, first) = pair().await;
    let (replacement, second) = pair().await;
    let manager = LiveSessionManager::default();
    let config = NativeLiveConfig {
        protocol,
        model: if protocol == GeminiLive {
            "gemini-4-live-translate"
        } else {
            "gpt-realtime-translate"
        }
        .into(),
        api_key: "fixture-credential".into(),
        base_url: None,
    };
    let snapshot = manager
        .start(
            "phone",
            LiveRoute::ResumableSocket {
                config,
                socket,
                replacement,
            },
            LiveOptions {
                reconnect_translation: retry,
                meeting: Some(
                    serde_json::from_value(json!({"skill":"translate","language":"zh-CN"}))
                        .unwrap(),
                ),
                ..Default::default()
            },
        )
        .unwrap();
    (manager, snapshot.id, first, second)
}

async fn send(peer: &mut Peer, event: Value) {
    peer.send(Message::Text(event.to_string().into()))
        .await
        .unwrap();
}

async fn packet(peer: &mut Peer) -> Value {
    let message = peer.next().await.unwrap().unwrap();
    serde_json::from_str(message.to_text().unwrap()).unwrap()
}

async fn ready(peer: &mut Peer, protocol: NativeLiveProtocol) -> Value {
    if protocol == OpenAiRealtime {
        send(peer, json!({"type":"session.created","session":{"type":"translation","model":"gpt-realtime-translate"}})).await;
    }
    let setup = packet(peer).await;
    if protocol == OpenAiRealtime {
        send(
            peer,
            json!({"type":"session.updated","session":setup["session"]}),
        )
        .await;
    } else {
        send(peer, json!({"setupComplete":{}})).await;
    }
    setup
}

async fn phase(manager: &LiveSessionManager, id: &str, expected: LivePhase) {
    timeout(Duration::from_secs(2), async {
        while manager.input_state("phone", id).unwrap().1 != expected {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

async fn captions(peer: &mut Peer, protocol: NativeLiveProtocol, user: &str, translated: &str) {
    if protocol == OpenAiRealtime {
        send(
            peer,
            json!({"type":"session.input_transcript.delta","delta":user,"elapsed_ms":20}),
        )
        .await;
        send(
            peer,
            json!({"type":"session.output_transcript.delta","delta":translated,"elapsed_ms":40}),
        )
        .await;
    } else {
        send(peer, json!({"serverContent":{"inputTranscription":{"text":user},"outputTranscription":{"text":translated}}})).await;
    }
}

async fn recover(protocol: NativeLiveProtocol) {
    let (manager, id, mut first, mut second) = fixture(protocol, true).await;
    let setup = ready(&mut first, protocol).await;
    phase(&manager, &id, LivePhase::Listening).await;
    let audio_event = |pcm: &[u8]| {
        if protocol == GeminiLive {
            audio(protocol, pcm)
        } else {
            json!({"type":"session.input_audio_buffer.append","audio":B64.encode(pcm)})
        }
    };
    manager.audio("phone", &id, vec![1, 0]).unwrap();
    assert_eq!(packet(&mut first).await, audio_event(&[1, 0]));
    captions(&mut first, protocol, "before", "之前").await;
    drop(first); // unexpected TCP loss, with both captions still partial
    phase(&manager, &id, LivePhase::Connecting).await;
    let before = manager.snapshot("phone", &id).unwrap();
    assert_eq!(before.entries.len(), 2);
    assert!(before.entries.iter().all(|e| e.complete));
    assert!(manager.audio("phone", &id, vec![2, 0]).is_err());
    assert_eq!(ready(&mut second, protocol).await, setup);
    phase(&manager, &id, LivePhase::Listening).await;
    manager.audio("phone", &id, vec![3, 0]).unwrap();
    assert_eq!(packet(&mut second).await, audio_event(&[3, 0]));
    let (result, ()) = tokio::join!(manager.stop("phone", &id), async {
        let close = packet(&mut second).await;
        captions(&mut second, protocol, "after", "之后").await;
        if protocol == GeminiLive {
            assert_eq!(close, json!({"realtimeInput":{"audioStreamEnd":true}}));
            send(&mut second, json!({"serverContent":{"turnComplete":true}})).await;
        } else {
            assert_eq!(close, json!({"type":"session.close"}));
            send(&mut second, json!({"type":"session.closed"})).await;
        }
    });
    let stopped = result.unwrap();
    assert_eq!(stopped.id, id);
    assert_eq!(stopped.phase, LivePhase::Stopped);
    let transport = &stopped.metrics.transport;
    assert!(transport.setup_ms.is_some());
    assert_eq!(transport.reconnects, 1);
    assert!(transport.last_reconnect_ms.is_some());
    eprintln!(
        "live_translation_reconnect protocol={protocol:?} elapsed_ms={}",
        transport.last_reconnect_ms.unwrap()
    );
    assert_eq!(
        stopped
            .entries
            .iter()
            .map(|e| e.text.as_str())
            .collect::<Vec<_>>(),
        ["before", "之前", "after", "之后"]
    );
    assert!(stopped.entries.iter().all(|e| e.complete));
    assert_eq!(stopped.entries[0].id, before.entries[0].id);
    assert_ne!(stopped.entries[0].id, stopped.entries[2].id);
    assert!(stopped.entries[2].at_ms > stopped.entries[1].at_ms);
}

#[tokio::test]
async fn phone_openai_and_gemini_resume_the_meeting_without_replaying_pcm() {
    for protocol in [OpenAiRealtime, GeminiLive] {
        timeout(Duration::from_secs(5), recover(protocol))
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn silent_half_open_socket_is_detected_without_waiting_for_a_tcp_error() {
    let (manager, id, mut first, mut second) = fixture(GeminiLive, true).await;
    let setup = ready(&mut first, GeminiLive).await;
    phase(&manager, &id, LivePhase::Listening).await;
    // Keep the first TCP connection open but never read its control frames.
    // No application audio is needed to discover the missing Pong.
    tokio::time::pause();
    for _ in 0..20 {
        tokio::time::advance(Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
        if manager.input_state("phone", &id).unwrap().1 == LivePhase::Connecting {
            break;
        }
    }
    tokio::time::resume();
    assert_eq!(
        manager.input_state("phone", &id).unwrap().1,
        LivePhase::Connecting
    );
    drop(first);
    assert_eq!(
        timeout(Duration::from_secs(2), ready(&mut second, GeminiLive))
            .await
            .unwrap(),
        setup
    );
    phase(&manager, &id, LivePhase::Listening).await;
    let ended = manager.stop("phone", &id).await.unwrap();
    assert_eq!(ended.phase, LivePhase::Stopped);
    assert_eq!(ended.metrics.audio_ms, 0);
}

#[tokio::test]
async fn stop_interrupts_translation_backoff_and_an_unacknowledged_setup() {
    for wait_for_setup in [false, true] {
        let (manager, id, mut first, mut second) = fixture(GeminiLive, true).await;
        let setup = ready(&mut first, GeminiLive).await;
        phase(&manager, &id, LivePhase::Listening).await;
        drop(first);
        phase(&manager, &id, LivePhase::Connecting).await;
        if wait_for_setup {
            assert_eq!(
                timeout(Duration::from_secs(2), packet(&mut second))
                    .await
                    .unwrap(),
                setup
            );
        }
        let stopped = timeout(Duration::from_millis(400), manager.stop("phone", &id))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stopped.phase, LivePhase::Stopped);
    }
}

#[tokio::test]
async fn authentication_errors_are_terminal_even_if_the_message_looks_transient() {
    for protocol in [OpenAiRealtime, GeminiLive] {
        let (manager, id, mut first, _unused) = fixture(protocol, true).await;
        if protocol == GeminiLive {
            packet(&mut first).await;
        }
        send(&mut first, json!({"type":"error","error":{"code":"invalid_api_key","message":"Live provider disconnected fixture-credential"}})).await;
        phase(&manager, &id, LivePhase::Error).await;
        let message = manager.snapshot("phone", &id).unwrap().error.unwrap();
        assert!(!message.contains("fixture-credential"));
    }
}

#[tokio::test]
async fn desktop_translation_still_ends_on_unexpected_disconnect() {
    let (manager, id, mut first, _unused) = fixture(OpenAiRealtime, false).await;
    ready(&mut first, OpenAiRealtime).await;
    phase(&manager, &id, LivePhase::Listening).await;
    drop(first);
    phase(&manager, &id, LivePhase::Error).await;
}
