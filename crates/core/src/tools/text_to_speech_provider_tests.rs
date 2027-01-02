use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn read_json_request(socket: &mut tokio::net::TcpStream) -> (String, Value) {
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
        return (
            headers.to_string(),
            serde_json::from_slice(&bytes[end + 4..end + 4 + length]).unwrap(),
        );
    }
}

async fn reply(socket: &mut tokio::net::TcpStream, content_type: &str, body: &str) {
    socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
}

#[tokio::test]
async fn deepgram_flux_speech_uses_voice_as_model_and_rejects_transcription_routes() {
    for (style, version, model, other) in [
        (
            "deepgram_flux_speech",
            "v2",
            "flux-bo-zh",
            "aura-2-thalia-en",
        ),
        (
            "deepgram_aura_speech",
            "v1",
            "aura-2-thalia-en",
            "flux-bo-zh",
        ),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (headers, body) = read_json_request(&mut socket).await;
            assert!(headers.starts_with(&format!(
                "POST /{version}/speak?model={model}&encoding=mp3 "
            )));
            assert!(headers
                .to_ascii_lowercase()
                .contains("authorization: token fixture"));
            assert_eq!(body, json!({"text":"测试"}));
            reply(&mut socket, "audio/mpeg", "ID3").await;
        });
        let mut config = TextToSpeechConfig {
            provider: "deepgram".into(),
            api_style: style.into(),
            base_url: None,
            model: model.into(),
            voice: String::new(),
            api_key: "fixture".into(),
            output_format: "mp3".into(),
            ..Default::default()
        };
        assert!(config.is_configured());
        assert_eq!(
            base_url(&config),
            format!("https://api.deepgram.com/{version}")
        );
        config.voice = "stale-voice".into();
        assert!(!config.is_configured());
        config.voice.clear();
        config.model = other.into();
        assert!(!config.is_configured());
        config.model = model.into();
        assert!(crate::tts_provider_catalog::validate_tts_selection(
            &config,
            &config.model,
            "",
            &"字".repeat(2001)
        )
        .is_err());
        config.base_url = Some(format!("http://{address}/{version}"));
        let client = reqwest::Client::new();
        for model in [
            other,
            "flux-general-en",
            "nova-3",
            "flux-sienna-en&callback=test",
        ] {
            assert!(synthesize_deepgram(&client, &config, "test", model, "")
                .await
                .is_err());
        }
        let audio = synthesize_deepgram(&client, &config, "测试", &config.model, "")
            .await
            .unwrap();
        server.await.unwrap();
        assert_eq!(audio.bytes, b"ID3");
        assert_eq!(audio.media_type, "audio/mpeg");
    }
}

#[tokio::test]
async fn mistral_speech_uses_voice_id_and_decodes_json_audio_instead_of_saving_json_as_mp3() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let (headers, body) = read_json_request(&mut socket).await;
        assert!(headers.starts_with("POST /v1/audio/speech "));
        assert_eq!(
            body,
            json!({"model":"voxtral-mini-tts-3-0","input":"你好","voice_id":"voice_3142","response_format":"mp3","stream":false})
        );
        reply(&mut socket, "application/json", r#"{"audio_data":"SUQz"}"#).await;
    });
    let config = TextToSpeechConfig {
        provider: "mistral".into(),
        api_style: "mistral_speech".into(),
        base_url: Some(format!("http://{address}/v1")),
        api_key: "test".into(),
        output_format: "mp3".into(),
        ..Default::default()
    };
    let output = synthesize_mistral(
        &reqwest::Client::new(),
        &config,
        "你好",
        "voxtral-mini-tts-3-0",
        "voice_3142",
    )
    .await
    .unwrap();
    server.await.unwrap();
    assert_eq!(output.bytes, b"ID3");
    assert_eq!(output.media_type, "audio/mpeg");
}

#[tokio::test]
async fn eleven_v4_routes_dialogue_without_changing_existing_speech_requests() {
    for model in ["eleven_v4", "eleven_flash_v2_5"] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (headers, body) = read_json_request(&mut socket).await;
            assert!(headers.to_lowercase().contains("xi-api-key: test"));
            assert!(headers.contains("output_format=mp3_44100_128"));
            assert_eq!(body["model_id"], model);
            if model == "eleven_v4" {
                assert!(headers.starts_with("POST /v1/text-to-dialogue?"));
                assert_eq!(
                    body["inputs"],
                    json!([{"text":"你好. Hello.","voice_id":"Private/Voice"}])
                );
                assert_eq!(body["settings"]["speed"], json!(1.1_f32));
                assert!(body.get("voice_settings").is_none());
            } else {
                assert!(headers.starts_with("POST /v1/text-to-speech/Private%2FVoice?"));
                assert_eq!(body["text"], "你好. Hello.");
                assert_eq!(body["voice_settings"]["speed"], json!(1.1_f32));
                assert!(body.get("inputs").is_none());
            }
            reply(&mut socket, "audio/mpeg", "ID3").await;
        });
        let config = TextToSpeechConfig {
            provider: "elevenlabs".into(),
            api_style: "elevenlabs_speech".into(),
            api_key: "test".into(),
            base_url: Some(format!("http://{address}/v1")),
            output_format: "mp3".into(),
            ..Default::default()
        };
        let generated = synthesize_elevenlabs(
            &reqwest::Client::new(),
            &config,
            "你好. Hello.",
            model,
            "Private/Voice",
            1.1,
        )
        .await
        .unwrap();
        assert_eq!(generated.bytes, b"ID3");
        assert_eq!(generated.media_type, "audio/mpeg");
        server.await.unwrap();
    }
}

#[tokio::test]
async fn minimax_honors_container_and_reports_provider_status_errors() {
    for format in ["wav", "flac", "error"] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (headers, body) = read_json_request(&mut socket).await;
            assert!(headers.starts_with("POST /v1/t2a_v2 "));
            assert_eq!(body["output_format"], "hex");
            assert_eq!(body["stream"], false);
            assert_eq!(
                body["audio_setting"]["format"],
                if format == "error" { "mp3" } else { format }
            );
            let response = if format == "error" {
                json!({"base_resp":{"status_code":1008,"status_msg":"voice is unavailable"}})
            } else {
                json!({"base_resp":{"status_code":0},"data":{"audio":"494433"}})
            };
            reply(&mut socket, "application/json", &response.to_string()).await;
        });
        let config = TextToSpeechConfig {
            provider: "minimax".into(),
            api_style: "minimax_speech".into(),
            api_key: "test".into(),
            base_url: Some(format!("http://{address}/v1")),
            output_format: if format == "error" { "mp3" } else { format }.into(),
            ..Default::default()
        };
        let result = synthesize_minimax(
            &reqwest::Client::new(),
            &config,
            "Hello.",
            "speech-2.8-turbo",
            "male-qn-qingse",
            1.0,
        )
        .await;
        if format == "error" {
            assert!(result
                .unwrap_err()
                .to_string()
                .contains("voice is unavailable"));
        } else {
            let generated = result.unwrap();
            assert_eq!(generated.bytes, b"ID3");
            assert_eq!(generated.media_type, media_type_for_format(format));
        }
        server.await.unwrap();
    }
}

#[tokio::test]
async fn groq_preserves_documented_speed_field_and_wav_format() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let (_, body) = read_json_request(&mut socket).await;
        assert_eq!(body["speed"], 1.0);
        assert_eq!(body["response_format"], "wav");
        reply(&mut socket, "audio/wav", "RIFF").await;
    });
    let config = TextToSpeechConfig {
        provider: "groq".into(),
        api_key: "test".into(),
        base_url: Some(format!("http://{address}/v1")),
        ..Default::default()
    };
    synthesize_openai(
        reqwest::Client::new().post(format!("http://{address}/v1/audio/speech")),
        &config,
        "Hello.",
        "canopylabs/orpheus-v1-english",
        "hannah",
        1.0,
    )
    .await
    .unwrap();
    server.await.unwrap();
}

#[tokio::test]
async fn openrouter_speech_preserves_free_ids_and_returns_playable_audio() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for (model, mime, payload) in [
            ("fish-audio/s3-pro:free", "audio/mpeg", "ID3"),
            ("resembleai/chatterbox-multilingual", "audio/mpeg", "ID3"),
            ("canopylabs/orpheus-3b-0.1-ft", "audio/mp3", "ID3"),
            (
                "heygen/heygen-voice-1-turbo:free",
                "audio/pcm",
                "\x01\0\x02\0",
            ),
            (
                "heygen/heygen-voice-1-turbo:free",
                "audio/pcm;rate=24000;channels=1",
                "\x01\0\x02\0",
            ),
            ("heygen/heygen-voice-1-turbo:free", "application/json", "{}"),
        ] {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (headers, json) = read_json_request(&mut socket).await;
            assert!(headers.starts_with("POST /api/v1/audio/speech "));
            assert!(headers
                .to_ascii_lowercase()
                .contains("authorization: bearer test"));
            assert_eq!(json["model"], model);
            assert!(json.get("provider").is_none());
            assert_eq!(
                json.get("speed").is_some(),
                model.starts_with("canopylabs/") || model.starts_with("fish-audio/")
            );
            if model.starts_with("fish-audio/") {
                assert!(json.get("voice").is_none());
                assert_eq!(json["response_format"], "mp3");
                assert_eq!(json["speed"], 1.25);
            } else if model.starts_with("resembleai/") {
                assert_eq!(json["voice"], "default");
                assert_eq!(json["response_format"], "mp3");
            } else if model.starts_with("canopylabs/") {
                assert_eq!(json["voice"], "tara");
                assert_eq!(json["speed"], 1.25);
            } else {
                assert_eq!(json["voice"], "nadine");
                assert_eq!(json["response_format"], "pcm");
            }
            reply(&mut socket, mime, payload).await;
        }
    });
    let mut config = TextToSpeechConfig {
        provider: "openrouter".into(),
        api_style: "openai_speech".into(),
        base_url: Some("https://openrouter.ai/api/v1".into()),
        api_key: "test".into(),
        model: "fish-audio/s3-pro:free".into(),
        voice: String::new(),
        output_format: "mp3".into(),
        ..Default::default()
    };
    let client = reqwest::Client::new();
    let request = || client.post(format!("http://{address}/api/v1/audio/speech"));
    assert!(config.is_configured());
    let mp3 = synthesize_openai(
        request(),
        &config,
        "Hello",
        &config.model,
        &config.voice,
        1.25,
    )
    .await
    .unwrap();
    assert_eq!(mp3.bytes, b"ID3");
    assert_eq!(mp3.media_type, "audio/mpeg");
    let chatterbox = synthesize_openai(
        request(),
        &config,
        "Hello",
        "resembleai/chatterbox-multilingual",
        "default",
        1.0,
    )
    .await
    .unwrap();
    assert_eq!(chatterbox.media_type, "audio/mpeg");
    let orpheus = synthesize_openai(
        request(),
        &config,
        "Hello",
        "canopylabs/orpheus-3b-0.1-ft",
        "tara",
        1.25,
    )
    .await
    .unwrap();
    assert_eq!(orpheus.media_type, "audio/mpeg");
    config.model = "heygen/heygen-voice-1-turbo:free".into();
    assert!(!config.is_configured());
    config.voice = "nadine".into();
    assert!(crate::tts_provider_catalog::validate_tts_selection(
        &config,
        &config.model,
        &config.voice,
        "Hello"
    )
    .is_err());
    config.output_format = "wav".into();
    for rate in [44_100, 24_000] {
        let wav = synthesize_openai(
            request(),
            &config,
            "Hello",
            &config.model,
            &config.voice,
            1.0,
        )
        .await
        .unwrap();
        let mut reader = hound::WavReader::new(std::io::Cursor::new(wav.bytes)).unwrap();
        assert_eq!(wav.media_type, "audio/wav");
        assert_eq!(reader.spec().sample_rate, rate);
        assert_eq!(
            reader
                .samples::<i16>()
                .map(Result::unwrap)
                .collect::<Vec<_>>(),
            [1, 2]
        );
    }
    assert!(synthesize_openai(
        request(),
        &config,
        "Hello",
        &config.model,
        &config.voice,
        1.0
    )
    .await
    .is_err());
    server.await.unwrap();
}

#[test]
fn openrouter_retired_speech_model_blocks_only_its_verified_route() {
    let mut config = TextToSpeechConfig {
        provider: "openrouter".into(),
        api_style: "openai_speech".into(),
        base_url: Some("https://openrouter.ai/api/v1".into()),
        model: "fish-audio/s1".into(),
        voice: "private-voice".into(),
        api_key: "fixture".into(),
        output_format: "mp3".into(),
        ..Default::default()
    };
    for model in [
        "fish-audio/s1",
        "microsoft/mai-voice-2",
        "microsoft/mai-voice-2-flash",
    ] {
        config.model = model.into();
        for base in [
            "https://openrouter.ai/api/v1",
            "https://OPENROUTER.AI:443/api/v1/",
        ] {
            config.base_url = Some(base.into());
            assert!(!config.is_configured());
            assert!(crate::tts_provider_catalog::validate_tts_selection(
                &config,
                &config.model,
                &config.voice,
                "hello"
            )
            .is_err());
        }
        config.base_url = Some("https://private.example/v1".into());
        assert!(config.is_configured());
        assert!(crate::tts_provider_catalog::validate_tts_selection(
            &config,
            &config.model,
            &config.voice,
            "hello"
        )
        .is_ok());
    }
    config.base_url = Some("https://openrouter.ai/api/v1".into());
    config.model = "fish-audio/s2-pro".into();
    assert!(config.is_configured());
}
