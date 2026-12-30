//! Local protocol tests. No paid model, capture device or outside network.
use super::*;
use async_trait::async_trait;
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::{
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_tungstenite::{accept_async, tungstenite::Message, WebSocketStream};

type Peer = WebSocketStream<TcpStream>;

struct Screen;

#[async_trait]
impl LiveToolBridge for Screen {
    fn fast_control(&self) -> bool {
        true
    }
    fn definitions(&self) -> Vec<crate::llm::ToolDefinition> {
        vec![fast_control::definition()]
    }
    async fn execute(&self, _: &str, _: &str, _: Value) -> Result<String, String> {
        unreachable!()
    }
    async fn execute_for_speech(
        &self,
        _: &str,
        name: &str,
        args: Value,
        speech: Option<(String, String)>,
    ) -> Result<String, String> {
        assert_eq!(name, "computer_use");
        assert_eq!(speech.unwrap().1, "Inspect the visible window");
        assert_eq!(args["frame"], 9);
        assert_eq!(args["action"], "look");
        Ok(control_session::INSPECTED.into())
    }
    async fn next_control_view(&self) -> Option<control_session::View> {
        Some(control_session::View {
            number: 10,
            jpeg: image_data(10),
            changed: true,
        })
    }
    fn control_view_metadata(&self, n: u64) -> Option<Value> {
        Some(
            json!({"frame":n,"backend":"desktop_gdi","sameReceiver":true,"inputEpochMatched":true,"baselineFrame":9}),
        )
    }
}

fn image_data(value: u8) -> String {
    let mut data = Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 8, image::Rgb([value * 16, 1, 2]))
        .write_to(&mut data, image::ImageFormat::Jpeg)
        .unwrap();
    B64.encode(data.into_inner())
}

async fn packet(peer: &mut Peer) -> Value {
    let message = timeout(Duration::from_secs(4), peer.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    serde_json::from_str(message.to_text().unwrap()).unwrap()
}
async fn send(peer: &mut Peer, packet: Value) {
    peer.send(Message::text(packet.to_string())).await.unwrap()
}

async fn fixture(fast: bool) -> (LiveSessionManager, String, Peer) {
    protocol_fixture(fast, NativeLiveProtocol::OpenAiRealtime).await
}

async fn protocol_fixture(
    fast: bool,
    protocol: NativeLiveProtocol,
) -> (LiveSessionManager, String, Peer) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (client, server) = tokio::join!(
        tests::fixture_live_socket(format!("ws://{address}")),
        async {
            let (stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            accept_async(stream).await.unwrap()
        }
    );
    let route = LiveRoute::NativeSocket {
        config: NativeLiveConfig {
            protocol,
            model: if protocol == NativeLiveProtocol::GeminiLive {
                "gemini-3.8-live".into()
            } else if protocol == NativeLiveProtocol::QwenRealtime {
                protocol.default_model().into()
            } else {
                "gpt-realtime-2.1-mini".into()
            },
            api_key: "fixture".into(),
            base_url: None,
        },
        socket: Box::new(client.unwrap()),
    };
    let options = if fast {
        fast_control::options(Arc::new(Screen))
    } else {
        LiveOptions {
            interval: Duration::from_secs(1),
            ..Default::default()
        }
    };
    let manager = LiveSessionManager::default();
    let session = manager.start("fixture", route, options).unwrap();
    let mut peer = server;
    if protocol == NativeLiveProtocol::GeminiLive {
        assert!(packet(&mut peer).await["setup"].is_object());
        send(&mut peer, json!({"setupComplete":{}})).await;
    } else {
        if protocol == NativeLiveProtocol::QwenRealtime {
            send(&mut peer, json!({"type":"session.created"})).await;
        }
        assert_eq!(packet(&mut peer).await["type"], "session.update");
        send(&mut peer, json!({"type":"session.updated"})).await;
    }
    timeout(Duration::from_secs(2), async {
        while manager.input_state("fixture", &session.id).unwrap().1 != LivePhase::Listening {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    (manager, session.id, peer)
}

#[tokio::test]
async fn live_media_prefetch_overlaps_generation_without_an_extra_response() {
    use NativeLiveProtocol::*;
    for protocol in [OpenAiRealtime, GeminiLive] {
        let (manager, id, mut peer) = protocol_fixture(false, protocol).await;
        let gemini = protocol == GeminiLive;
        let images = [image_data(1), image_data(2), image_data(3)];
        let response = |v: &Value| {
            if gemini {
                v["clientContent"]["turnComplete"] == true
            } else {
                v["type"] == "response.create"
            }
        };
        let has_image = |v: &Value, img: &str| {
            if gemini {
                v["realtimeInput"]["video"]["data"] == img
            } else {
                v["item"]["content"][0]["image_url"]
                    .as_str()
                    .is_some_and(|u| u.ends_with(img))
            }
        };
        manager
            .frame("fixture", &id, "image/jpeg", &images[0])
            .unwrap();
        assert!(has_image(&packet(&mut peer).await, &images[0]));
        assert!(response(&packet(&mut peer).await));
        for image in &images[1..] {
            manager.frame("fixture", &id, "image/jpeg", image).unwrap();
        }
        // No server completion has arrived. The next picture must already
        // be on the wire, but another response must not be requested.
        assert!(has_image(&packet(&mut peer).await, &images[2]));
        if !gemini {
            assert_eq!(packet(&mut peer).await["type"], "conversation.item.delete");
        }
        assert!(timeout(Duration::from_millis(80), peer.next())
            .await
            .is_err());
        send(
            &mut peer,
            if gemini {
                json!({"serverContent":{"turnComplete":true}})
            } else {
                json!({"type":"response.done","response":{"id":"r","status":"completed"}})
            },
        )
        .await;
        assert!(response(&packet(&mut peer).await));
        let metrics = manager.stop("fixture", &id).await.unwrap().metrics;
        assert_eq!(metrics.frames_submitted, 2);
        assert_eq!(metrics.frames_replaced, 1);
        assert_eq!(metrics.transport.prefetched_frames, 1);
        assert_eq!(metrics.transport.prefetched_responses, 1);
    }
    assert!(media::can_prefetch(QwenRealtime, false, false));
    assert!(!media::can_prefetch(QwenRealtime, true, false));
    assert!(!media::can_prefetch(QwenRealtime, false, true));
    assert!(!media::can_prefetch(QwenAudioLive, false, false));
    assert!(!media::can_prefetch(OpenAiRealtime, true, false));
    assert!(!media::can_prefetch(GeminiLive, false, true));
}

#[tokio::test]
async fn live_media_omni_stages_one_image_after_real_audio_and_waits_for_both_edges() {
    let (manager, id, mut peer) = protocol_fixture(false, NativeLiveProtocol::QwenRealtime).await;
    let ack = |id: &str| json!({"type":"input_audio_buffer.committed","item_id":id});
    let first = image_data(1);
    let second = image_data(2);
    manager.frame("fixture", &id, "image/jpeg", &first).unwrap();
    manager
        .audio("fixture", &id, speech_gate::voice(16000, 120))
        .unwrap();
    assert_eq!(packet(&mut peer).await["type"], "input_audio_buffer.append");
    assert_eq!(packet(&mut peer).await["image"], first);
    assert_eq!(packet(&mut peer).await["type"], "input_audio_buffer.commit");
    send(&mut peer, ack("one")).await;
    assert_eq!(packet(&mut peer).await["type"], "response.create");
    manager
        .frame("fixture", &id, "image/jpeg", &second)
        .unwrap();
    assert!(timeout(Duration::from_millis(1100), peer.next())
        .await
        .is_err());
    manager
        .audio("fixture", &id, speech_gate::voice(16000, 120))
        .unwrap();
    assert_eq!(packet(&mut peer).await["type"], "input_audio_buffer.append");
    assert_eq!(packet(&mut peer).await["image"], second);
    manager
        .frame("fixture", &id, "image/jpeg", &image_data(3))
        .unwrap();
    assert!(timeout(Duration::from_millis(1100), peer.next())
        .await
        .is_err());
    send(
        &mut peer,
        json!({"type":"response.done","response":{"id":"r1","status":"completed"}}),
    )
    .await;
    assert_eq!(packet(&mut peer).await["type"], "input_audio_buffer.commit");
    send(&mut peer, ack("one")).await;
    assert!(timeout(Duration::from_millis(80), peer.next())
        .await
        .is_err());
    send(&mut peer, ack("two")).await;
    assert_eq!(packet(&mut peer).await["type"], "response.create");
    let t = manager
        .stop("fixture", &id)
        .await
        .unwrap()
        .metrics
        .transport;
    assert_eq!(
        (t.audio_commits, t.response_requests, t.unexpected_commits),
        (2, 2, 1)
    );
    assert_eq!((t.prefetched_frames, t.prefetched_responses), (1, 1));
}

#[tokio::test]
async fn live_media_timestamp_prevents_a_late_capture_from_replacing_the_newest() {
    let (manager, id, mut peer) = fixture(true).await;
    let now = Instant::now();
    let captured = now - Duration::from_millis(150);
    manager
        .captured_desktop_frame("fixture", &id, 1, &image_data(1), captured)
        .unwrap();
    for at in [
        now - Duration::from_secs(8),
        now - Duration::from_millis(180),
        now + Duration::from_secs(10),
    ] {
        assert!(manager
            .captured_desktop_frame("fixture", &id, 2, &image_data(2), at)
            .is_err());
    }
    let image = packet(&mut peer).await;
    assert!(image["item"]["content"][1]["text"]
        .as_str()
        .unwrap()
        .starts_with("FRAME 1 "));
    let session = manager.session("fixture", &id).unwrap();
    let latest = session.frames.borrow().as_ref().unwrap().stamp();
    assert_eq!(latest.captured, Some(captured));
    let metrics = manager.stop("fixture", &id).await.unwrap().metrics;
    assert_eq!(metrics.frames_received, 1);
    assert_eq!(metrics.transport.stale_frames, 3);
    assert!(metrics.transport.last_capture_to_ingress_ms.unwrap() >= 150);
}

#[tokio::test]
async fn live_media_coalesces_a_burst_but_not_audio_or_confirmed_readback() {
    let (manager, id, mut peer) = fixture(true).await;
    let images = (0..=10).map(image_data).collect::<Vec<_>>();
    manager
        .desktop_frame("fixture", &id, 1, &images[1])
        .unwrap();
    let first = packet(&mut peer).await;
    assert!(first["item"]["content"][1]["text"]
        .as_str()
        .unwrap()
        .starts_with("FRAME 1 "));
    for n in 2..=9 {
        manager
            .captured_desktop_frame("fixture", &id, n, &images[n as usize], Instant::now())
            .unwrap();
    }
    manager
        .desktop_frame("fixture", &id, 9, &images[9])
        .unwrap();
    manager
        .desktop_frame("fixture", &id, 6, &images[6])
        .unwrap();
    manager
        .audio("fixture", &id, speech_gate::voice(24000, 90))
        .unwrap();
    assert_eq!(packet(&mut peer).await["type"], "input_audio_buffer.append");
    let latest = packet(&mut peer).await;
    assert!(latest["item"]["content"][1]["text"]
        .as_str()
        .unwrap()
        .starts_with("FRAME 9 "));
    assert_eq!(packet(&mut peer).await["type"], "conversation.item.delete");
    manager
        .text("fixture", &id, "Inspect the visible window".into())
        .await
        .unwrap();
    assert_eq!(packet(&mut peer).await["type"], "input_audio_buffer.clear");
    assert_eq!(packet(&mut peer).await["type"], "conversation.item.create");
    assert_eq!(packet(&mut peer).await["type"], "response.create");
    send(
        &mut peer,
        json!({"type":"response.created","response":{"id":"original"}}),
    )
    .await;
    let action = json!({"action":"look","frame":9,"view":"desktop","more":false});
    send(&mut peer,json!({"type":"response.done","response":{"id":"original","status":"completed",
        "output":[{"type":"function_call","call_id":"read","name":"computer_use","arguments":action.to_string()}]}})).await;
    let result = packet(&mut peer).await;
    assert!(result["item"]["content"][1]["text"]
        .as_str()
        .unwrap()
        .starts_with("FRAME 10 "));
    assert_eq!(packet(&mut peer).await["type"], "conversation.item.delete");
    let output: Value =
        serde_json::from_str(packet(&mut peer).await["item"]["output"].as_str().unwrap()).unwrap();
    let receipt: Value = serde_json::from_str(output["result"].as_str().unwrap()).unwrap();
    let timing = &receipt["observation"]["turnTiming"];
    assert!(timing["turnAgeMs"].is_u64() && timing["sourceFrameSentAgoMs"].is_u64());
    assert!(timing["sourceFrameCaptureNtpMs"]
        .as_u64()
        .is_some_and(|n| n > 2_208_988_800_000));
    assert!(
        timing["sourceFrameCaptureAgeMs"].as_u64().unwrap()
            >= timing["sourceFrameSentAgoMs"].as_u64().unwrap()
    );
    assert!(timing["lastResponseAckMs"].is_u64());
    assert_eq!(receipt["nextFrame"], 10);
    assert!(!timing.to_string().contains("Inspect"));
    let stats = manager.stop("fixture", &id).await.unwrap().metrics;
    assert_eq!(stats.frames_submitted, 3);
    assert_eq!(stats.frames_replaced, 7);
    assert_eq!(stats.transport.duplicate_frames, 1);
    assert_eq!(stats.transport.stale_frames, 1);
    assert!(stats.transport.last_frame_write_ms.is_some());
}

#[tokio::test]
async fn live_media_full_channel_cannot_delay_local_control_revocation() {
    let (manager, id, _peer) = fixture(true).await;
    let session = manager.session("fixture", &id).unwrap();
    let (abort, _registration) = futures::future::AbortHandle::new_pair();
    session.control_revocation.arm(abort.clone());
    // Do not yield on this current-thread runtime. Fill the media channel,
    // then speak during a host job. Revocation must happen synchronously.
    for _ in 0..8 {
        manager.audio("fixture", &id, vec![0; 960]).unwrap();
    }
    assert!(!abort.is_aborted());
    // The same detector runs on the capture thread even when the queue is
    // already full. A quiet harmonic hum must not spend the abort handle.
    assert!(manager
        .audio("fixture", &id, speech_gate::motor(24_000, 325, 165.))
        .is_err());
    assert!(!abort.is_aborted());
    assert!(manager
        .audio("fixture", &id, speech_gate::voice(24_000, 80))
        .is_err());
    assert!(abort.is_aborted());
    assert_eq!(
        manager
            .snapshot("fixture", &id)
            .unwrap()
            .metrics
            .transport
            .controls_revoked,
        1
    );
    manager.stop("fixture", &id).await.unwrap();
}

#[test]
fn live_media_old_records_have_no_fabricated_timings() {
    let old = json!({"framesReceived":1,"framesSubmitted":1,"framesReplaced":0,
        "audioMs":0,"lastResponseMs":null,"omittedEntries":0});
    let metrics: LiveMetrics = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(serde_json::to_value(metrics).unwrap(), old);
    let stale = Frame {
        captured: None,
        received: Instant::now() - Duration::from_secs(7),
        sequence: 1,
        desktop_number: Some(1),
        mime_type: "image/jpeg".into(),
        data: "opaque".into(),
    };
    assert!(stale.too_old_for_control());
}

/// Measures the host delay after a simulated slow model has finished. The
/// provider delay is excluded. Each cycle overlaps four captures and one PCM
/// packet, and must release only the newest frame, on a real loopback socket.
/// Uses only the pre-upgrade manager API so this probe is portable.
#[tokio::test]
#[ignore = "Local WebSocket timing series, no external service or device"]
async fn live_media_loopback_series() {
    let (manager, id, mut peer) = fixture(false).await;
    let mut times = Vec::new();
    let images = (0..=4).map(image_data).collect::<Vec<_>>();
    manager
        .frame("fixture", &id, "image/jpeg", &images[0])
        .unwrap();
    assert_eq!(packet(&mut peer).await["type"], "conversation.item.create");
    assert_eq!(packet(&mut peer).await["type"], "response.create");
    for round in 0..8 {
        for image in &images[1..] {
            manager.frame("fixture", &id, "image/jpeg", image).unwrap();
        }
        manager.audio("fixture", &id, vec![0; 4800]).unwrap();
        assert_eq!(packet(&mut peer).await["type"], "input_audio_buffer.append");
        // Complete partway through the next observation period.
        tokio::time::sleep(Duration::from_millis(1200)).await;
        let at = Instant::now();
        send(&mut peer,json!({"type":"response.done","response":{"id":format!("r{round}"),"status":"completed"}})).await;
        let image = packet(&mut peer).await;
        times.push(at.elapsed().as_micros() as u64);
        assert!(image["item"]["content"][0]["image_url"]
            .as_str()
            .unwrap()
            .ends_with(&images[4]));
        assert_eq!(packet(&mut peer).await["type"], "conversation.item.delete");
        assert_eq!(packet(&mut peer).await["type"], "response.create");
    }
    let metrics = manager.stop("fixture", &id).await.unwrap().metrics;
    assert_eq!(metrics.frames_replaced, 24);
    assert_eq!(metrics.frames_submitted, 9);
    assert_eq!(metrics.audio_ms, 800);
    times.sort_unstable();
    eprintln!(
        "LIVE_MEDIA_SERIES {}",
        json!({"samples":times.len(),"unit":"us","p50":times[3],
        "p90":times[7],"durations":times,"submitted":metrics.frames_submitted,
        "replaced":metrics.frames_replaced,"pcmMs":metrics.audio_ms})
    );
}
