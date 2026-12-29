use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::error::CoreError;
use crate::media_generation::adapters::{
    ArkVideoAdapter, MiniMaxHailuoVideoAdapter, MiniMaxVideoAdapter, NormalizedVideoRequest,
    OpenRouterVideoAdapter, ProviderJobState, ProviderJobStatus, RunwayVideoAdapter,
    VideoGenerationAdapter, VideoInputAsset, VideoInputRole,
};
use crate::media_generation::*;
use crate::tools::{Tool, ToolExecutionContext, ToolResult};

const MAX_OUTPUT_BYTES: u64 = 512 * 1024 * 1024;

pub struct GenerateVideoTool(pub MediaGenerationRuntime);

#[derive(Deserialize)]
struct Arguments {
    action: String,
    provider_id: Option<String>,
    provider_config_id: Option<String>,
    job_id: Option<String>,
    request: Option<VideoRequest>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VideoRequest {
    #[serde(default)]
    model_id: String,
    operation: MediaOperation,
    prompt: String,
    duration_seconds: u32,
    resolution: String,
    aspect_ratio: String,
    #[serde(default)]
    input_assets: Vec<VideoReference>,
    seed: Option<u32>,
    generate_audio: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VideoReference {
    role: VideoInputRole,
    uri: String,
    media_type: String,
}

impl From<VideoReference> for VideoInputAsset {
    fn from(reference: VideoReference) -> Self {
        Self {
            role: reference.role,
            uri: reference.uri,
            media_type: reference.media_type,
            metadata_verified: false,
            byte_length: None,
            width: None,
            height: None,
            duration_ms: None,
            frame_rate: None,
            video_codec: None,
        }
    }
}

#[async_trait]
impl Tool for GenerateVideoTool {
    fn name(&self) -> &str {
        "generate_video"
    }

    fn description(&self) -> &str {
        "Generate a video in a durable job using the model's provider. Use models for the saved default, supported operations and settings, submit once after approval, and status with the local job ID to retrieve the finished video."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["action"],
            "properties": {
                "action": {"type": "string", "enum": ["models", "submit", "status"]},
                "provider_id": {"type":"string","enum":["openrouter","runway","minimax","bytedance"],"description":"Optional provider filter. For submission the official model ID identifies the provider."},
                "provider_config_id": {"type": "string", "description": "Optional saved connection ID for this exact provider. Otherwise the account configured in video generation settings is used."},
                "job_id": {"type": "string", "description": "Nexa job ID returned by submit."},
                "request": {
                    "type": "object",
                    "required": ["operation", "prompt", "durationSeconds", "resolution", "aspectRatio"],
                    "properties": {
                        "modelId": {"type": "string","description":"Exact model ID. May be omitted when provider_id is explicit and that provider has a saved default model."},
                        "operation": {"type": "string"},
                        "prompt": {"type": "string"},
                        "durationSeconds": {"type": "integer", "description":"When the operation lists durationSource, use that asset's duration rounded up to whole seconds. Nexa verifies it before submission."},
                        "resolution": {"type": "string"},
                        "aspectRatio": {"type": "string"},
                        "seed": {"type": "integer"},
                        "generateAudio": {"type": "boolean"},
                        "inputAssets": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["role", "uri", "mediaType"],
                                "properties": {
                                    "role": {"type": "string", "enum": ["first_frame", "last_frame", "input_video", "reference_image", "reference_video", "reference_audio"]},
                                    "uri": {"type": "string", "description": "Public HTTPS media URL. Local files and data URLs are unsupported."},
                                    "mediaType": {"type": "string"}
                                }
                            }
                        }
                    }
                }
            }
        })
    }

    fn requires_confirmation(&self, args: &Value) -> bool {
        args["action"] == "submit"
    }

    fn confirmation_message(&self, args: &Value) -> Option<String> {
        self.requires_confirmation(args).then(|| {
            let provider = args.pointer("/request/modelId").and_then(Value::as_str)
                .and_then(|model| video_preset(model, args["provider_id"].as_str()).ok())
                .map(|p| p.name.clone())
                .or_else(|| args["provider_id"].as_str().and_then(|id| match id {
                    "runway"=>Some("Runway"),"minimax"=>Some("MiniMax"),"openrouter"=>Some("OpenRouter"),"bytedance"=>Some("Volcengine Ark (Beijing)"),_=>None
                }).map(str::to_owned)).unwrap_or_else(|| "the selected video provider".into());
            format!("Send the video prompt and supplied media URLs to {provider}. Nexa may read the supplied media to verify its format. Generation can incur provider charges.")
        })
    }

    async fn execute(&self, context: ToolExecutionContext<'_>) -> Result<ToolResult, CoreError> {
        let args: Arguments = serde_json::from_str(context.arguments)
            .map_err(|error| CoreError::InvalidInput(error.to_string()))?;
        let data = match args.action.as_str() {
            "models" => {
                let (default_provider, default_model) = context.db.video_generation_defaults()?;
                let presets = settings::presets()?;
                let providers: std::collections::BTreeSet<_> =
                    presets.iter().map(|p| p.provider_id.as_str()).collect();
                let provider = args.provider_id.as_deref().unwrap_or(&default_provider);
                let models = presets
                    .into_iter()
                    .filter(|preset| provider == preset.provider_id)
                    .flat_map(|preset| &preset.models)
                    .filter(|model| model.selectable)
                    .map(|model| json!({"providerId":model.provider_id, "modelId": model.model_id, "operations": model.operation_capabilities}))
                    .collect::<Vec<_>>();
                json!({"models": models,"providers":providers,"defaultProviderId":default_provider,"defaultModelId":default_model})
            }
            "submit" | "status" => {
                let conversation_id = context.conversation_id.ok_or_else(|| {
                    CoreError::InvalidInput(
                        "A chat conversation is required for video jobs.".into(),
                    )
                })?;
                if args.action == "submit" {
                    let mut request = args.request.ok_or_else(|| missing("request"))?;
                    if request.model_id.is_empty() {
                        let provider = args
                            .provider_id
                            .as_deref()
                            .ok_or_else(|| missing("request.modelId or an explicit provider_id"))?;
                        request.model_id = context
                            .db
                            .video_provider_default_model(provider)?
                            .ok_or_else(|| missing("a saved default model or request.modelId"))?;
                    }
                    let adapter = resolve_adapter(
                        context.db,
                        &request.model_id,
                        args.provider_id.as_deref(),
                        args.provider_config_id.as_deref(),
                    )?;
                    self.submit(adapter.as_ref(), &context, conversation_id, request)
                        .await?
                } else {
                    let id = args.job_id.as_deref().ok_or_else(|| missing("job_id"))?;
                    let job = self.0.get_job(id).await?;
                    if job.job.conversation_id.as_deref() != Some(conversation_id) {
                        return Err(CoreError::InvalidInput(
                            "This video job belongs to another conversation.".into(),
                        ));
                    }
                    if job.job.state.is_terminal() {
                        self.summary(&job)?
                    } else {
                        let adapter =
                            recover_adapter(context.db, &job, args.provider_config_id.as_deref())?;
                        self.status(adapter.as_ref(), conversation_id, id).await?
                    }
                }
            }
            _ => return Err(CoreError::InvalidInput("Unknown video action.".into())),
        };
        Ok(ToolResult {
            call_id: context.call_id.into(),
            content: data.to_string(),
            is_error: false,
            artifacts: None,
        })
    }
}

impl GenerateVideoTool {
    async fn submit(
        &self,
        adapter: &dyn VideoGenerationAdapter,
        context: &ToolExecutionContext<'_>,
        conversation_id: &str,
        input: VideoRequest,
    ) -> Result<Value, CoreError> {
        let turn_id = context
            .turn_id
            .ok_or_else(|| missing("trusted turn identity"))?;
        let execution_id = context
            .execution_id
            .ok_or_else(|| missing("trusted execution identity"))?;
        let identity = json!([conversation_id, turn_id, execution_id]).to_string();
        let cancellation = context.cancel_token.cloned().unwrap_or_default();
        let privacy = context.db.privacy_lease(&cancellation)?;
        let mut request = NormalizedVideoRequest {
            idempotency_key: format!(
                "generate_video:{}",
                blake3::hash(identity.as_bytes()).to_hex()
            ),
            model_id: input.model_id,
            operation: input.operation,
            prompt: privacy.policy.redact_text(&input.prompt),
            duration_seconds: input.duration_seconds,
            resolution: input.resolution,
            aspect_ratio: input.aspect_ratio,
            input_assets: input.input_assets.into_iter().map(Into::into).collect(),
            seed: input.seed,
            generate_audio: input.generate_audio,
            callback_url: None,
        };
        if !request.input_assets.is_empty() && adapter.requires_input_probe(&request) {
            privacy.ensure_current()?;
            // Reject unsupported operations, roles and reference counts before fetching media.
            // Dimensions, durations and byte lengths are validated after probing the files.
            if let Some(issue) = adapter.validate(&request).issues.into_iter().find(|issue| {
                !issue.field.starts_with("inputAssets[")
                    || issue.field.ends_with(".uri")
                    || issue.field.ends_with(".mediaType")
            }) {
                return Err(CoreError::InvalidInput(issue.message));
            }
            tokio::select! {
                _ = cancellation.cancelled() => return Err(CoreError::Cancelled("Video media verification cancelled.".into())),
                result = adapters::verify_input_media(context.db, adapter.provider_id(), &mut request.input_assets) => result?,
            }
        }
        let cost = adapter
            .estimate_cost(&request)
            .await
            .map_err(provider_error)?;
        // Persist reference identity without storing possibly signed media URLs.
        let mut parameters = serde_json::to_value(&request)
            .map_err(|error| CoreError::Internal(error.to_string()))?;
        parameters["inputAssets"] = json!(request
            .input_assets
            .iter()
            .map(|asset| {
                json!({
                    "role": asset.role,
                    "mediaType": asset.media_type,
                    "urlHash": blake3::hash(asset.uri.as_bytes()).to_hex().to_string()
                })
            })
            .collect::<Vec<_>>());
        let mut job = self
            .0
            .create_job(CreateMediaJobRequest {
                idempotency_key: request.idempotency_key.clone(),
                project_id: None,
                conversation_id: Some(conversation_id.into()),
                provider_id: adapter.provider_id().into(),
                provider_source: adapter.provider_source().into(),
                model_id: request.model_id.clone(),
                api_version: None,
                operation: request.operation,
                input_asset_ids: Vec::new(),
                raw_parameters: parameters.clone(),
                normalized_parameters: parameters,
                provider_extras: json!({}),
                observation_mode: MediaObservationMode::Polling,
                estimated_cost_micros: cost.amount_micros.and_then(|n| i64::try_from(n).ok()),
                currency: cost.currency,
                data_region: None,
                remote_retention_expires_at: None,
                allow_cross_provider_fallback: false,
                max_attempts: 1,
            })
            .await?;
        for (current, next) in [
            (MediaJobState::Draft, MediaJobState::Validating),
            (MediaJobState::Validating, MediaJobState::UploadingAssets),
            (MediaJobState::UploadingAssets, MediaJobState::Submitting),
        ] {
            if job.job.state == current {
                job = self.transition(&job, next).await?;
            }
        }
        if job.job.state != MediaJobState::Submitting || job.job.current_attempt_id.is_some() {
            return self.summary(&job);
        }
        privacy.ensure_current()?;
        if cancellation.is_cancelled() {
            return Err(CoreError::Cancelled("Video submission cancelled.".into()));
        }
        job = self
            .0
            .begin_attempt(BeginMediaJobAttemptRequest {
                job_id: job.job.id.clone(),
                expected_revision: job.job.revision,
                idempotency_key: uuid::Uuid::new_v4().to_string(),
                provider_id: adapter.provider_id().into(),
                provider_source: adapter.provider_source().into(),
                model_id: request.model_id.clone(),
                api_version: None,
                data_region: None,
                remote_retention_expires_at: None,
                provider_unknown_reconciliation: None,
            })
            .await?;

        let submitted = tokio::select! {
            biased;
            _ = cancellation.cancelled() => None,
            result = adapter.submit(&request) => Some(result),
        };
        let (state, attempt, task_id, error) = match submitted {
            Some(Ok(submitted)) => (
                MediaJobState::Queued,
                MediaJobAttemptState::Accepted,
                Some(submitted.provider_task_id),
                None,
            ),
            Some(Err(error)) if error.code != "submission_outcome_unknown" => (
                MediaJobState::Failed,
                MediaJobAttemptState::Failed,
                None,
                Some(json!(error)),
            ),
            error => (
                MediaJobState::ProviderUnknown,
                MediaJobAttemptState::ProviderUnknown,
                None,
                Some(match error {
                    Some(Err(error)) => json!(error),
                    _ => {
                        json!({"code":"submission_interrupted", "message":"The provider may have accepted the request. Do not resubmit automatically."})
                    }
                }),
            ),
        };
        let job = self
            .observe(
                &job,
                "submission",
                state,
                attempt,
                task_id,
                error.clone(),
                None,
            )
            .await?;
        let mut summary = self.summary(&job)?;
        summary["error"] = json!(error);
        Ok(summary)
    }

    async fn status(
        &self,
        adapter: &dyn VideoGenerationAdapter,
        conversation_id: &str,
        job_id: &str,
    ) -> Result<Value, CoreError> {
        let mut job = self.0.get_job(job_id).await?;
        if job.job.conversation_id.as_deref() != Some(conversation_id)
            || job.job.provider_source != adapter.provider_source()
        {
            return Err(CoreError::InvalidInput(
                "The video job belongs to another conversation or provider account.".into(),
            ));
        }
        if job.job.state.is_terminal() {
            return self.summary(&job);
        }
        let Some(task_id) = job.job.current_provider_task_id.clone() else {
            return self.summary(&job);
        };
        let status = adapter.get_status(&task_id).await.map_err(provider_error)?;
        if matches!(
            status.state,
            ProviderJobState::Running | ProviderJobState::Succeeded
        ) && matches!(
            job.job.state,
            MediaJobState::Queued | MediaJobState::ProviderUnknown
        ) {
            job = self
                .observe(
                    &job,
                    "running",
                    MediaJobState::Running,
                    MediaJobAttemptState::Observing,
                    None,
                    None,
                    None,
                )
                .await?;
        }
        if let Some(result) = &status.result {
            if job.job.state != MediaJobState::PostProcessing {
                job = self
                    .observe(
                        &job,
                        "succeeded",
                        MediaJobState::PostProcessing,
                        MediaJobAttemptState::Succeeded,
                        None,
                        None,
                        status.final_cost_micros,
                    )
                    .await?;
            }
            let staging =
                tempfile::tempdir().map_err(|error| CoreError::Internal(error.to_string()))?;
            let outputs = adapter
                .download_outputs(result, staging.path(), MAX_OUTPUT_BYTES)
                .await
                .map_err(provider_error)?;
            for (ordinal, output) in outputs.into_iter().enumerate() {
                let asset = self
                    .0
                    .import_asset(ImportMediaAssetRequest {
                        source_path: output.path,
                        declared_media_type: output.detected_media_type,
                        expected_sha256: Some(output.sha256),
                        expected_byte_length: Some(output.byte_length),
                        width: result.width,
                        height: result.height,
                        duration_ms: result.duration_ms,
                    })
                    .await?;
                job = self
                    .0
                    .link_asset(LinkMediaAssetRequest {
                        job_id: job.job.id.clone(),
                        expected_revision: job.job.revision,
                        idempotency_key: format!("output:{task_id}:{ordinal}"),
                        attempt_id: attempt_id(&job)?,
                        asset_id: asset.id,
                        parent_asset_id: None,
                        relation_type: MediaAssetRelationType::Output,
                        ordinal: ordinal as u32,
                        local_retention_policy: MediaAssetLocalRetentionPolicy::RetainUntilDeleted,
                        local_retention_expires_at: None,
                        metadata: json!({}),
                    })
                    .await?;
            }
            job = self.transition(&job, MediaJobState::Completed).await?;
        } else if let Some((next, attempt)) = terminal_failure(&status, job.job.state) {
            job = self
                .observe(
                    &job,
                    "failed",
                    next,
                    attempt,
                    None,
                    status.error.as_ref().map(|error| json!(error)),
                    status.final_cost_micros,
                )
                .await?;
        }
        let mut summary = self.summary(&job)?;
        summary["providerStatus"] = json!(status.raw_status);
        summary["error"] = json!(status.error);
        Ok(summary)
    }

    async fn transition(
        &self,
        job: &MediaJobSnapshot,
        state: MediaJobState,
    ) -> Result<MediaJobSnapshot, CoreError> {
        self.0
            .transition_job(TransitionMediaJobRequest {
                job_id: job.job.id.clone(),
                expected_revision: job.job.revision,
                next_state: state,
            })
            .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn observe(
        &self,
        job: &MediaJobSnapshot,
        event: &str,
        state: MediaJobState,
        attempt: MediaJobAttemptState,
        task_id: Option<String>,
        error: Option<Value>,
        cost: Option<u64>,
    ) -> Result<MediaJobSnapshot, CoreError> {
        let attempt_id = attempt_id(job)?;
        self.0
            .record_provider_event(RecordMediaProviderEventRequest {
                job_id: job.job.id.clone(),
                expected_revision: job.job.revision,
                deduplication_key: format!("{attempt_id}:{event}"),
                attempt_id,
                provider_id: job.job.provider_id.clone(),
                event_source: job.job.provider_source.clone(),
                event_kind: event.into(),
                payload: json!({}),
                provider_created_at: None,
                provider_task_id: task_id,
                attempt_state: Some(attempt),
                next_job_state: Some(state),
                error,
                retry_classification: None,
                next_eligible_at: None,
                cancellation_result: None,
                final_cost_micros: cost.and_then(|cost| i64::try_from(cost).ok()),
                watermark_present: None,
                provenance: None,
            })
            .await
    }

    fn summary(&self, job: &MediaJobSnapshot) -> Result<Value, CoreError> {
        let files = job
            .assets
            .iter()
            .filter(|asset| asset.local_state == MediaAssetLocalState::Available)
            .map(|asset| self.0.resolve_local_asset_path(asset))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(json!({
            "jobId": job.job.id,
            "state": job.job.state,
            "modelId": job.job.model_id,
            "providerId": job.job.provider_id,
            "finalCostMicros": job.job.final_cost_micros,
            "files": files,
            "error": job.attempts.last().and_then(|attempt| attempt.error.as_ref())
        }))
    }
}

fn terminal_failure(
    status: &ProviderJobStatus,
    current: MediaJobState,
) -> Option<(MediaJobState, MediaJobAttemptState)> {
    if current == MediaJobState::PostProcessing {
        return (status.raw_status == "expired")
            .then_some((MediaJobState::Expired, MediaJobAttemptState::Succeeded));
    }
    match status.state {
        ProviderJobState::Failed if status.raw_status == "expired" => {
            Some((MediaJobState::Expired, MediaJobAttemptState::Expired))
        }
        ProviderJobState::Failed => Some((MediaJobState::Failed, MediaJobAttemptState::Failed)),
        ProviderJobState::Cancelled => {
            Some((MediaJobState::Cancelled, MediaJobAttemptState::Cancelled))
        }
        _ => None,
    }
}

fn attempt_id(job: &MediaJobSnapshot) -> Result<String, CoreError> {
    job.job
        .current_attempt_id
        .clone()
        .ok_or_else(|| CoreError::Internal("Video job has no active attempt.".into()))
}

fn video_preset(
    model: &str,
    provider: Option<&str>,
) -> Result<&'static crate::video_provider_catalog::VideoProviderPreset, CoreError> {
    settings::selectable_preset(model, provider)?.ok_or_else(|| {
        CoreError::InvalidInput(
            "Choose a supported provider/model pair from the models action.".into(),
        )
    })
}

fn resolve_adapter(
    db: &crate::db::Database,
    model: &str,
    provider: Option<&str>,
    config_id: Option<&str>,
) -> Result<Box<dyn VideoGenerationAdapter>, CoreError> {
    let preset = video_preset(model, provider)?;
    let key = db.video_generation_key(&preset.provider_id, config_id)?;
    build_adapter(&preset.api_style, key.trim())
}

fn recover_adapter(
    db: &crate::db::Database,
    job: &MediaJobSnapshot,
    config_id: Option<&str>,
) -> Result<Box<dyn VideoGenerationAdapter>, CoreError> {
    // Use the original account and API version even when the default changed
    // or the provider subsequently retired the model from the submission catalog.
    let styles: &[&str] = match job.job.provider_id.as_str() {
        "openrouter" => &["openrouter_video_v1"],
        "bytedance" => &["ark_video_v3"],
        "minimax" => &["minimax_video_v1", "minimax_video_v2"],
        "runway" => &["runway_tasks"],
        _ => {
            return Err(CoreError::InvalidInput(
                "Unknown video job provider.".into(),
            ))
        }
    };
    for key in db.video_recovery_keys(&job.job.provider_id, config_id)? {
        for style in styles {
            let adapter = build_adapter(style, key.trim())?;
            if adapter.provider_source() == job.job.provider_source {
                return Ok(adapter);
            }
        }
    }
    Err(CoreError::InvalidInput(
        "Restore the original video provider account to check this job.".into(),
    ))
}

fn build_adapter(style: &str, key: &str) -> Result<Box<dyn VideoGenerationAdapter>, CoreError> {
    let scope = blake3::hash(key.as_bytes()).to_hex();
    Ok(match style {
        "ark_video_v3" => {
            Box::new(ArkVideoAdapter::new(key, scope.as_str()).map_err(provider_error)?)
        }
        "openrouter_video_v1" => {
            Box::new(OpenRouterVideoAdapter::new(key, scope.as_str()).map_err(provider_error)?)
        }
        "minimax_video_v1" => {
            Box::new(MiniMaxHailuoVideoAdapter::new(key, scope.as_str()).map_err(provider_error)?)
        }
        "minimax_video_v2" => {
            Box::new(MiniMaxVideoAdapter::new(key, scope.as_str()).map_err(provider_error)?)
        }
        "runway_tasks" => {
            Box::new(RunwayVideoAdapter::new(key, scope.as_str()).map_err(provider_error)?)
        }
        _ => {
            return Err(CoreError::InvalidInput(
                "Unsupported video transport.".into(),
            ))
        }
    })
}

fn missing(field: &str) -> CoreError {
    CoreError::InvalidInput(format!("Provide {field} for the video action."))
}

fn provider_error(error: crate::media_generation::adapters::NormalizedProviderError) -> CoreError {
    CoreError::InvalidInput(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db::Database, db_executor::DatabaseExecutor};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn configured_video_models_resolve_both_minimax_contracts_and_protect_secrets() {
        let db = Database::open_memory().unwrap();
        let initial = db.video_generation_settings().unwrap();
        assert_eq!(initial.provider_id, "openrouter");
        assert!(initial.accounts.is_empty());
        for (provider, model, style) in [
            ("runway", "gen4.5", "runway_tasks"),
            ("minimax", "MiniMax-H3", "minimax_video_v2"),
            ("minimax", "MiniMax-Hailuo-2.3", "minimax_video_v1"),
            ("bytedance", "doubao-seedance-2-6-261215", "ark_video_v3"),
            ("openrouter", "google/veo-3.1", "openrouter_video_v1"),
        ] {
            let view = db
                .save_video_generation_settings(settings::SaveVideoSettings {
                    provider_id: provider.into(),
                    model_id: model.into(),
                    connection_id: None,
                    api_key: Some("video-fixture-key".into()),
                })
                .unwrap();
            assert!(!serde_json::to_string(&view)
                .unwrap()
                .contains("video-fixture-key"));
            let expected = build_adapter(style, "video-fixture-key").unwrap();
            let actual = resolve_adapter(&db, model, Some(provider), None).unwrap();
            assert_eq!(actual.provider_source(), expected.provider_source());
            assert!(actual
                .get_capabilities()
                .iter()
                .any(|m| m.model_id == model));
            assert_eq!(
                db.video_generation_defaults().unwrap(),
                (provider.into(), Some(model.into()))
            );
        }
        assert!(resolve_adapter(&db, "MiniMax-H3", Some("runway"), None).is_err());
        for (provider, model) in [
            ("openrouter", "doubao-seedance-2-6-261215"),
            ("bytedance", "bytedance/seedance-2.6"),
            ("bytedance", "seedance2_6"),
        ] {
            assert!(resolve_adapter(&db, model, Some(provider), None).is_err());
        }
        let stored: String = db
            .conn()
            .query_row(
                "SELECT value FROM app_config WHERE key='video_generation_routes'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!stored.contains("video-fixture-key"));
        let retired = "alibaba/wan-2.6";
        db.conn().execute(
            "UPDATE app_config SET value=json_set(value,'$.models.openrouter',?1) WHERE key='video_generation_routes'",
            [retired],
        ).unwrap();
        assert_eq!(
            db.video_generation_settings().unwrap().models["openrouter"],
            retired
        );
        assert_eq!(
            db.video_generation_defaults().unwrap(),
            ("openrouter".into(), None)
        );
        assert_eq!(db.video_provider_default_model("openrouter").unwrap(), None);
        db.conn().execute("INSERT INTO agent_configs(id,name,provider,api_key,base_url,model,is_default) VALUES ('private','private','openrouter','secret','https://other.example/v1','test',0)",[]).unwrap();
        assert!(db
            .video_generation_key("openrouter", Some("private"))
            .is_err());
    }

    #[tokio::test]
    async fn approved_video_job_is_submitted_once_and_recovers_output() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base =
            url::Url::parse(&format!("http://{}/api/v1", listener.local_addr().unwrap())).unwrap();
        let server = tokio::spawn(async move {
            for (request_line, status, mime, body) in [
                (
                    "POST /api/v1/videos",
                    "202 Accepted",
                    "application/json",
                    br#"{"id":"local-test","status":"pending"}"#.as_slice(),
                ),
                (
                    "GET /api/v1/videos/local-test",
                    "200 OK",
                    "application/json",
                    br#"{"id":"local-test","status":"completed","usage":{"cost":0.125}}"#
                        .as_slice(),
                ),
                (
                    "GET /api/v1/videos/local-test/content?index=0",
                    "200 OK",
                    "video/mp4",
                    b"\0\0\0\x18ftypmp42\0\0\0\0".as_slice(),
                ),
                (
                    "POST /api/v1/videos",
                    "202 Accepted",
                    "application/json",
                    br#"{"id":"next-sample","status":"pending"}"#.as_slice(),
                ),
                (
                    "POST /api/v1/videos",
                    "202 Accepted",
                    "application/json",
                    br#"{"id":"next-turn","status":"pending"}"#.as_slice(),
                ),
            ] {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut header = Vec::new();
                while !header.ends_with(b"\r\n\r\n") {
                    header.push(stream.read_u8().await.unwrap());
                }
                let header = String::from_utf8(header).unwrap();
                assert!(header.starts_with(&format!("{request_line} ")), "{header}");
                let content_length = header
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")?
                            .trim()
                            .parse::<usize>()
                            .ok()
                    })
                    .unwrap_or(0);
                if content_length > 0 {
                    let mut data = vec![0; content_length];
                    stream.read_exact(&mut data).await.unwrap();
                    let request: Value = serde_json::from_slice(&data).unwrap();
                    assert_eq!(request["model"], "google/veo-3.1");
                }
                stream.write_all(format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()
                ).as_bytes()).await.unwrap();
                stream.write_all(body).await.unwrap();
            }
        });
        let db = Database::open_memory().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let runtime = MediaGenerationRuntime::with_asset_store(
            DatabaseExecutor::new(db.clone(), 16).unwrap(),
            MediaGenerationAssetStore::new(directory.path()),
        );
        let tool = GenerateVideoTool(runtime);
        assert!(tool.requires_confirmation(&json!({"action":"submit"})));
        assert!(!tool.requires_confirmation(&json!({"action":"status"})));
        let adapter = OpenRouterVideoAdapter::build("local-key".into(), "scope", base).unwrap();
        let context = ToolExecutionContext::new("call_0", "{}", &db, &[])
            .with_turn_id(Some("turn-1"))
            .with_execution_id("sample-1:0");
        let input = || {
            serde_json::from_value(json!({
                "modelId": "google/veo-3.1", "operation": "text_to_video",
                "prompt": "A paper boat on a lake", "durationSeconds": 8,
                "resolution": "720p", "aspectRatio": "16:9"
            }))
            .unwrap()
        };
        let submitted = tool
            .submit(&adapter, &context, "chat-1", input())
            .await
            .unwrap();
        assert_eq!(submitted["state"], "queued");
        let repeated = tool
            .submit(&adapter, &context, "chat-1", input())
            .await
            .unwrap();
        assert_eq!(submitted["jobId"], repeated["jobId"]);
        let id = submitted["jobId"].as_str().unwrap();
        assert!(tool.status(&adapter, "chat-2", id).await.is_err());
        let completed = tool.status(&adapter, "chat-1", id).await.unwrap();
        assert_eq!(completed["state"], "completed");
        assert_eq!(completed["finalCostMicros"], 125_000);
        assert!(std::path::Path::new(completed["files"][0].as_str().unwrap()).is_file());
        assert_eq!(
            tool.status(&adapter, "chat-1", id).await.unwrap()["state"],
            "completed"
        );
        let next_sample = ToolExecutionContext::new("call_0", "{}", &db, &[])
            .with_turn_id(Some("turn-1"))
            .with_execution_id("sample-2:0");
        let regenerated = tool
            .submit(&adapter, &next_sample, "chat-1", input())
            .await
            .unwrap();
        assert_ne!(regenerated["jobId"], submitted["jobId"]);
        let next_turn = ToolExecutionContext::new("call_0", "{}", &db, &[])
            .with_turn_id(Some("turn-2"))
            .with_execution_id("sample-3:0");
        let later = tool
            .submit(&adapter, &next_turn, "chat-1", input())
            .await
            .unwrap();
        assert_ne!(later["jobId"], regenerated["jobId"]);
        assert_ne!(later["jobId"], submitted["jobId"]);
        let unscoped = ToolExecutionContext::new("call_0", "{}", &db, &[]);
        assert!(tool
            .submit(&adapter, &unscoped, "chat-1", input())
            .await
            .is_err());
        server.await.unwrap();
    }
}
