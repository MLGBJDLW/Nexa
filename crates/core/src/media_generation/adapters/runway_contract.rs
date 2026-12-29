//! The shared catalog owns Runway's operation and wire contracts together.
use super::*;
use crate::video_provider_catalog::VideoOperationCapability;
use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

#[cfg(test)]
mod tests {
    use super::*;
    fn conforms(value: &Value, schema: &Value) -> bool {
        for key in ["anyOf", "oneOf"] {
            if let Some(options) = schema[key].as_array() {
                return options.iter().any(|option| conforms(value, option));
            }
        }
        if let Some(values) = schema["enum"].as_array() {
            if !values.contains(value) {
                return false;
            }
        }
        if schema
            .get("const")
            .is_some_and(|expected| expected != value)
        {
            return false;
        }
        match schema["type"].as_str() {
            Some("string") => value.as_str().is_some_and(|value| {
                let n = value.encode_utf16().count() as u64;
                schema["minLength"].as_u64().is_none_or(|min| n >= min)
                    && schema["maxLength"].as_u64().is_none_or(|max| n <= max)
            }),
            Some("integer") => value.as_i64().is_some_and(|n| {
                schema["minimum"].as_i64().is_none_or(|min| n >= min)
                    && schema["maximum"].as_i64().is_none_or(|max| n <= max)
            }),
            Some("boolean") => value.is_boolean(),
            Some("array") => value.as_array().is_some_and(|items| {
                let n = items.len() as u64;
                schema["minItems"].as_u64().is_none_or(|min| n >= min)
                    && schema["maxItems"].as_u64().is_none_or(|max| n <= max)
                    && items.iter().all(|item| conforms(item, &schema["items"]))
            }),
            Some("object") => value.as_object().is_some_and(|object| {
                schema["required"].as_array().is_none_or(|keys| {
                    keys.iter()
                        .all(|key| object.contains_key(key.as_str().unwrap()))
                }) && object.iter().all(|(key, value)| {
                    schema["properties"]
                        .get(key)
                        .is_none_or(|schema| conforms(value, schema))
                })
            }),
            _ => true,
        }
    }
    fn input(role: VideoInputRole, duration: u32) -> VideoInputAsset {
        let video = role == VideoInputRole::InputVideo;
        VideoInputAsset {
            role,
            uri: "runway://fixture-media".into(),
            media_type: if video { "video/mp4" } else { "image/jpeg" }.into(),
            metadata_verified: true,
            byte_length: Some(1000),
            width: Some(1280),
            height: Some(720),
            duration_ms: video.then_some(u64::from(duration) * 1000),
            frame_rate: video.then_some(24.0),
            video_codec: video.then(|| "h264".into()),
        }
    }
    #[test]
    fn every_enabled_runway_operation_matches_the_publisher_schema() {
        let snapshot: Value =
            serde_json::from_str(include_str!("fixtures/runway-video-contracts.json")).unwrap();
        let adapter = RunwayVideoAdapter::for_test("http://127.0.0.1");
        for model in find_capabilities("runway") {
            for capability in model.operation_capabilities {
                for option in &capability.duration_options {
                    let duration = option
                        .durations_seconds
                        .first()
                        .copied()
                        .or(option.min_duration_seconds)
                        .unwrap();
                    let mut request = NormalizedVideoRequest {
                        idempotency_key: "fixture".into(),
                        model_id: model.model_id.clone(),
                        operation: capability.operation,
                        prompt: "A cinematic scene.".into(),
                        duration_seconds: duration,
                        resolution: option.resolution.clone(),
                        aspect_ratio: String::new(),
                        input_assets: vec![],
                        seed: capability.supports_seed.then_some(42),
                        generate_audio: capability.supports_audio.then_some(true),
                        callback_url: None,
                    };
                    let wire = &operation(&request).unwrap().wire_contract;
                    request.aspect_ratio = wire.ratios[&request.resolution]
                        .keys()
                        .next()
                        .unwrap()
                        .clone();
                    request.input_assets = match request.operation {
                        MediaOperation::ImageToVideo => {
                            vec![input(VideoInputRole::FirstFrame, duration)]
                        }
                        MediaOperation::FirstLastFrame => vec![
                            input(VideoInputRole::FirstFrame, duration),
                            input(VideoInputRole::LastFrame, duration),
                        ],
                        MediaOperation::VideoToVideo => {
                            vec![input(VideoInputRole::InputVideo, duration)]
                        }
                        _ => vec![],
                    };
                    let validated = adapter.validate(&request);
                    assert!(
                        validated.valid,
                        "{} {:?} {}: {:?}",
                        request.model_id, request.operation, request.resolution, validated.issues
                    );
                    let body = payload(&request).unwrap();
                    let path = RunwayVideoAdapter::submit_path(request.operation).unwrap();
                    let contract = snapshot["contracts"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|c| c["model"] == request.model_id && c["path"] == path)
                        .unwrap();
                    for required in contract["required"].as_array().unwrap() {
                        assert!(
                            body.get(required.as_str().unwrap()).is_some(),
                            "{} {path} missing {required}",
                            request.model_id
                        );
                    }
                    for (key, value) in body.as_object().unwrap() {
                        if key == "model" {
                            assert_eq!(*value, contract["model"]);
                            continue;
                        }
                        let schema = contract["fields"].get(key).unwrap_or_else(|| {
                            panic!("{} {path}: unsupported field {key}", request.model_id)
                        });
                        assert!(
                            conforms(value, schema),
                            "{} {path}: {key}={value} violates publisher schema",
                            request.model_id
                        );
                    }
                    let required_prompt = contract["required"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|field| field == "promptText");
                    // A shipped operation can be stricter than the publisher's optional
                    // prompt contract when it excludes all reference inputs.
                    assert!(!required_prompt || wire.prompt_required);
                    for prompt in ["", "x", "ab"] {
                        request.prompt = prompt.into();
                        let expected = if prompt.is_empty() {
                            !wire.prompt_required
                        } else {
                            conforms(&json!(prompt), &contract["fields"]["promptText"])
                        };
                        assert_eq!(
                            adapter.validate(&request).valid,
                            expected,
                            "{} {path}: optional/required prompt {prompt:?}",
                            request.model_id
                        );
                    }
                    request.aspect_ratio = "unsupported".into();
                    assert!(!adapter.validate(&request).valid);
                }
            }
        }
    }

    #[test]
    fn kling_flash_and_gemini_omni_validate_each_input_mode() {
        let adapter = RunwayVideoAdapter::for_test("http://127.0.0.1");
        for (model, maximum, prompt_max) in [
            ("kling_4_flash", 20, 11_000),
            ("gemini_omni_flash_1.2", 15, 4_000),
        ] {
            let mut request = NormalizedVideoRequest {
                idempotency_key: "november17-fixture".into(),
                model_id: model.into(),
                operation: MediaOperation::TextToVideo,
                prompt: "A quiet ocean at dawn".into(),
                duration_seconds: 3,
                resolution: "720P".into(),
                aspect_ratio: "16:9".into(),
                input_assets: vec![],
                seed: None,
                generate_audio: None,
                callback_url: None,
            };
            for duration in [3, maximum] {
                request.duration_seconds = duration;
                assert!(adapter.validate(&request).valid);
                let body = payload(&request).unwrap();
                assert_eq!(body["duration"], duration);
                assert_eq!(body["ratio"], "1280:720");
                assert_eq!(body.as_object().unwrap().len(), 4);
            }
            for duration in [2, maximum + 1] {
                request.duration_seconds = duration;
                assert!(!adapter.validate(&request).valid);
            }
            request.duration_seconds = 3;
            request.prompt = "文".repeat(prompt_max);
            assert!(adapter.validate(&request).valid);
            request.prompt.push('文');
            assert!(!adapter.validate(&request).valid);
            request.prompt = "🌊".repeat(prompt_max / 2);
            assert!(adapter.validate(&request).valid);
            request.prompt.push('🌊');
            assert!(!adapter.validate(&request).valid);
            request.prompt.clear();
            assert!(!adapter.validate(&request).valid);
            request.prompt = "A quiet ocean at dawn".into();
            request.seed = Some(1);
            assert!(!adapter.validate(&request).valid);
            request.seed = None;
            request.generate_audio = Some(false);
            assert!(!adapter.validate(&request).valid);
            request.generate_audio = None;
            request.callback_url = Some("https://example.com/callback".into());
            assert!(!adapter.validate(&request).valid);
            request.callback_url = None;
            request.input_assets = vec![input(VideoInputRole::ReferenceImage, 3)];
            assert!(!adapter.validate(&request).valid);
            request.input_assets = vec![input(VideoInputRole::ReferenceVideo, 3)];
            assert!(!adapter.validate(&request).valid);
            request.input_assets.clear();
            for operation in [
                MediaOperation::ImageToVideo,
                MediaOperation::FirstLastFrame,
                MediaOperation::VideoToVideo,
            ] {
                request.operation = operation;
                assert!(!adapter.validate(&request).valid);
                assert!(payload(&request).is_err());
            }
            request.operation = MediaOperation::VideoToVideo;
            request.input_assets = vec![serde_json::from_value(json!({
                "role": "input_video", "uri": "https://example.com/input.mp4", "mediaType": "video/mp4"
            })).unwrap()];
            let pending = adapter.validate(&request);
            assert!(!pending.valid);
            assert!(pending.issues.iter().all(|issue| matches!(
                issue.code.as_str(),
                "unverified_input_metadata" | "missing_media_metadata"
            )));
            request.input_assets[0].metadata_verified = true;
            assert!(adapter
                .validate(&request)
                .issues
                .iter()
                .any(|issue| issue.code == "media_role_mismatch"));
            request.input_assets = vec![input(VideoInputRole::InputVideo, 6)];
            assert!(adapter.validate(&request).valid);
            assert_eq!(
                payload(&request).unwrap()["videoUri"],
                "runway://fixture-media"
            );
            if model == "kling_4_flash" {
                request.input_assets[0].frame_rate = None;
                assert!(!adapter.validate(&request).valid);
                request.input_assets[0].frame_rate = Some(24.0);
                request.input_assets[0].duration_ms = Some(21_001);
                assert!(!adapter.validate(&request).valid);
                request.operation = MediaOperation::ImageToVideo;
                request.input_assets = vec![input(VideoInputRole::FirstFrame, 3)];
                assert!(!adapter.validate(&request).valid);
                request.aspect_ratio = "adaptive".into();
                assert!(adapter.validate(&request).valid);
                request.input_assets[0].height = Some(400);
                assert!(!adapter.validate(&request).valid);
            } else {
                assert_eq!(payload(&request).unwrap()["mode"], "reference");
                request.input_assets[0].duration_ms = Some(10_001);
                assert!(!adapter.validate(&request).valid);
                request.operation = MediaOperation::FirstLastFrame;
                request.input_assets = vec![
                    input(VideoInputRole::FirstFrame, 3),
                    input(VideoInputRole::LastFrame, 3),
                ];
                assert!(adapter.validate(&request).valid);
                request.input_assets[0].byte_length = Some(64 * 1024 * 1024);
                assert!(!adapter.validate(&request).valid);
            }
        }
    }

    #[tokio::test]
    async fn runway_flash_models_price_the_selected_input_mode() {
        let adapter = RunwayVideoAdapter::for_test("http://127.0.0.1");
        let mut request: NormalizedVideoRequest = serde_json::from_value(json!({
            "idempotencyKey": "pricing-fixture", "modelId": "kling_4_flash", "operation": "text_to_video",
            "prompt": "A quiet ocean at dawn", "durationSeconds": 5, "resolution": "720P", "aspectRatio": "16:9"
        })).unwrap();
        assert_eq!(
            adapter.estimate_cost(&request).await.unwrap().amount_micros,
            Some(470_000)
        );
        request.operation = MediaOperation::VideoToVideo;
        request.input_assets = vec![input(VideoInputRole::InputVideo, 3)];
        for (source_ms, price) in [
            (3_000, 630_000),
            (5_100, 640_000),
            (10_000, 950_000),
            (21_000, 1_580_000),
        ] {
            request.input_assets[0].duration_ms = Some(source_ms);
            assert_eq!(
                adapter.estimate_cost(&request).await.unwrap().amount_micros,
                Some(price)
            );
        }

        request.model_id = "gemini_omni_flash_1.2".into();
        request.input_assets[0].duration_ms = Some(3_500);
        assert_eq!(
            adapter.estimate_cost(&request).await.unwrap().amount_micros,
            Some(390_000)
        );
        request.operation = MediaOperation::FirstLastFrame;
        request.input_assets = vec![
            input(VideoInputRole::FirstFrame, 0),
            input(VideoInputRole::LastFrame, 0),
        ];
        assert_eq!(
            adapter.estimate_cost(&request).await.unwrap().amount_micros,
            Some(370_000)
        );
    }

    #[tokio::test]
    async fn runway_drafts_and_combined_reference_billing_match_the_selected_operation() {
        let adapter = RunwayVideoAdapter::for_test("http://127.0.0.1");
        let mut request: NormalizedVideoRequest = serde_json::from_value(json!({
            "idempotencyKey": "fixture", "modelId":"kling_4_5", "operation":"text_to_video",
            "prompt":"Clouds", "durationSeconds":3, "resolution":"480P", "aspectRatio":"16:9"
        }))
        .unwrap();
        assert_eq!(payload(&request).unwrap()["draft"], true);
        assert_eq!(
            adapter.estimate_cost(&request).await.unwrap().amount_micros,
            Some(200_000)
        );
        request.resolution = "1080P".into();
        assert!(payload(&request).unwrap().get("draft").is_none());
        assert_eq!(
            adapter.estimate_cost(&request).await.unwrap().amount_micros,
            Some(740_000)
        );
        request.model_id = "pixverse_v7".into();
        request.resolution = "720P".into();
        request.duration_seconds = 5;
        request.seed = Some(i32::MAX as u32 + 1);
        assert!(!adapter.validate(&request).valid);
        request.seed = Some(i32::MAX as u32);
        request.operation = MediaOperation::VideoToVideo;
        let mut first = input(VideoInputRole::InputVideo, 3);
        first.duration_ms = Some(3_100);
        let mut second = first.clone();
        second.role = VideoInputRole::ReferenceVideo;
        request.input_assets = vec![first, second];
        assert!(adapter.validate(&request).valid);
        // 5 seconds of output plus ceil(3.1 + 3.1) seconds of video input.
        assert_eq!(
            adapter.estimate_cost(&request).await.unwrap().amount_micros,
            Some(860_000)
        );
    }

    #[tokio::test]
    async fn happywan_reference_limits_and_distinct_input_video_prices() {
        let adapter = RunwayVideoAdapter::for_test("http://127.0.0.1");
        for (id, cost) in [("happywan", 2_400_000), ("happywan_prime", 3_136_000)] {
            let mut request = NormalizedVideoRequest {
                idempotency_key: "happywan-fixture".into(),
                model_id: id.into(),
                operation: MediaOperation::VideoToVideo,
                prompt: "Use the reference video.".into(),
                duration_seconds: 10,
                resolution: "1080P".into(),
                aspect_ratio: "16:9".into(),
                input_assets: vec![input(VideoInputRole::InputVideo, 2)],
                seed: None,
                generate_audio: Some(false),
                callback_url: None,
            };
            assert!(adapter.validate(&request).valid);
            assert_eq!(payload(&request).unwrap()["mode"], "reference");
            assert_eq!(
                adapter.estimate_cost(&request).await.unwrap().amount_micros,
                Some(cost)
            );
            request.operation = MediaOperation::TextToVideo;
            request.duration_seconds = 45;
            request.input_assets = vec![input(VideoInputRole::ReferenceImage, 0)];
            assert!(adapter.validate(&request).valid);
            request.input_assets[0].byte_length = Some(30 * 1024 * 1024 + 1);
            assert!(!adapter.validate(&request).valid);
            request.input_assets = vec![
                input(VideoInputRole::FirstFrame, 0),
                input(VideoInputRole::LastFrame, 0),
            ];
            request.operation = MediaOperation::FirstLastFrame;
            assert!(adapter.validate(&request).valid);
            request
                .input_assets
                .push(input(VideoInputRole::ReferenceImage, 0));
            assert!(!adapter.validate(&request).valid);
            request.input_assets.pop();
            request.seed = Some(1);
            assert!(!adapter.validate(&request).valid);
        }
    }

    #[tokio::test]
    async fn seedance25_flash_validates_controls_and_prices_input_video() {
        let adapter = RunwayVideoAdapter::for_test("http://127.0.0.1");
        let mut request = NormalizedVideoRequest {
            idempotency_key: "seedance25-flash-fixture".into(),
            model_id: "seedance2_5_flash".into(),
            operation: MediaOperation::TextToVideo,
            prompt: "A quiet ocean at dawn".into(),
            duration_seconds: 4,
            resolution: "480P".into(),
            aspect_ratio: "16:9".into(),
            input_assets: vec![],
            seed: Some(u32::MAX),
            generate_audio: Some(false),
            callback_url: None,
        };
        for (resolution, ratio, seconds, amount_micros) in [
            ("480P", "854:480", 4, 520_000),
            ("480P", "854:480", 30, 3_900_000),
            ("720P", "1280:720", 4, 800_000),
            ("720P", "1280:720", 30, 6_000_000),
        ] {
            request.resolution = resolution.into();
            request.duration_seconds = seconds;
            assert!(adapter.validate(&request).valid);
            assert_eq!(
                payload(&request).unwrap(),
                json!({
                    "model": "seedance2_5_flash",
                    "promptText": "A quiet ocean at dawn",
                    "ratio": ratio,
                    "duration": seconds,
                    "seed": u32::MAX,
                    "audio": false,
                })
            );
            let estimate = adapter.estimate_cost(&request).await.unwrap();
            assert_eq!(estimate.amount_micros, Some(amount_micros));
            assert_eq!(estimate.currency.as_deref(), Some("USD"));
            assert_eq!(estimate.kind, CostEstimateKind::Exact);
        }
        for duration in [3, 31] {
            request.duration_seconds = duration;
            assert!(!adapter.validate(&request).valid);
            assert!(adapter.estimate_cost(&request).await.is_err());
        }
        request.duration_seconds = 4;
        request.resolution = "1080P".into();
        assert!(!adapter.validate(&request).valid);
        request.resolution = "720P".into();
        request.prompt = "🌊".repeat(7500);
        assert!(adapter.validate(&request).valid);
        request.prompt.push('文');
        assert!(!adapter.validate(&request).valid);
        request.prompt.clear();
        assert!(!adapter.validate(&request).valid);
        request.prompt = "A quiet ocean at dawn".into();
        for role in [
            VideoInputRole::ReferenceImage,
            VideoInputRole::ReferenceVideo,
            VideoInputRole::ReferenceAudio,
        ] {
            request.input_assets = vec![input(role, 4)];
            assert!(!adapter.validate(&request).valid);
        }
        request.input_assets.clear();
        for operation in [
            MediaOperation::ImageToVideo,
            MediaOperation::FirstLastFrame,
            MediaOperation::VideoToVideo,
            MediaOperation::Extend,
            MediaOperation::Edit,
        ] {
            request.operation = operation;
            assert!(!adapter.validate(&request).valid);
            assert!(payload(&request).is_err());
        }
        request.operation = MediaOperation::VideoToVideo;
        request.input_assets = vec![input(VideoInputRole::InputVideo, 6)];
        assert!(adapter.validate(&request).valid);
        let body = payload(&request).unwrap();
        assert_eq!(body["mode"], "reference");
        assert_eq!(body["promptVideo"], "runway://fixture-media");
        assert_eq!(
            adapter.estimate_cost(&request).await.unwrap().amount_micros,
            Some(1_400_000)
        );
        let (endpoint, captured) =
            super::super::tests::serve_once(r#"{"id":"497f6eca-6276-4993-bfeb-53cbbbba6f08"}"#)
                .await;
        let submitted = RunwayVideoAdapter::for_test(&endpoint)
            .submit(&request)
            .await
            .unwrap();
        assert_eq!(submitted.estimated_cost.amount_micros, Some(1_400_000));
        let captured = captured.lock().unwrap().clone();
        let (headers, sent) = captured.split_once("\r\n\r\n").unwrap();
        assert!(headers.starts_with("POST /v1/video_to_video HTTP/1.1"));
        assert_eq!(serde_json::from_str::<Value>(sent).unwrap(), body);
        request.input_assets[0].height = Some(360);
        assert!(!adapter.validate(&request).valid);
        request.input_assets[0].height = Some(720);
        request.input_assets[0].duration_ms = Some(30_001);
        assert!(!adapter.validate(&request).valid);
    }

    #[test]
    fn hailuo3_variants_enforce_schema_and_source_video_bounds() {
        let adapter = RunwayVideoAdapter::for_test("http://127.0.0.1");
        for (model, maximum, prompt_max) in [
            ("hailuo3_highspeed", 15, 7_000),
            ("hailuo3_lite", 15, 7_000),
        ] {
            let mut request = NormalizedVideoRequest {
                idempotency_key: "november17-fixture".into(),
                model_id: model.into(),
                operation: MediaOperation::TextToVideo,
                prompt: "A quiet ocean at dawn".into(),
                duration_seconds: 4,
                resolution: "768P".into(),
                aspect_ratio: "16:9".into(),
                input_assets: vec![],
                seed: None,
                generate_audio: None,
                callback_url: None,
            };
            for duration in [4, maximum] {
                request.duration_seconds = duration;
                assert!(adapter.validate(&request).valid);
                let body = payload(&request).unwrap();
                assert_eq!(body["duration"], duration);
                assert_eq!(body["ratio"], "16:9");
                assert_eq!(body.as_object().unwrap().len(), 5);
            }
            for duration in [3, maximum + 1] {
                request.duration_seconds = duration;
                assert!(!adapter.validate(&request).valid);
            }
            request.duration_seconds = 4;
            request.prompt = "文".repeat(prompt_max);
            assert!(adapter.validate(&request).valid);
            request.prompt.push('文');
            assert!(!adapter.validate(&request).valid);
            request.prompt = "🌊".repeat(prompt_max / 2);
            assert!(adapter.validate(&request).valid);
            request.prompt.push('🌊');
            assert!(!adapter.validate(&request).valid);
            request.prompt.clear();
            assert!(!adapter.validate(&request).valid);
            request.prompt = "A quiet ocean at dawn".into();
            request.seed = Some(1);
            assert!(!adapter.validate(&request).valid);
            request.seed = None;
            request.generate_audio = Some(false);
            assert!(!adapter.validate(&request).valid);
            request.generate_audio = None;
            request.callback_url = Some("https://example.com/callback".into());
            assert!(!adapter.validate(&request).valid);
            request.callback_url = None;
            request.input_assets = vec![input(VideoInputRole::ReferenceImage, 3)];
            assert!(!adapter.validate(&request).valid);
            request.input_assets = vec![input(VideoInputRole::ReferenceVideo, 3)];
            assert!(!adapter.validate(&request).valid);
            request.input_assets.clear();
            for operation in [
                MediaOperation::ImageToVideo,
                MediaOperation::FirstLastFrame,
                MediaOperation::VideoToVideo,
            ] {
                request.operation = operation;
                assert!(!adapter.validate(&request).valid);
                assert!(payload(&request).is_err());
            }
            request.input_assets = vec![input(VideoInputRole::InputVideo, 2)];
            assert!(adapter.validate(&request).valid);
            assert_eq!(
                payload(&request).unwrap()["promptVideo"],
                "runway://fixture-media"
            );
            request.input_assets[0].duration_ms = Some(1_999);
            assert!(!adapter.validate(&request).valid);
            request.input_assets[0].duration_ms = Some(15_000);
            request.input_assets[0].frame_rate = Some(63.0);
            assert!(!adapter.validate(&request).valid);
            request.input_assets[0].frame_rate = Some(62.0);
            assert!(adapter.validate(&request).valid);
            request.input_assets[0].media_type = "video/webm".into();
            request.input_assets[0].video_codec = Some("vp9".into());
            assert!(!adapter.validate(&request).valid);
        }
    }

    #[test]
    fn kling4_preserves_adaptive_frames_and_rejects_unsupported_controls() {
        let adapter = RunwayVideoAdapter::for_test("http://127.0.0.1");
        let mut request = NormalizedVideoRequest {
            idempotency_key: "kling4-fixture".into(),
            model_id: "kling_4".into(),
            operation: MediaOperation::FirstLastFrame,
            prompt: String::new(),
            duration_seconds: 30,
            resolution: "720P".into(),
            aspect_ratio: "adaptive".into(),
            input_assets: vec![
                input(VideoInputRole::FirstFrame, 30),
                input(VideoInputRole::LastFrame, 30),
            ],
            seed: None,
            generate_audio: None,
            callback_url: None,
        };
        request
            .input_assets
            .extend((0..8).map(|_| input(VideoInputRole::ReferenceImage, 30)));
        assert!(adapter.validate(&request).valid);
        let body = payload(&request).unwrap();
        assert_eq!(body["ratio"], "auto_720p");
        assert_eq!(body["duration"], 30);
        assert_eq!(body["references"].as_array().unwrap().len(), 8);
        assert!(body.get("audio").is_none() && body.get("seed").is_none());
        request
            .input_assets
            .push(input(VideoInputRole::ReferenceImage, 30));
        assert!(
            !adapter.validate(&request).valid,
            "frames count toward ten total images"
        );
        request.input_assets = vec![input(VideoInputRole::InputVideo, 30)];
        request.operation = MediaOperation::VideoToVideo;
        request.prompt = "Change the scene to autumn".into();
        request.resolution = "1080P".into();
        assert!(adapter.validate(&request).valid);
        let body = payload(&request).unwrap();
        assert_eq!(body["ratio"], "auto_1080p");
        assert!(body.get("videoUri").is_some());
        assert!(body.get("promptVideo").is_none() && body.get("duration").is_none());
        request.generate_audio = Some(true);
        assert!(!adapter.validate(&request).valid);
        request.generate_audio = None;
        request.seed = Some(1);
        assert!(!adapter.validate(&request).valid);
    }
    #[tokio::test]
    async fn muse_video_2_accepts_bounded_references_without_charging_reference_seconds() {
        let adapter = RunwayVideoAdapter::for_test("http://127.0.0.1");
        let mut request: NormalizedVideoRequest = serde_json::from_value(json!({
            "idempotencyKey":"fixture","modelId":"muse_video_2","operation":"text_to_video",
            "prompt":"Use @Video1 as the motion reference and @Audio1 as narration.",
            "durationSeconds":5,"resolution":"720P","aspectRatio":"16:9"
        }))
        .unwrap();
        let mut video = input(VideoInputRole::InputVideo, 6);
        video.role = VideoInputRole::ReferenceVideo;
        let mut audio = input(VideoInputRole::ReferenceAudio, 5);
        audio.media_type = "audio/wav".into();
        audio.duration_ms = Some(5000);
        audio.width = None;
        audio.height = None;
        request.input_assets = vec![video.clone(); 5];
        request.input_assets.push(audio.clone());
        assert!(adapter.validate(&request).valid);
        assert_eq!(
            adapter.estimate_cost(&request).await.unwrap().amount_micros,
            Some(400_000)
        );
        let body = payload(&request).unwrap();
        assert_eq!(
            body["referenceVideos"][0],
            json!({"type":"video","uri":video.uri})
        );
        assert_eq!(
            body["referenceAudio"][0],
            json!({"type":"audio","uri":audio.uri})
        );
        assert!(body.get("audio").is_none());
        for ms in [3999, 6001] {
            request.input_assets[0].duration_ms = Some(ms);
            assert!(!adapter.validate(&request).valid);
        }
        request.input_assets = vec![audio.clone(); 6];
        assert!(!adapter.validate(&request).valid);
        audio.media_type = "audio/flac".into();
        request.input_assets = vec![audio];
        assert!(!adapter.validate(&request).valid);
    }
    #[test]
    fn video_edits_omit_unpublished_fields_and_wrong_optional_controls_are_rejected() {
        let mut request:NormalizedVideoRequest=serde_json::from_value(json!({
            "idempotencyKey":"fixture","modelId":"klingO3_pro","operation":"video_to_video","prompt":"Edit the scene",
            "durationSeconds":5,"resolution":"SOURCE","aspectRatio":"adaptive"
        })).unwrap();
        request
            .input_assets
            .push(input(VideoInputRole::InputVideo, 5));
        let body = payload(&request).unwrap();
        assert!(body.get("promptVideo").is_some());
        for key in ["ratio", "duration", "mode", "audio", "seed"] {
            assert!(body.get(key).is_none());
        }
        let adapter = RunwayVideoAdapter::for_test("http://127.0.0.1");
        request.seed = Some(42);
        assert!(!adapter.validate(&request).valid);
        request.seed = None;
        request.generate_audio = Some(false);
        assert!(!adapter.validate(&request).valid);
        request.generate_audio = None;
        request.duration_seconds = 4;
        assert!(!adapter.validate(&request).valid);
        request.model_id = "aleph2".into();
        request.duration_seconds = 5;
        let body = payload(&request).unwrap();
        assert!(body.get("videoUri").is_some() && body.get("promptVideo").is_none());
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogModel {
    model_id: String,
    operation_capabilities: Vec<Operation>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Operation {
    #[serde(flatten)]
    pub capability: VideoOperationCapability,
    pub wire_contract: WireContract,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireContract {
    pub ratios: BTreeMap<String, BTreeMap<String, String>>,
    pub ratio_field: Option<String>,
    pub resolution_field: Option<String>,
    pub duration_field: bool,
    pub video_field: Option<String>,
    pub video_mode: Option<String>,
    pub prompt_min: usize,
    pub prompt_max: Option<usize>,
    pub max_seed: Option<u32>,
    pub prompt_required: bool,
    pub max_reference_images: usize,
    pub max_reference_videos: usize,
    pub max_reference_audio: usize,
    pub max_reference_image_bytes: Option<u64>,
    pub audio_duration_range_ms: Option<[u64; 2]>,
    pub max_total_video_ms: Option<u64>,
    pub max_total_audio_ms: Option<u64>,
    pub min_video_edge: Option<u32>,
    pub max_video_edge: Option<u32>,
    pub min_image_edge: Option<u32>,
    pub input_aspect_ratio_range: Option<[f64; 2]>,
    pub video_duration_range_ms: Option<[u64; 2]>,
    pub video_frame_rate_range: Option<[f64; 2]>,
    pub video_media_types: Option<Vec<String>>,
    pub audio_media_types: Option<Vec<String>>,
    pub max_input_bytes: Option<u64>,
}

pub(super) fn operation(request: &NormalizedVideoRequest) -> Option<&'static Operation> {
    static MODELS: OnceLock<Vec<CatalogModel>> = OnceLock::new();
    MODELS
        .get_or_init(|| {
            let catalog: Value = serde_json::from_str(include_str!(
                "../../../../../shared/video-provider-presets.json"
            ))
            .expect("video catalog");
            let models = catalog
                .as_array()
                .unwrap()
                .iter()
                .find(|provider| provider["providerId"] == "runway")
                .unwrap()["models"]
                .clone();
            serde_json::from_value(models).expect("Runway operation contracts")
        })
        .iter()
        .find(|model| model.model_id == request.model_id)?
        .operation_capabilities
        .iter()
        .find(|operation| operation.capability.operation == request.operation)
}

pub(super) fn payload(request: &NormalizedVideoRequest) -> Result<Value, NormalizedProviderError> {
    let operation = operation(request)
        .ok_or_else(|| configuration_error("Runway model does not support this operation"))?;
    let wire = &operation.wire_contract;
    let ratio = wire
        .ratios
        .get(&request.resolution)
        .and_then(|ratios| ratios.get(&request.aspect_ratio))
        .ok_or_else(|| {
            configuration_error("Resolution and aspect ratio do not map to this Runway model")
        })?;
    let mut payload = Map::new();
    payload.insert("model".into(), json!(request.model_id));
    if !request.prompt.is_empty() {
        payload.insert("promptText".into(), json!(request.prompt));
    }
    if let Some(field) = &wire.ratio_field {
        payload.insert(field.clone(), json!(ratio));
    }
    if let Some(field) = &wire.resolution_field {
        payload.insert(
            field.clone(),
            json!(request.resolution.to_ascii_lowercase()),
        );
    }
    if request.model_id == "kling_4_5" && request.resolution == "480P" {
        payload.insert("draft".into(), json!(true));
    }
    if wire.duration_field {
        payload.insert("duration".into(), json!(request.duration_seconds));
    }
    if let Some(seed) = request.seed {
        payload.insert("seed".into(), json!(seed));
    }
    if let Some(audio) = request.generate_audio {
        payload.insert("audio".into(), json!(audio));
    }
    match request.operation {
        MediaOperation::ImageToVideo => {
            let first = find_role(request, VideoInputRole::FirstFrame)
                .ok_or_else(|| configuration_error("Missing first frame"))?;
            payload.insert("promptImage".into(), json!(first.uri));
        }
        MediaOperation::FirstLastFrame => {
            let first = find_role(request, VideoInputRole::FirstFrame)
                .ok_or_else(|| configuration_error("Missing first frame"))?;
            let last = find_role(request, VideoInputRole::LastFrame)
                .ok_or_else(|| configuration_error("Missing last frame"))?;
            payload.insert(
                "promptImage".into(),
                json!([{"uri":first.uri,"position":"first"},{"uri":last.uri,"position":"last"}]),
            );
        }
        MediaOperation::VideoToVideo => {
            let input = find_role(request, VideoInputRole::InputVideo)
                .ok_or_else(|| configuration_error("Missing input video"))?;
            let field = wire
                .video_field
                .as_ref()
                .ok_or_else(|| configuration_error("Missing video wire contract"))?;
            payload.insert(field.clone(), json!(input.uri));
            if let Some(mode) = &wire.video_mode {
                payload.insert("mode".into(), json!(mode));
            }
        }
        _ => {}
    }
    insert_references(&mut payload, request);
    Ok(Value::Object(payload))
}

pub(super) fn validate(
    request: &NormalizedVideoRequest,
    issues: &mut Vec<super::super::ValidationIssue>,
) {
    let Some(operation) = operation(request) else {
        issues.push(issue(
            "modelId",
            "unsupported_operation",
            "Runway model does not support this operation",
        ));
        return;
    };
    let capability = &operation.capability;
    let wire = &operation.wire_contract;
    // Replace the generic prompt heuristic with the publisher's exact UTF-16
    // contract, including image-only inputs and WAN's longer prompt field.
    issues.retain(|issue| issue.code != "invalid_prompt");
    let length = request.prompt.encode_utf16().count();
    if (length == 0 && wire.prompt_required)
        || (length > 0 && length < wire.prompt_min)
        || wire.prompt_max.is_some_and(|limit| length > limit)
    {
        issues.push(issue(
            "prompt",
            "unsupported_prompt_length",
            &match wire.prompt_max {
                Some(limit) => format!(
                    "This operation permits {}–{limit} UTF-16 code units",
                    wire.prompt_min
                ),
                None => format!(
                    "This operation requires at least {} UTF-16 code units",
                    wire.prompt_min
                ),
            },
        ));
    }
    if !wire
        .ratios
        .get(&request.resolution)
        .is_some_and(|ratios| ratios.contains_key(&request.aspect_ratio))
    {
        issues.push(issue(
            "aspectRatio",
            "unsupported_aspect_ratio",
            "Resolution and aspect ratio are not supported together for this operation",
        ));
    }
    let valid_duration = capability.duration_options.iter().any(|option| {
        option.resolution == request.resolution
            && option
                .min_duration_seconds
                .is_none_or(|minimum| request.duration_seconds >= minimum)
            && option
                .max_duration_seconds
                .is_none_or(|maximum| request.duration_seconds <= maximum)
            && (option.durations_seconds.is_empty()
                || option.durations_seconds.contains(&request.duration_seconds))
    });
    if !valid_duration {
        issues.push(issue(
            "durationSeconds",
            "unsupported_duration",
            "Duration is not supported at this resolution",
        ));
    }
    if request.generate_audio.is_some() && !capability.supports_audio {
        issues.push(issue(
            "generateAudio",
            "unsupported_audio",
            "This operation has no audio toggle",
        ));
    }
    if request.seed.is_some() && !capability.supports_seed {
        issues.push(issue(
            "seed",
            "unsupported_seed",
            "This operation has no seed parameter",
        ));
    }
    if request.callback_url.is_some() {
        issues.push(issue(
            "callbackUrl",
            "unsupported_webhook",
            "Runway task API does not publish a webhook parameter",
        ));
    }
    if wire
        .max_seed
        .zip(request.seed)
        .is_some_and(|(limit, seed)| seed > limit)
    {
        issues.push(issue(
            "seed",
            "unsupported_seed",
            "Seed exceeds the model's maximum",
        ));
    }
    if request.model_id == "pixverse_v7"
        && request.operation == MediaOperation::TextToVideo
        && request
            .input_assets
            .iter()
            .any(|asset| asset.role == VideoInputRole::ReferenceAudio)
        && !request.input_assets.iter().any(|asset| {
            matches!(
                asset.role,
                VideoInputRole::ReferenceImage | VideoInputRole::ReferenceVideo
            )
        })
    {
        issues.push(issue(
            "inputAssets",
            "missing_visual_reference",
            "PixVerse audio references require an image or video",
        ));
    }
    let first = count_role(request, VideoInputRole::FirstFrame);
    let last = count_role(request, VideoInputRole::LastFrame);
    let videos = count_role(request, VideoInputRole::InputVideo);
    let primary_valid = match request.operation {
        MediaOperation::TextToVideo => first == 0 && last == 0 && videos == 0,
        MediaOperation::ImageToVideo => first == 1 && last == 0 && videos == 0,
        MediaOperation::FirstLastFrame => first == 1 && last == 1 && videos == 0,
        MediaOperation::VideoToVideo => first == 0 && last == 0 && videos == 1,
        _ => false,
    };
    if !primary_valid {
        issues.push(issue(
            "inputAssets",
            "invalid_primary_input",
            "The operation requires exactly its declared primary image/frame/video inputs",
        ));
    }
    for (index, asset) in request.input_assets.iter().enumerate() {
        let role = match asset.role {
            VideoInputRole::FirstFrame => "first_frame",
            VideoInputRole::LastFrame => "last_frame",
            VideoInputRole::InputVideo => "input_video",
            VideoInputRole::ReferenceImage => "reference_image",
            VideoInputRole::ReferenceVideo => "reference_video",
            VideoInputRole::ReferenceAudio => "reference_audio",
        };
        if !capability.input_roles.iter().any(|allowed| allowed == role) {
            issues.push(issue(
                "inputAssets",
                "unsupported_input_role",
                "This operation does not accept the supplied media role",
            ));
        }
        if asset.role == VideoInputRole::ReferenceImage
            && wire
                .max_reference_image_bytes
                .zip(asset.byte_length)
                .is_some_and(|(limit, size)| size > limit)
        {
            issues.push(issue(
                &format!("inputAssets[{index}].byteLength"),
                "input_too_large",
                "Reference image exceeds the model's per-image limit",
            ));
        }
        if asset.role == VideoInputRole::ReferenceAudio
            && wire
                .audio_media_types
                .as_ref()
                .is_some_and(|types| !types.contains(&asset.media_type))
        {
            issues.push(issue(
                &format!("inputAssets[{index}].mediaType"),
                "unsupported_audio_container",
                "Audio container is unsupported for this model",
            ));
        }
        if asset.role == VideoInputRole::ReferenceAudio
            && wire
                .audio_duration_range_ms
                .zip(asset.duration_ms)
                .is_some_and(|([min, max], duration)| !(min..=max).contains(&duration))
        {
            issues.push(issue(
                &format!("inputAssets[{index}].durationMs"),
                "unsupported_audio_duration",
                "Reference audio duration falls outside the model contract",
            ));
        }
        if let Some([min, max]) = wire.input_aspect_ratio_range {
            if asset
                .width
                .zip(asset.height)
                .is_some_and(|(w, h)| !(min..=max).contains(&(f64::from(w) / f64::from(h))))
            {
                issues.push(issue(
                    &format!("inputAssets[{index}]"),
                    "unsupported_input_ratio",
                    "Input aspect ratio falls outside the model contract",
                ));
            }
        }
        if matches!(
            asset.role,
            VideoInputRole::InputVideo | VideoInputRole::ReferenceVideo
        ) {
            if wire
                .video_media_types
                .as_ref()
                .is_some_and(|types| !types.contains(&asset.media_type))
            {
                issues.push(issue(
                    &format!("inputAssets[{index}].mediaType"),
                    "unsupported_video_container",
                    "Video container is unsupported for this model",
                ));
            }
            if let Some([min, max]) = wire.video_frame_rate_range {
                if asset.metadata_verified
                    && asset
                        .frame_rate
                        .is_none_or(|fps| !(min..=max).contains(&fps))
                {
                    issues.push(issue(
                        &format!("inputAssets[{index}].frameRate"),
                        "unsupported_frame_rate",
                        "Input video needs a verified frame rate within the model's range",
                    ));
                }
            }
            if let Some([min, max]) = wire.video_duration_range_ms {
                if asset
                    .duration_ms
                    .is_some_and(|ms| !(min..=max).contains(&ms))
                {
                    issues.push(issue(
                        &format!("inputAssets[{index}].durationMs"),
                        "unsupported_video_duration",
                        "Input video duration falls outside the model contract",
                    ));
                }
            }
            if asset.width.zip(asset.height).is_some_and(|(w, h)| {
                wire.min_video_edge
                    .is_some_and(|minimum| w.min(h) < minimum)
                    || wire
                        .max_video_edge
                        .is_some_and(|maximum| w.max(h) > maximum)
            }) {
                issues.push(issue(
                    "inputAssets",
                    "unsupported_video_dimensions",
                    "Input video dimensions fall outside the model contract",
                ));
            }
        } else if asset.width.zip(asset.height).is_some_and(|(w, h)| {
            wire.min_image_edge
                .is_some_and(|minimum| w.min(h) < minimum)
        }) {
            issues.push(issue(
                "inputAssets",
                "unsupported_image_dimensions",
                "Input image dimensions fall outside the model contract",
            ));
        }
    }
    if let Some(max_bytes) = wire.max_input_bytes {
        let bytes = request
            .input_assets
            .iter()
            .filter_map(|asset| asset.byte_length)
            .fold(0u64, u64::saturating_add);
        if bytes > max_bytes {
            issues.push(issue(
                "inputAssets",
                "input_too_large",
                "Combined input size exceeds the model's limit",
            ));
        }
    }
    if count_role(request, VideoInputRole::ReferenceImage) > wire.max_reference_images
        || count_role(request, VideoInputRole::ReferenceVideo) > wire.max_reference_videos
        || count_role(request, VideoInputRole::ReferenceAudio) > wire.max_reference_audio
    {
        issues.push(issue(
            "inputAssets",
            "too_many_references",
            "Reference counts exceed the operation contract",
        ));
    }
    let video_ms = request
        .input_assets
        .iter()
        .filter(|asset| {
            matches!(
                asset.role,
                VideoInputRole::InputVideo | VideoInputRole::ReferenceVideo
            )
        })
        .filter_map(|asset| asset.duration_ms)
        .fold(0u64, u64::saturating_add);
    let audio_ms = request
        .input_assets
        .iter()
        .filter(|asset| asset.role == VideoInputRole::ReferenceAudio)
        .filter_map(|asset| asset.duration_ms)
        .fold(0u64, u64::saturating_add);
    if wire
        .max_total_video_ms
        .is_some_and(|maximum| video_ms > maximum)
    {
        issues.push(issue(
            "inputAssets",
            "video_duration_exceeded",
            "Combined input and reference video duration exceeds the model contract",
        ));
    }
    if wire
        .max_total_audio_ms
        .is_some_and(|maximum| audio_ms > maximum)
    {
        issues.push(issue(
            "inputAssets",
            "audio_duration_exceeded",
            "Combined reference audio duration exceeds the model contract",
        ));
    }
    if !wire.duration_field
        && find_role(request, VideoInputRole::InputVideo)
            .and_then(|asset| asset.duration_ms)
            .is_some_and(|duration| duration.div_ceil(1000) != u64::from(request.duration_seconds))
    {
        issues.push(issue(
            "durationSeconds",
            "source_duration_required",
            "This edit inherits the input video duration",
        ));
    }
}
