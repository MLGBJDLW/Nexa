use super::*;

#[tokio::test]
async fn dashscope_tts_waits_for_ack_collects_binary_and_requires_finish() {
    for (model, voice, outcome) in [
        ("qwen-audio-4-tts", "longanhuan_v4", "task-finished"),
        (
            "qwen-audio-3.0-tts-flash",
            "longanhuan_v3.6",
            "task-finished",
        ),
        (
            "qwen-audio-3.1-tts-flash",
            "longanhuan_v3.1",
            "task-finished",
        ),
        (
            "qwen-audio-3.1-tts-plus",
            "longanlingxin_v3.1",
            "task-finished",
        ),
        ("qwen-audio-3.1-tts-flash", "Emily_v3.1", "task-failed"),
        ("qwen-audio-3.1-tts-flash", "Andy_v3.1", "close"),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let input = if model == "qwen-audio-4-tts" {
            format!("{}🌍后续文本", "语".repeat(19_999))
        } else {
            "你好、こんにちは 🌍".repeat(100)
        };
        let expected = input.clone();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_hdr_async(
                stream,
                |request: &tokio_tungstenite::tungstenite::handshake::server::Request, response| {
                    assert_eq!(request.headers()["authorization"], "Bearer test");
                    assert_eq!(request.uri().path(), "/api-ws/v1/inference");
                    Ok(response)
                },
            )
            .await
            .unwrap();
            let run: Value =
                serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap())
                    .unwrap();
            assert_eq!(run["header"]["action"], "run-task");
            assert_eq!(run["header"]["streaming"], "duplex");
            assert_eq!(run["payload"]["function"], "SpeechSynthesizer");
            assert_eq!(run["payload"]["task"], "tts");
            assert_eq!(run["payload"]["model"], model);
            assert_eq!(run["payload"]["parameters"]["voice"], voice);
            assert_eq!(run["payload"]["parameters"]["sample_rate"], 24000);
            assert_eq!(run["payload"]["parameters"]["format"], "mp3");
            assert_eq!(run["payload"]["parameters"]["rate"], 1.25);
            let id = run["header"]["task_id"].as_str().unwrap();
            socket
                .send(Message::Text(
                    json!({"header":{"event":"task-started","task_id":id}})
                        .to_string()
                        .into(),
                ))
                .await
                .unwrap();
            let mut text = String::new();
            let mut sizes = Vec::new();
            loop {
                let event: Value =
                    serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap())
                        .unwrap();
                assert_eq!(event["header"]["task_id"], id);
                if event["header"]["action"] == "finish-task" {
                    break;
                }
                assert_eq!(event["header"]["action"], "continue-task");
                let chunk = event["payload"]["input"]["text"].as_str().unwrap();
                sizes.push(chunk.chars().count());
                text.push_str(chunk);
            }
            assert_eq!(text, expected);
            if model == "qwen-audio-4-tts" {
                assert_eq!(sizes, [20_000, 4]);
            }
            socket
                .send(Message::Binary(b"ID3".to_vec().into()))
                .await
                .unwrap();
            if outcome != "close" {
                socket.send(Message::Text(json!({"header":{"event":outcome,"task_id":id,"error_message":"voice unavailable"}}).to_string().into())).await.unwrap();
            } else {
                socket.close(None).await.unwrap();
            }
        });
        let config = TextToSpeechConfig {
            provider: "qwen".into(),
            api_style: "dashscope_speech".into(),
            api_key: "test".into(),
            model: model.into(),
            voice: voice.into(),
            speed: 1.25,
            base_url: Some(format!("http://{address}/api/v1/services/audio/tts")),
            output_format: "mp3".into(),
            ..Default::default()
        };
        let result = tokio::time::timeout(
            Duration::from_secs(5),
            synthesize_speech_audio(&config, &input, None, None, None),
        )
        .await
        .unwrap();
        match outcome {
            "task-finished" => assert_eq!(result.unwrap().bytes, b"ID3"),
            "task-failed" => assert!(result
                .unwrap_err()
                .to_string()
                .contains("voice unavailable")),
            _ => assert!(result
                .unwrap_err()
                .to_string()
                .contains("before task-finished")),
        }
        server.await.unwrap();
    }
}

#[test]
fn dashscope_audio_generation_has_no_voice_and_enforces_model_limits() {
    let config = TextToSpeechConfig { api_style:"dashscope_audio_generation".into(), model:"qwen-audio-3.1-tts-next".into(), api_key:"test".into(), base_url:Some("https://workspace.cn-beijing.maas.aliyuncs.com/api/v1/services/audio/tts/SpeechSynthesizer".into()), voice:String::new(), output_format:"wav".into(), ..Default::default() };
    assert!(config.is_configured());
    let body =
        dashscope_audio_generation_body(&config, "A calm voice says: 你好。", &config.model, 1.0)
            .unwrap();
    assert_eq!(body["input"]["text_prompt"], "A calm voice says: 你好。");
    assert!(body["input"].get("voice").is_none());
    assert!(
        dashscope_audio_generation_body(&config, &"中".repeat(3001), &config.model, 1.0).is_err()
    );
    assert!(dashscope_audio_generation_body(
        &TextToSpeechConfig {
            output_format: "opus".into(),
            ..config.clone()
        },
        "test",
        &config.model,
        1.0
    )
    .is_err());
    assert!(!TextToSpeechConfig {
        base_url: None,
        ..config
    }
    .is_configured());
}
