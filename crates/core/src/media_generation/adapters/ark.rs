//! Direct Seedance tasks on Volcengine Ark's Beijing pay-as-you-go API.
//! The task URL is fixed. Output URLs are short-lived, unauthenticated downloads.

use super::*;
use serde_json::{json, Value};
use VideoInputRole::*;

const ID: &str = "bytedance";
const TASKS: &str = "contents/generations/tasks";

pub struct ArkVideoAdapter {
    client: reqwest::Client,
    base: url::Url,
    key: String,
    source: String,
}

impl ArkVideoAdapter {
    pub(crate) const BASE: &'static str = "https://ark.cn-beijing.volces.com/api/v3";

    pub fn new(key: &str, scope: &str) -> Result<Self, NormalizedProviderError> {
        if key.trim().is_empty() || key.contains(['\r', '\n']) || scope.trim().is_empty() {
            return Err(http::local_error(
                ID,
                "invalid_configuration",
                "Provide an Ark API key and its account scope.",
            ));
        }
        let base = url::Url::parse(Self::BASE).expect("official Ark endpoint");
        Ok(Self {
            client: http::client()?,
            source: provider_source(ID, &base, scope, "ark-video-v3"),
            base,
            key: key.trim().to_owned(),
        })
    }

    fn task_url(&self, task: &str) -> Result<String, NormalizedProviderError> {
        if task.is_empty()
            || task.len() > 256
            || !task
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(http::local_error(
                ID,
                "invalid_task_id",
                "Invalid Ark task ID.",
            ));
        }
        Ok(format!("{}/{TASKS}/{task}", self.base))
    }

    fn body(req: &NormalizedVideoRequest) -> Value {
        let mut content = vec![json!({"type":"text","text":req.prompt})];
        for asset in &req.input_assets {
            let (kind, role) = match asset.role {
                FirstFrame => ("image_url", "first_frame"),
                LastFrame => ("image_url", "last_frame"),
                ReferenceImage => ("image_url", "reference_image"),
                InputVideo | ReferenceVideo => ("video_url", "reference_video"),
                ReferenceAudio => ("audio_url", "reference_audio"),
            };
            content.push(json!({"type":kind,"role":role,(kind):{"url":asset.uri}}));
        }
        let mut body = json!({
            "model":req.model_id, "content":content, "resolution":req.resolution,
            "ratio":req.aspect_ratio, "duration":req.duration_seconds,
        });
        if let Some(audio) = req.generate_audio {
            body["generate_audio"] = json!(audio);
        }
        match req.operation {
            MediaOperation::Edit => {
                body["omni_reference_task_type"] = json!("edit");
                body["duration"] = json!(-1);
            }
            MediaOperation::Extend => body["omni_reference_task_type"] = json!("extend"),
            MediaOperation::ReferenceToVideo if !classic(req) => {
                body["omni_reference_task_type"] = json!("reference");
            }
            _ => {}
        }
        body
    }
}

fn classic(req: &NormalizedVideoRequest) -> bool {
    req.model_id.starts_with("doubao-seedance-2-0-")
}

fn valid_roles(req: &NormalizedVideoRequest) -> bool {
    let count = |role| req.input_assets.iter().filter(|a| a.role == role).count();
    let n = req.input_assets.len();
    match req.operation {
        MediaOperation::TextToVideo => n == 0,
        MediaOperation::ImageToVideo => n == 1 && count(FirstFrame) == 1,
        MediaOperation::FirstLastFrame => n == 2 && count(FirstFrame) == 1 && count(LastFrame) == 1,
        MediaOperation::Edit | MediaOperation::Extend => n == 1 && count(InputVideo) == 1,
        MediaOperation::ReferenceToVideo => {
            let (images, videos, audio) = (
                count(ReferenceImage),
                count(ReferenceVideo),
                count(ReferenceAudio),
            );
            let (max_images, max_clips) = if classic(req) {
                (9, 3)
            } else if req.model_id.contains("-flash-") {
                (10, 5)
            } else {
                (30, 10)
            };
            n > 0
                && images + videos + audio == n
                && images <= max_images
                && videos <= max_clips
                && audio <= max_clips
                && (!classic(req) || images + videos > 0)
        }
        _ => false,
    }
}

fn valid_dimensions(asset: &VideoInputAsset, video: bool, classic: bool) -> bool {
    let (Some(w), Some(h)) = (asset.width, asset.height) else {
        return false;
    };
    let max_pixels = if classic { 8_295_044 } else { 8_847_360 };
    (300..=6000).contains(&w)
        && (300..=6000).contains(&h)
        && (0.4..=2.5).contains(&(f64::from(w) / f64::from(h)))
        && (!video || (407_696..=max_pixels).contains(&(w * h)))
}

fn validate_inputs(req: &NormalizedVideoRequest, issues: &mut Vec<ValidationIssue>) {
    if !valid_roles(req) {
        issues.push(issue(
            "inputAssets",
            "invalid_roles",
            "Use the input roles and counts for the selected Seedance operation.",
        ));
        return;
    }
    let classic = classic(req);
    let limit_ms = if classic { 15_000 } else { 30_000 };
    let (mut video_ms, mut audio_ms) = (0_u64, 0_u64);
    for (index, asset) in req.input_assets.iter().enumerate() {
        let field = format!("inputAssets[{index}]");
        let mime = asset.media_type.as_str();
        let valid_mime = match asset.role {
            InputVideo | ReferenceVideo => matches!(mime, "video/mp4" | "video/quicktime"),
            ReferenceAudio => matches!(
                mime,
                "audio/mpeg" | "audio/mp3" | "audio/wav" | "audio/x-wav" | "audio/wave"
            ),
            _ => matches!(
                mime,
                "image/jpeg"
                    | "image/jpg"
                    | "image/png"
                    | "image/webp"
                    | "image/bmp"
                    | "image/tiff"
                    | "image/gif"
                    | "image/heic"
                    | "image/heif"
            ),
        };
        if !valid_public_https_media_url(&asset.uri) || !valid_mime {
            issues.push(issue(
                &format!("{field}.mediaType"),
                "invalid_asset",
                "Use public HTTPS images, MP4/MOV video or MP3/WAV audio with matching roles.",
            ));
        }
        // The first pass validates roles and URLs before any network read.
        if !asset.metadata_verified {
            continue;
        }
        let bytes = asset.byte_length.unwrap_or_default();
        let ms = asset.duration_ms.unwrap_or_default();
        let valid = match asset.role {
            InputVideo | ReferenceVideo => {
                video_ms = video_ms.saturating_add(ms);
                bytes <= 200_000_000
                    && ms >= 2_000
                    && valid_dimensions(asset, true, classic)
                    && matches!(asset.video_codec.as_deref(), Some("h264" | "hevc"))
                    && asset
                        .frame_rate
                        .is_some_and(|fps| (24.0..=60.0).contains(&fps))
                    && (req.operation != MediaOperation::Edit
                        || (ms >= 4_000 && ms.div_ceil(1000) == u64::from(req.duration_seconds)))
            }
            ReferenceAudio => {
                audio_ms = audio_ms.saturating_add(ms);
                bytes <= 15_000_000 && ms >= 2_000
            }
            _ => bytes < 30_000_000 && valid_dimensions(asset, false, classic),
        };
        if !valid || bytes == 0 {
            issues.push(issue(
                &field,
                "unsupported_media",
                "Check Seedance media dimensions, size, codec and source duration.",
            ));
        }
    }
    if video_ms > limit_ms || audio_ms > limit_ms {
        issues.push(issue(
            "inputAssets",
            "reference_duration_exceeded",
            "Combined video or audio exceeds the selected Seedance input duration.",
        ));
    }
}

#[async_trait]
impl VideoGenerationAdapter for ArkVideoAdapter {
    fn provider_id(&self) -> &'static str {
        ID
    }
    fn provider_source(&self) -> &str {
        &self.source
    }
    fn get_capabilities(&self) -> Vec<VideoModelManifest> {
        find_capabilities(ID)
    }

    fn validate(&self, req: &NormalizedVideoRequest) -> ValidationResult {
        let mut issues = common_validation(req, true);
        let Some(op) = operation_for(ID, req) else {
            issues.push(issue(
                "operation",
                "unsupported_operation",
                "Select a supported direct Seedance model and operation.",
            ));
            return ValidationResult::new(issues);
        };
        if !op.duration_options.iter().any(|option| {
            option.resolution == req.resolution
                && option
                    .min_duration_seconds
                    .is_some_and(|min| req.duration_seconds >= min)
                && option
                    .max_duration_seconds
                    .is_some_and(|max| req.duration_seconds <= max)
        }) || !op.aspect_ratios.contains(&req.aspect_ratio)
        {
            issues.push(issue(
                "resolution",
                "invalid_output",
                "Choose a listed Seedance resolution, duration and aspect ratio.",
            ));
        }
        if req.seed.is_some() || req.callback_url.is_some() {
            issues.push(issue(
                "options",
                "unsupported_option",
                "Seedance uses polling without seed or callback overrides.",
            ));
        }
        validate_inputs(req, &mut issues);
        ValidationResult::new(issues)
    }

    async fn estimate_cost(
        &self,
        req: &NormalizedVideoRequest,
    ) -> Result<CostEstimate, NormalizedProviderError> {
        let validation = self.validate(req);
        if !validation.valid {
            return Err(invalid_request_error(ID, validation));
        }
        pricing_estimate(ID, req)
    }

    async fn submit(
        &self,
        req: &NormalizedVideoRequest,
    ) -> Result<SubmittedJob, NormalizedProviderError> {
        let estimated_cost = self.estimate_cost(req).await?;
        let value: Value = http::execute_json(
            ID,
            &self.key,
            self.client
                .post(format!("{}/{TASKS}", self.base))
                .bearer_auth(&self.key)
                .json(&Self::body(req)),
        )
        .await
        .map_err(submission_error)?;
        let id = value["id"].as_str().unwrap_or_default();
        self.task_url(id).map_err(submission_response_error)?;
        Ok(SubmittedJob {
            provider_task_id: id.to_owned(),
            provider_source: self.source.clone(),
            estimated_cost,
        })
    }

    async fn get_status(&self, id: &str) -> Result<ProviderJobStatus, NormalizedProviderError> {
        let value: Value = http::execute_json(
            ID,
            &self.key,
            self.client.get(self.task_url(id)?).bearer_auth(&self.key),
        )
        .await?;
        if value["id"] != id {
            return Err(http::local_error(
                ID,
                "invalid_provider_response",
                "Ark returned a different task ID.",
            ));
        }
        let raw = value["status"].as_str().unwrap_or("unknown");
        let state = match raw {
            "queued" => ProviderJobState::Queued,
            "running" => ProviderJobState::Running,
            "succeeded" => ProviderJobState::Succeeded,
            "cancelled" => ProviderJobState::Cancelled,
            "failed" | "expired" => ProviderJobState::Failed,
            _ => ProviderJobState::ProviderUnknown,
        };
        let result = if state == ProviderJobState::Succeeded {
            let uri = value["content"]["video_url"]
                .as_str()
                .filter(|url| valid_public_https_media_url(url))
                .ok_or_else(|| {
                    http::local_error(
                        ID,
                        "invalid_output_url",
                        "Ark returned no public HTTPS video.",
                    )
                })?;
            Some(ProviderJobResult {
                provider_task_id: id.to_owned(),
                outputs: vec![ProviderOutputLocator {
                    uri: uri.to_owned(),
                    media_type: "video/mp4".into(),
                    expires_hint: Some("24_hours".into()),
                }],
                width: None,
                height: None,
                duration_ms: value["duration"].as_u64().and_then(|n| n.checked_mul(1000)),
            })
        } else {
            None
        };
        let error = (state == ProviderJobState::Failed).then(|| {
            http::local_error(
                ID,
                if raw == "expired" {
                    "expired"
                } else {
                    "generation_failed"
                },
                &http::sanitize_message(
                    value["error"]["message"]
                        .as_str()
                        .unwrap_or("Ark generation failed."),
                    Some(&self.key),
                ),
            )
        });
        Ok(ProviderJobStatus {
            provider_task_id: id.to_owned(),
            state,
            raw_status: http::sanitize_message(raw, Some(&self.key)),
            result,
            error,
            billed_usage: None,
            final_cost_micros: None,
        })
    }

    async fn cancel(
        &self,
        _: &ProviderCancellationRequest,
    ) -> Result<CancellationResult, NormalizedProviderError> {
        // Ark DELETE also deletes completed records. Never race a terminal task.
        Err(http::local_error(
            ID,
            "cancellation_unsupported",
            "Cancel queued jobs in the Ark console.",
        ))
    }

    async fn download_outputs(
        &self,
        result: &ProviderJobResult,
        destination: &Path,
        limit: u64,
    ) -> Result<Vec<DownloadedAsset>, NormalizedProviderError> {
        http::download_outputs(ID, &self.client, result, destination, limit, false).await
    }

    fn normalize_error(
        &self,
        error: &(dyn std::error::Error + Send + Sync),
    ) -> NormalizedProviderError {
        http::local_error(
            ID,
            "provider_error",
            &http::sanitize_message(&error.to_string(), Some(&self.key)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn sample() -> NormalizedVideoRequest {
        NormalizedVideoRequest {
            idempotency_key: "ark-fixture".into(),
            model_id: "doubao-seedance-2-6-261215".into(),
            operation: MediaOperation::TextToVideo,
            prompt: "An oak in autumn".into(),
            duration_seconds: 5,
            resolution: "720p".into(),
            aspect_ratio: "16:9".into(),
            input_assets: vec![],
            seed: None,
            generate_audio: Some(false),
            callback_url: None,
        }
    }

    #[test]
    fn ark_projects_only_supported_models_roles_and_verified_media() {
        let adapter = ArkVideoAdapter::new("fixture", "one").unwrap();
        assert_ne!(
            adapter.provider_source(),
            ArkVideoAdapter::new("fixture-2", "two")
                .unwrap()
                .provider_source()
        );
        let mut request = sample();
        let models = adapter.get_capabilities();
        assert_eq!(models.len(), 7);
        for model in models {
            request.model_id = model.model_id;
            request.duration_seconds = if classic(&request) { 15 } else { 30 };
            assert!(adapter.validate(&request).valid);
            request.duration_seconds += 1;
            assert!(!adapter.validate(&request).valid);
        }
        request = sample();
        request.operation = MediaOperation::ImageToVideo;
        request.input_assets.push(VideoInputAsset {
            role: FirstFrame,
            uri: "https://cdn.example/frame.png".into(),
            media_type: "image/png".into(),
            metadata_verified: true,
            byte_length: Some(1024),
            width: Some(1280),
            height: Some(720),
            duration_ms: None,
            frame_rate: None,
            video_codec: None,
        });
        assert!(!adapter.validate(&request).valid);
        request.aspect_ratio = "adaptive".into();
        assert!(adapter.validate(&request).valid);
        request.operation = MediaOperation::FirstLastFrame;
        request.input_assets.push(VideoInputAsset {
            role: LastFrame,
            ..request.input_assets[0].clone()
        });
        assert!(adapter.validate(&request).valid);
        let body = ArkVideoAdapter::body(&request);
        assert_eq!(body["content"][1]["role"], "first_frame");
        assert_eq!(body["content"][2]["role"], "last_frame");
        request.input_assets[0].metadata_verified = false;
        assert!(!adapter.validate(&request).valid);
        request.input_assets = vec![VideoInputAsset {
            role: InputVideo,
            uri: "https://cdn.example/source.mp4".into(),
            media_type: "video/mp4".into(),
            metadata_verified: true,
            byte_length: Some(4096),
            width: Some(1280),
            height: Some(720),
            duration_ms: Some(4900),
            frame_rate: Some(24.0),
            video_codec: Some("h264".into()),
        }];
        request.operation = MediaOperation::Edit;
        assert!(adapter.validate(&request).valid);
        let body = ArkVideoAdapter::body(&request);
        assert_eq!(body["content"][1]["role"], "reference_video");
        assert_eq!(
            body["content"][1]["video_url"]["url"],
            request.input_assets[0].uri
        );
        assert_eq!(body["omni_reference_task_type"], "edit");
        assert_eq!(body["duration"], -1);
        request.duration_seconds = 8;
        assert!(!adapter.validate(&request).valid);
        request.operation = MediaOperation::Extend;
        assert!(adapter.validate(&request).valid);
        assert_eq!(ArkVideoAdapter::body(&request)["duration"], 8);
        request.operation = MediaOperation::ReferenceToVideo;
        request.input_assets[0].role = ReferenceVideo;
        assert!(adapter.validate(&request).valid);
        request.input_assets = vec![request.input_assets[0].clone(); 7];
        assert!(!adapter.validate(&request).valid);
        request.model_id = "bytedance/seedance-2.6".into();
        request.operation = MediaOperation::TextToVideo;
        request.input_assets.clear();
        assert!(!adapter.validate(&request).valid);
    }

    #[tokio::test]
    async fn ark_posts_once_then_polls_only_the_returned_task() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut adapter = ArkVideoAdapter::new("fixture-key", "one").unwrap();
        adapter.base =
            url::Url::parse(&format!("http://{}/api/v3", listener.local_addr().unwrap())).unwrap();
        let server = tokio::spawn(async move {
            for (method, response) in [
                ("POST", json!({"id":"cgt-abc"})),
                ("GET", json!({"id":"cgt-abc","status":"running"})),
                ("GET", json!({"id":"cgt-other","status":"succeeded"})),
                (
                    "GET",
                    json!({"id":"cgt-abc","status":"succeeded","duration":5,
                    "content":{"video_url":"https://cdn.example/clip.mp4?signature=test"}}),
                ),
                ("POST", json!({"id":"../ambiguous"})),
            ] {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut bytes = Vec::new();
                while !bytes.ends_with(b"\r\n\r\n") {
                    bytes.push(stream.read_u8().await.unwrap());
                }
                let headers = String::from_utf8(bytes).unwrap().to_ascii_lowercase();
                assert!(headers.contains("authorization: bearer fixture-key\r\n"));
                if method == "POST" {
                    assert!(headers.starts_with("post /api/v3/contents/generations/tasks "));
                    let n = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length: "))
                        .unwrap()
                        .parse::<usize>()
                        .unwrap();
                    let mut data = vec![0; n];
                    stream.read_exact(&mut data).await.unwrap();
                    let request: Value = serde_json::from_slice(&data).unwrap();
                    assert_eq!(
                        request,
                        json!({
                            "model":"doubao-seedance-2-6-261215","ratio":"16:9","duration":5,
                            "content":[{"type":"text","text":"An oak in autumn"}],
                            "resolution":"720p","generate_audio":false
                        })
                    );
                } else {
                    assert!(headers.starts_with("get /api/v3/contents/generations/tasks/cgt-abc "));
                }
                let body = response.to_string();
                stream.write_all(format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()
                ).as_bytes()).await.unwrap();
            }
        });
        let job = adapter.submit(&sample()).await.unwrap();
        assert_eq!(job.estimated_cost.kind, CostEstimateKind::Unavailable);
        assert_eq!(job.provider_task_id, "cgt-abc");
        assert!(adapter.get_status("../invalid").await.is_err());
        assert_eq!(
            adapter
                .get_status(&job.provider_task_id)
                .await
                .unwrap()
                .state,
            ProviderJobState::Running
        );
        assert!(adapter.get_status(&job.provider_task_id).await.is_err());
        let result = adapter
            .get_status(&job.provider_task_id)
            .await
            .unwrap()
            .result
            .unwrap();
        assert_eq!(result.duration_ms, Some(5000));
        assert_eq!(
            result.outputs[0].uri,
            "https://cdn.example/clip.mp4?signature=test"
        );
        let error = adapter.submit(&sample()).await.unwrap_err();
        assert_eq!(error.code, "submission_outcome_unknown");
        assert!(!error.retryable);
        server.await.unwrap();
    }
}
