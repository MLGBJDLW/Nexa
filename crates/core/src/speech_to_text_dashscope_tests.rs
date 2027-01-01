use super::*;
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;

#[tokio::test]
async fn qwen_audio_http_transcribes_async_and_ingestion_workers() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for expected in [
            "qwen-audio-3.1-asr-flash",
            QWEN_AUDIO_4_FILE_ASR,
            QWEN_AUDIO_UNDERSTANDING,
        ]
        .into_iter()
        .flat_map(|model| [model; 2])
        {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            let mut buffer = [0; 4096];
            loop {
                let n = socket.read(&mut buffer).await.unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&buffer[..n]);
                let Some(end) = bytes.windows(4).position(|b| b == b"\r\n\r\n") else {
                    continue;
                };
                let headers = String::from_utf8_lossy(&bytes[..end]);
                let length: usize = headers
                    .lines()
                    .find_map(|line| {
                        line.to_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse().unwrap())
                    })
                    .unwrap();
                if bytes.len() < end + 4 + length {
                    continue;
                }
                assert!(headers.starts_with("POST /generation "));
                let body: Value =
                    serde_json::from_slice(&bytes[end + 4..end + 4 + length]).unwrap();
                assert_eq!(body["model"], expected);
                let content = &body["input"]["messages"][0]["content"];
                let is_understanding = expected == QWEN_AUDIO_UNDERSTANDING;
                let output = if is_understanding {
                    assert_eq!(content.as_array().unwrap().len(), 2);
                    assert_eq!(content[0]["type"], "text");
                    assert!(content[0]["text"].as_str().unwrap().contains("zh, en"));
                    assert_eq!(content[1]["input_audio"]["format"], "wav");
                    assert!(body.get("parameters").is_none());
                    json!({"output":{"choices":[{"finish_reason":"stop","message":{"content":[{"text":"第一句。"},{"text":"Hello.第二句。"}]}}]}})
                } else {
                    assert_eq!(body["parameters"]["format"], "wav");
                    assert_eq!(body["parameters"]["language_hints"], json!(["zh", "en"]));
                    if expected == QWEN_AUDIO_4_FILE_ASR {
                        assert!(headers.to_lowercase().contains("x-dashscope-sse: disable"));
                        assert!(body["parameters"].get("diarization_enabled").is_none());
                        json!({"text":"第一句。Hello.第二句。", "sentence":{"text":"第二句。","sentence_end":true}})
                    } else {
                        assert!(!headers.to_lowercase().contains("x-dashscope-sse: disable"));
                        json!({"output":{"text":"第一句。Hello.第二句。", "sentence":{"text":"第二句。"}}})
                    }
                };
                let output = output.to_string();
                assert!(
                    content[usize::from(is_understanding)]["input_audio"]["data"]
                        .as_str()
                        .unwrap()
                        .starts_with("data:audio/wav;base64,")
                );
                assert!(body.get("asr_options").is_none());
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", output.len(), output).as_bytes()).await.unwrap();
                break;
            }
        }
    });
    for model in [
        "qwen-audio-3.1-asr-flash",
        QWEN_AUDIO_4_FILE_ASR,
        QWEN_AUDIO_UNDERSTANDING,
    ] {
        let config = SpeechToTextConfig {
            provider: "alibaba_model_studio".into(),
            api_style: "dashscope_audio_asr".into(),
            model: model.into(),
            api_key: "test".into(),
            base_url: Some(format!("http://{address}/generation")),
            language: Some("zh,en".into()),
            ..Default::default()
        };
        assert_eq!(
            transcribe_cloud_wav(b"RIFF".to_vec(), &config)
                .await
                .unwrap(),
            "第一句。Hello.第二句。"
        );
        if model == QWEN_AUDIO_UNDERSTANDING {
            let incomplete = json!({"output":{"choices":[{"finish_reason":"length","message":{"content":[{"text":"partial"}]}}]}}).to_string();
            assert!(parse_dashscope_transcript(&incomplete, &config).is_err());
        }
        if model == QWEN_AUDIO_4_FILE_ASR {
            assert!(
                parse_dashscope_transcript(r#"{"sentence":{"text":"partial"}}"#, &config).is_err()
            );
            assert!(
                parse_dashscope_transcript(r#"{"output":{"text":"wrong wrapper"}}"#, &config)
                    .is_err()
            );
        }
        let blocking = tokio::task::spawn_blocking(move || {
            transcribe_cloud_wav_blocking(b"RIFF".to_vec(), &config)
        });
        assert_eq!(blocking.await.unwrap().unwrap(), "第一句。Hello.第二句。");
    }
    server.await.unwrap();
}

#[test]
fn qwen_audio_four_recording_scope_is_distinct_from_streaming() {
    const PATH: &str = "/api/v1/services/aigc/multimodal-generation/generation";
    for region in ["cn-beijing", "ap-southeast-1", "eu-central-1"] {
        let config = SpeechToTextConfig {
            provider: "alibaba_model_studio".into(),
            api_style: "dashscope_audio_asr".into(),
            model: QWEN_AUDIO_4_FILE_ASR.into(),
            api_key: "fixture".into(),
            base_url: Some(format!("https://work.{region}.maas.aliyuncs.com{PATH}")),
            ..Default::default()
        };
        assert!(config.is_configured());
        assert!(!config.native_diarization());
    }
    for base in [
        format!("https://dashscope.aliyuncs.com{PATH}"),
        format!("https://work.us-east-1.maas.aliyuncs.com{PATH}"),
        format!("https://trial.cn-beijing.maas.aliyuncs.com{PATH}"),
        format!("http://work.cn-beijing.maas.aliyuncs.com{PATH}"),
        format!("https://work.cn-beijing.maas.aliyuncs.com{PATH}?unexpected=1"),
        "https://work.cn-beijing.maas.aliyuncs.com/api-ws/v1/inference".into(),
    ] {
        let config = SpeechToTextConfig {
            provider: "alibaba_model_studio".into(),
            api_style: "dashscope_audio_asr".into(),
            model: QWEN_AUDIO_4_FILE_ASR.into(),
            api_key: "fixture".into(),
            base_url: Some(base),
            ..Default::default()
        };
        assert!(!config.is_configured());
    }
    assert!(qwen4_file_asr_endpoint(
        "https://private.example/generation"
    ));
}
