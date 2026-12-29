//! GenerateImageTool — raster generation and reference editing through configured providers.

mod edit;
pub use edit::{current_image_edit, ImageEditInputs, GUIDE_INSTRUCTION};

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

mod generated_svg;

/// Verifies a generated vector before a native preview or export.
pub fn validate_generated_svg(bytes: &[u8]) -> Result<(), CoreError> {
    generated_svg::validate(bytes)
}

use async_trait::async_trait;
use base64::{
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD},
    Engine as _,
};
use reqwest::header::CONTENT_TYPE;
use reqwest::Url;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::error::CoreError;
use crate::plugins::image_generation::{
    ImageGenerationRequest, ImageProvider, ResolvedImageConfig,
};

use super::{Tool, ToolDef, ToolResult};

static DEF: OnceLock<ToolDef> = OnceLock::new();
const DEF_JSON: &str = include_str!("../../prompts/tools/generate_image.json");

pub struct GenerateImageTool;

/// The original file must fit the same budget used by desktop preview and export.
pub const GENERATED_IMAGE_MAX_BYTES: usize = 50 * 1024 * 1024;
pub const GENERATED_IMAGE_MAX_BASE64_BYTES: usize = GENERATED_IMAGE_MAX_BYTES.div_ceil(3) * 4;
const MAX_IMAGE_JSON_BYTES: usize = GENERATED_IMAGE_MAX_BASE64_BYTES + 1024 * 1024;

/// Import only the bounded inline image returned by the official Codex runtime.
/// Upstream saved paths are never read or trusted as Nexa artifacts.
pub fn codex_subscription_image_result(
    call_id: &str,
    prompt: &str,
    encoded: &str,
    revised_prompt: Option<&str>,
    filename: Option<&str>,
) -> Result<ToolResult, CoreError> {
    const MAX_BYTES: usize = 32 * 1024 * 1024;
    if encoded.len() > MAX_BYTES.div_ceil(3) * 4 + 128 {
        return Err(CoreError::InvalidInput(
            "Codex image exceeds the preview size limit".into(),
        ));
    }
    let bytes = decode_base64_image(encoded, "Codex subscription")?;
    if bytes.len() > MAX_BYTES || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(CoreError::InvalidInput(
            "Codex returned an invalid PNG preview".into(),
        ));
    }
    let args: GenerateImageArgs =
        serde_json::from_value(json!({"prompt":prompt,"filename":filename}))
            .map_err(|e| CoreError::InvalidInput(e.to_string()))?;
    let (path, suggested_filename) = resolve_preview_path(&args, "png")?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, &bytes)?;
    Ok(ToolResult {
        call_id: call_id.into(), content: "Image generated with the signed-in ChatGPT/Codex subscription. Ready for preview; not saved to the workspace.".into(), is_error:false,
        artifacts:Some(json!({"kind":"generatedImage","provider":"openai_codex","model":"codex-image-generation","path":path,"previewPath":path,"suggestedFilename":suggested_filename,"mediaType":"image/png","bytes":bytes.len(),"saved":false,"transient":true,"prompt":prompt,"requestedPrompt":prompt,"effectivePrompt":revised_prompt,"promptRewriteObservable":revised_prompt.is_some(),"promptIntegrity":match revised_prompt {Some(effective) if effective.trim() == prompt.trim() => "unchanged", Some(_) => "revised", None => "unobservable"}})),
    })
}

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum ImagePromptMode {
    #[default]
    Verbatim,
    AgentRefined,
    ProviderEnhanced,
}

impl ImagePromptMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Verbatim => "verbatim",
            Self::AgentRefined => "agent_refined",
            Self::ProviderEnhanced => "provider_enhanced",
        }
    }

    fn provider_enhancement_enabled(self) -> bool {
        matches!(self, Self::ProviderEnhanced)
    }
}

#[derive(Debug, Deserialize)]
struct GenerateImageArgs {
    prompt: String,
    #[serde(default)]
    edit_current_image: bool,
    #[serde(skip)]
    input_mask: Option<String>,
    #[serde(skip)]
    input_guide: Option<String>,
    #[serde(default)]
    reference_image_paths: Vec<String>,
    /// Host-resolved bytes only; callers cannot inject remote URLs or bypass path scope.
    #[serde(skip)]
    input_references: Vec<String>,
    #[serde(default, alias = "promptMode")]
    prompt_mode: Option<ImagePromptMode>,
    #[serde(default, alias = "promptExtend")]
    prompt_extend: Option<bool>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default, alias = "apiStyle")]
    api_style: Option<String>,
    #[serde(default, alias = "providerConfigId")]
    provider_config_id: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    size: Option<String>,
    #[serde(default)]
    quality: Option<String>,
    #[serde(default, alias = "aspectRatio")]
    aspect_ratio: Option<String>,
    #[serde(default)]
    resolution: Option<String>,
    #[serde(default, alias = "outputCompression")]
    output_compression: Option<u8>,
    #[serde(default)]
    background: Option<String>,
    #[serde(default, alias = "outputFormat")]
    output_format: Option<String>,
    #[serde(default, alias = "negativePrompt")]
    negative_prompt: Option<String>,
    #[serde(default)]
    watermark: Option<bool>,
    #[serde(default)]
    filename: Option<String>,
}

impl GenerateImageArgs {
    fn effective_prompt_mode(&self) -> ImagePromptMode {
        self.prompt_mode.unwrap_or_else(|| {
            if self.prompt_extend == Some(true) {
                ImagePromptMode::ProviderEnhanced
            } else {
                ImagePromptMode::Verbatim
            }
        })
    }

    fn runtime_request(&self) -> ImageGenerationRequest<'_> {
        ImageGenerationRequest {
            provider_config_id: self.provider_config_id.as_deref(),
            provider: self.provider.as_deref(),
            api_style: self.api_style.as_deref(),
            model: self.model.as_deref(),
            output_format: self.output_format.as_deref(),
        }
    }
}

#[derive(Debug)]
struct GeneratedImage {
    bytes: Vec<u8>,
    media_type: String,
    provider_image_url: Option<String>,
    usage: Option<Value>,
    revised_prompt: Option<String>,
}

#[async_trait]
impl Tool for GenerateImageTool {
    fn name(&self) -> &str {
        "generate_image"
    }

    fn description(&self) -> &str {
        &ToolDef::from_json(&DEF, DEF_JSON).description
    }

    fn parameters_schema(&self) -> serde_json::Value {
        ToolDef::from_json(&DEF, DEF_JSON).parameters.clone()
    }

    fn requires_confirmation(&self, args: &Value) -> bool {
        args["edit_current_image"] == true
            || args["reference_image_paths"]
                .as_array()
                .is_some_and(|paths| !paths.is_empty())
    }

    fn confirmation_message(&self, args: &Value) -> Option<String> {
        self.requires_confirmation(args).then(|| "Send the selected local reference images to the configured image provider for editing. Text redaction cannot remove content from these pixels. File access remains limited to the authorized scope.".into())
    }

    async fn execute(
        &self,
        context: crate::tools::ToolExecutionContext<'_>,
    ) -> Result<ToolResult, CoreError> {
        let crate::tools::ToolExecutionContext {
            call_id,
            arguments,
            db,
            source_scope: _source_scope,
            ..
        } = context;
        let mut args: GenerateImageArgs = serde_json::from_str(arguments).map_err(|e| {
            CoreError::InvalidInput(format!("Invalid generate_image arguments: {e}"))
        })?;

        if db.load_app_config()?.image_generation.source
            == crate::app_settings::ImageGenerationSource::Subscription
        {
            return Err(CoreError::InvalidInput("Subscription image generation requires the desktop Codex runtime. No API request was sent.".into()));
        }

        if args.prompt.trim().is_empty() {
            return Ok(error_result(call_id, "Image prompt cannot be empty."));
        }
        if args.prompt.chars().count() > 32_000 {
            return Ok(error_result(
                call_id,
                "Image prompt is too long; keep it under 32000 characters.",
            ));
        }

        let runtime =
            crate::plugins::image_generation::resolve_runtime(db, &args.runtime_request())?;
        validate_image_options(
            &runtime.config,
            &args,
            &runtime.model,
            runtime.provider,
            runtime.output_format,
        )?;
        let requested_prompt = args.prompt.clone();
        if args.edit_current_image {
            if !args.reference_image_paths.is_empty() {
                return Err(CoreError::InvalidInput(
                    "Use either the current image edit or reference paths".into(),
                ));
            }
            let input = current_image_edit(&context)?;
            args.input_references = vec![input.original];
            args.input_mask = Some(input.mask);
            args.input_guide = Some(input.guide);
        } else if !args.reference_image_paths.is_empty() {
            args.input_references = load_reference_images(&context, &args.reference_image_paths)?;
        }
        if !args.input_references.is_empty() {
            let openrouter = runtime.config.api_style.as_deref() == Some("openrouter_images");
            let native_mask = runtime.provider == ImageProvider::OpenAi
                && !openrouter
                && is_gpt_image(&runtime.model);
            let muse_edit = runtime.provider == ImageProvider::OpenAi
                && is_meta_image_endpoint(&runtime.config)
                && runtime.model == "muse-image-2.0";
            if !openrouter
                && !muse_edit
                && !native_mask
                && runtime.provider != ImageProvider::Google
                && runtime.provider != ImageProvider::Xai
                && runtime.provider != ImageProvider::Qwen
            {
                return Err(CoreError::InvalidInput("This image route does not support editing. Select GPT Image, Muse Image 2, Gemini, Qwen Image 2.1/3.0, xAI, or a compatible OpenRouter image model in Settings.".into()));
            }
            if !native_mask {
                if let Some(guide) = args.input_guide.take() {
                    args.input_references.push(guide);
                    args.prompt = format!("{}\n\n{}", args.prompt, GUIDE_INSTRUCTION);
                }
                args.input_mask = None;
            }
            if muse_edit && args.input_references.len() > 10 {
                return Err(CoreError::InvalidInput(
                    "Muse Image 2 accepts at most ten input images.".into(),
                ));
            }
            if runtime.provider == ImageProvider::Qwen {
                validate_qwen_references(&runtime.model, &args.input_references)?;
            }
        }
        let prompt_mode = args.effective_prompt_mode();
        let provider_enhancement_requested = prompt_mode.provider_enhancement_enabled();
        let provider_enhancement_supported = supports_explicit_prompt_enhancement(runtime.provider)
            && !is_wan27_image(&runtime.model);
        let provider_enhancement_applied =
            provider_enhancement_requested && provider_enhancement_supported;
        if runtime.config.api_key.trim().is_empty() {
            return Ok(error_result(
                call_id,
                "The image generation provider has no API key.",
            ));
        }

        let client = reqwest::Client::builder()
            .user_agent(crate::USER_AGENT)
            .timeout(Duration::from_secs(180))
            .build()
            .map_err(|e| CoreError::InvalidInput(format!("Failed to build HTTP client: {e}")))?;

        let generated = match runtime.provider {
            ImageProvider::OpenAi | ImageProvider::Xai => {
                generate_openai_image(
                    &client,
                    &runtime.config,
                    &args,
                    &runtime.model,
                    runtime.output_format,
                    runtime.provider,
                )
                .await?
            }
            ImageProvider::Google => {
                generate_google_image(&client, &runtime.config, &args, &runtime.model).await?
            }
            ImageProvider::Qwen => {
                generate_qwen_image(&client, &runtime.config, &args, &runtime.model).await?
            }
        };

        if runtime.output_format == "svg" {
            validate_generated_svg(&generated.bytes)?;
        } else if generated.media_type == "image/svg+xml" {
            return Err(CoreError::Parse(
                "Image provider returned unexpected SVG.".into(),
            ));
        }
        let media_type = if runtime.output_format == "svg" {
            "image/svg+xml".to_string()
        } else if generated.media_type.trim().is_empty() {
            media_type_for_format(runtime.output_format).to_string()
        } else {
            generated.media_type.clone()
        };
        let extension = extension_for_media_type(&media_type)
            .unwrap_or_else(|| extension_for_format(runtime.output_format).to_string());
        let (preview_path, suggested_filename) = resolve_preview_path(&args, &extension)?;
        if let Some(parent) = preview_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&preview_path, &generated.bytes)?;

        let size_bytes = generated.bytes.len();
        let effective_prompt = generated.revised_prompt.as_deref();
        let prompt_integrity = match effective_prompt {
            Some(effective) if effective == args.prompt => "exact",
            Some(_) => "revised",
            None => "unknown",
        };
        let mut warnings = Vec::new();
        if prompt_mode == ImagePromptMode::Verbatim && prompt_integrity == "revised" {
            warnings.push("the provider reported a revised prompt; the requested prompt remains preserved in preview metadata");
        }
        if provider_enhancement_requested && !provider_enhancement_supported {
            warnings.push("the selected provider adapter has no controllable prompt enhancer, so Nexa submitted the base prompt unchanged");
        }
        let warning_text = if warnings.is_empty() {
            String::new()
        } else {
            format!("\nWarning: {}.", warnings.join("; "))
        };
        Ok(ToolResult {
            call_id: call_id.to_string(),
            content: format!(
                "Generated image ready for preview. It has not been saved to the workspace.\nProvider: {}\nModel: {}\nSize: {} bytes{}",
                runtime.provider_name,
                runtime.model,
                size_bytes,
                warning_text,
            ),
            is_error: false,
            artifacts: Some(json!({
                "kind": "generatedImage",
                "provider": runtime.provider_name,
                "model": runtime.model,
                "path": preview_path.to_string_lossy(),
                "previewPath": preview_path.to_string_lossy(),
                "suggestedFilename": suggested_filename,
                "mediaType": media_type,
                "bytes": size_bytes,
                "saved": false,
                "transient": true,
                "prompt": args.prompt.as_str(),
                "requestedPrompt": requested_prompt,
                "submittedPrompt": args.prompt.as_str(),
                "editMode": if args.edit_current_image { Some(if args.input_mask.is_some() { "mask" } else { "reference_guide" }) } else { None },
                "promptMode": prompt_mode.as_str(),
                "effectivePrompt": effective_prompt,
                "providerPromptEnhancementRequested": provider_enhancement_requested,
                "providerPromptEnhancementSupported": provider_enhancement_supported,
                "providerPromptEnhanced": provider_enhancement_applied,
                "promptRewriteObservable": effective_prompt.is_some(),
                "promptIntegrity": prompt_integrity,
                "revisedPrompt": effective_prompt,
                "providerImageUrl": generated.provider_image_url,
                "usage": generated.usage,
            })),
        })
    }
}

fn error_result(call_id: &str, message: impl Into<String>) -> ToolResult {
    ToolResult {
        call_id: call_id.to_string(),
        content: message.into(),
        is_error: true,
        artifacts: None,
    }
}

fn selected_text(arg: Option<&str>, configured: Option<&str>, fallback: &str) -> String {
    selected_optional(arg, configured)
        .map(str::to_string)
        .unwrap_or_else(|| fallback.to_string())
}

fn selected_optional<'a>(arg: Option<&'a str>, configured: Option<&'a str>) -> Option<&'a str> {
    [arg, configured]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|value| !value.is_empty())
}

fn selected_image_quality<'a>(
    config: &'a ResolvedImageConfig,
    args: &'a GenerateImageArgs,
    model: &str,
) -> Option<&'a str> {
    let configured = config
        .model
        .as_deref()
        .is_none_or(|configured| configured.trim() == model.trim())
        .then_some(config.quality.as_deref())
        .flatten();
    // Older GLM Image presets saved standard, which the official model rejects.
    let configured = configured.filter(|quality| {
        !(config.provider == "zhipu" && model == "glm-image" && *quality == "standard")
    });
    selected_optional(args.quality.as_deref(), configured)
}

fn selected_image_size(
    config: &ResolvedImageConfig,
    args: &GenerateImageArgs,
    model: &str,
) -> String {
    selected_text(
        args.size.as_deref(),
        configured_image_size(config, model),
        "1024x1024",
    )
}

fn configured_image_size<'a>(config: &'a ResolvedImageConfig, model: &str) -> Option<&'a str> {
    config.size.as_deref().filter(|_| {
        config
            .model
            .as_deref()
            .is_none_or(|configured| configured.trim() == model.trim())
    })
}

fn supports_explicit_prompt_enhancement(provider: ImageProvider) -> bool {
    matches!(provider, ImageProvider::Qwen)
}

fn is_wan27_image(model: &str) -> bool {
    matches!(model, "wan2.7-image" | "wan2.7-image-pro")
}

fn validate_qwen_references(model: &str, references: &[String]) -> Result<(), CoreError> {
    let limit = match model {
        "qwen-image-3.0" | "qwen-image-3.0-pro" => 3,
        "qwen-image-2.1-pro" | "qwen-image-2.1-turbo" => 10,
        _ => {
            return Err(CoreError::InvalidInput(
                "Choose Qwen Image 2.1 or 3.0 for editing on this route.".into(),
            ))
        }
    };
    // The optional guide is a separate image in the provider's count.
    if references.len() > limit {
        return Err(CoreError::InvalidInput(format!(
            "{model} accepts up to {limit} input images including the edit guide."
        )));
    }
    for reference in references {
        let invalid = || {
            CoreError::InvalidInput("Qwen Image requires local raster images up to 10 MB, 8000px per side and a 10:1 aspect ratio.".into())
        };
        let (_, data) = parse_image_data_url(reference).ok_or_else(invalid)?;
        let bytes = STANDARD.decode(data).map_err(|_| invalid())?;
        if bytes.len() > 10 * 1024 * 1024 {
            return Err(invalid());
        }
        let (width, height) = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|_| invalid())?
            .into_dimensions()
            .map_err(|_| invalid())?;
        if width.min(height) == 0
            || width.max(height) > 8000
            || width.max(height) > width.min(height) * 10
        {
            return Err(invalid());
        }
    }
    Ok(())
}

fn google_image_config(size: Option<&str>) -> Option<Value> {
    let size = size.map(str::trim).filter(|value| !value.is_empty())?;
    let mut object = serde_json::Map::new();

    for part in size
        .split('|')
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        if part.contains(':') {
            object.insert("aspectRatio".to_string(), json!(part));
        } else if matches!(part.to_ascii_uppercase().as_str(), "1K" | "2K" | "4K") {
            object.insert("imageSize".to_string(), json!(part.to_ascii_uppercase()));
        }
    }

    if object.is_empty() {
        None
    } else {
        Some(Value::Object(object))
    }
}

fn build_google_image_body(
    args: &GenerateImageArgs,
    configured_size: Option<&str>,
    base_url: Option<&str>,
) -> Value {
    let mut generation_config = json!({
        "responseModalities": ["TEXT", "IMAGE"]
    });
    if let Some(image_config) = google_image_config(args.size.as_deref().or(configured_size)) {
        generation_config["imageConfig"] = image_config;
    }
    let mut body = json!({
        "contents": [{
            "parts": [{ "text": args.prompt.as_str() }]
        }],
        "generationConfig": generation_config
    });
    if let Some(parts) = body
        .pointer_mut("/contents/0/parts")
        .and_then(Value::as_array_mut)
    {
        for reference in &args.input_references {
            if let Some((mime, data)) = parse_image_data_url(reference) {
                parts.push(json!({"inlineData":{"mimeType":mime,"data":data}}));
            }
        }
    }
    if crate::llm::provider_boundary::is_google_public_endpoint(
        crate::llm::ProviderType::Google,
        base_url,
    ) {
        body["store"] = json!(false);
    }
    body
}

/// Keep editing inputs byte-identical. These are Nexa resource limits, not
/// provider claims; full decode rejects malformed images before disclosure.
fn load_reference_images(
    context: &super::ToolExecutionContext<'_>,
    paths: &[String],
) -> Result<Vec<String>, CoreError> {
    use std::io::Read;
    const MAX_TOTAL_BYTES: usize = 32 * 1024 * 1024;
    if paths.len() > 16 {
        return Err(CoreError::InvalidInput(
            "At most 16 reference images are allowed; the selected model may allow fewer.".into(),
        ));
    }
    let mut total = 0usize;
    paths
        .iter()
        .map(|path| {
            let path = super::resolve_agent_file_path(context, Path::new(path))?;
            let mut bytes = Vec::new();
            std::fs::File::open(path)?
                .take((crate::media::MAX_IMAGE_SIZE + 1) as u64)
                .read_to_end(&mut bytes)?;
            total = total.saturating_add(bytes.len());
            if bytes.len() > crate::media::MAX_IMAGE_SIZE || total > MAX_TOTAL_BYTES {
                return Err(CoreError::InvalidInput(
                    "Nexa reference image limits are 12 MiB per image and 32 MiB total.".into(),
                ));
            }
            let format = image::guess_format(&bytes)
                .map_err(|e| CoreError::InvalidInput(format!("Invalid reference image: {e}")))?;
            if !matches!(
                format,
                image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP
            ) {
                return Err(CoreError::InvalidInput(
                    "Reference images must be PNG, JPEG or WebP.".into(),
                ));
            }
            let limits = || {
                let mut limits = image::Limits::default();
                limits.max_image_width = Some(crate::media::MAX_BROWSER_NATIVE_CAPTURE_EDGE);
                limits.max_image_height = Some(crate::media::MAX_BROWSER_NATIVE_CAPTURE_EDGE);
                limits.max_alloc = Some(crate::media::MAX_BROWSER_NATIVE_CAPTURE_PIXELS * 8);
                limits
            };
            let mut reader = image::ImageReader::with_format(std::io::Cursor::new(&bytes), format);
            reader.limits(limits());
            let (width, height) = reader.into_dimensions().map_err(|e| {
                CoreError::InvalidInput(format!("Invalid reference dimensions: {e}"))
            })?;
            crate::media::validate_browser_capture_dimensions(width, height)?;
            let mut reader = image::ImageReader::with_format(std::io::Cursor::new(&bytes), format);
            reader.limits(limits());
            reader
                .decode()
                .map_err(|e| CoreError::InvalidInput(format!("Invalid reference pixels: {e}")))?;
            Ok(format!(
                "data:{};base64,{}",
                format.to_mime_type(),
                STANDARD.encode(bytes)
            ))
        })
        .collect()
}

async fn generate_openai_image(
    client: &reqwest::Client,
    config: &ResolvedImageConfig,
    args: &GenerateImageArgs,
    model: &str,
    output_format: &str,
    provider: ImageProvider,
) -> Result<GeneratedImage, CoreError> {
    let is_xai = provider == ImageProvider::Xai;
    let openrouter = config.api_style.as_deref() == Some("openrouter_images");
    let provider_label = if openrouter {
        "OpenRouter image API"
    } else if is_xai {
        "xAI image API"
    } else {
        "OpenAI image API"
    };
    let base_url = config.endpoint(provider);
    let base = base_url.trim_end_matches('/');
    let url = if openrouter {
        format!("{base}/images")
    } else if !args.input_references.is_empty() {
        format!("{base}/images/edits")
    } else {
        format!("{base}/images/generations")
    };
    let mut body = if openrouter {
        let catalog = crate::openrouter_images::cached_models().await.ok();
        let models = catalog
            .as_deref()
            .unwrap_or(crate::openrouter_images::bundled_models());
        let descriptor = models.iter().find(|candidate| candidate.id == model)
            .ok_or_else(|| CoreError::InvalidInput("This OpenRouter image model is unavailable. Refresh the image catalog in Settings.".into()))?;
        let mut body = crate::openrouter_images::generation_body(
            descriptor,
            &args.prompt,
            selected_optional(args.size.as_deref(), configured_image_size(config, model)),
            selected_image_quality(config, args, model),
            output_format,
        )?;
        crate::openrouter_images::set_reference_images(
            &mut body,
            descriptor,
            &args.input_references,
        )?;
        for (name, value) in [
            ("aspect_ratio", args.aspect_ratio.as_ref().map(|v| json!(v))),
            ("resolution", args.resolution.as_ref().map(|v| json!(v))),
            ("background", args.background.as_ref().map(|v| json!(v))),
            (
                "output_compression",
                args.output_compression.map(|v| json!(v)),
            ),
        ] {
            if let Some(value) = value {
                crate::openrouter_images::set_parameter(&mut body, descriptor, name, value)?;
            }
        }
        body
    } else if is_xai {
        build_xai_images_body(config, args, model)?
    } else {
        build_openai_images_body(config, args, model, output_format)
    };

    if !openrouter && !args.input_references.is_empty() {
        if is_xai {
            body["images"] = json!(args
                .input_references
                .iter()
                .map(|url| json!({"url":url,"type":"image_url"}))
                .collect::<Vec<_>>());
        } else {
            body["images"] = json!(args
                .input_references
                .iter()
                .map(|url| json!({"image_url":url}))
                .collect::<Vec<_>>());
            if let Some(mask) = &args.input_mask {
                body["mask"] = json!({"image_url":mask});
            }
        }
    }

    let response = client
        .post(url)
        .bearer_auth(config.api_key.trim())
        .json(&body)
        .send()
        .await
        .map_err(|error| image_request_error(provider_label, error))?;

    let (content_type, bytes) =
        read_provider_body(response, provider_label, config.api_key.trim()).await?;

    if let Some(media_type) = image_media_type_from_content_type(&content_type) {
        return Ok(GeneratedImage {
            bytes,
            media_type,
            provider_image_url: None,
            usage: None,
            revised_prompt: None,
        });
    }

    let value = parse_json_body(provider_label, &bytes)?;
    drop(bytes);
    let parsed = parse_openai_image_response(&value, output_format)?;
    if output_format == "svg" && !matches!(&parsed.payload, ImagePayload::Base64(_)) {
        return Err(CoreError::Parse(
            "Expected inline SVG from the image provider.".into(),
        ));
    }
    let materialized =
        materialize_image_payload(client, &parsed.payload, &parsed.media_type, provider_label)
            .await?;
    Ok(GeneratedImage {
        bytes: materialized.bytes,
        media_type: materialized.media_type,
        provider_image_url: materialized.provider_image_url,
        usage: parsed.usage,
        revised_prompt: parsed.revised_prompt,
    })
}

fn build_openai_images_body(
    config: &ResolvedImageConfig,
    args: &GenerateImageArgs,
    model: &str,
    output_format: &str,
) -> Value {
    let mut body = json!({
        "model": model,
        "prompt": args.prompt.as_str(),
        "n": 1,
        "size": selected_image_size(config, args, model),
    });

    if is_meta_image_endpoint(config) {
        body["output_format"] = json!(output_format);
        return body;
    }

    if should_send_openai_output_format(config, model) {
        body["output_format"] = json!(output_format);
        if let Some(compression) = args.output_compression {
            body["output_compression"] = json!(compression);
        }
    } else if is_dalle_model(model) {
        body["response_format"] = json!("b64_json");
    }

    if let Some(quality) = selected_image_quality(config, args, model) {
        body["quality"] = json!(quality);
    }
    if !is_dalle_model(model) {
        if let Some(background) = args
            .background
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            body["background"] = json!(background);
        }
    }
    body
}

fn is_meta_image_endpoint(config: &ResolvedImageConfig) -> bool {
    config
        .base_url
        .as_deref()
        .and_then(|base| Url::parse(base).ok())
        .is_some_and(|url| {
            url.scheme() == "https"
                && url.host_str() == Some("api.meta.ai")
                && url.port_or_known_default() == Some(443)
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
                && url.path().trim_end_matches('/') == "/v1"
        })
}

fn is_gpt_image(model: &str) -> bool {
    model.starts_with("gpt-image-") || model == "chatgpt-image-latest"
}

fn supports_gpt_image_extended_quality(model: &str) -> bool {
    matches!(
        model,
        "gpt-image-2.5-flare"
            | "gpt-image-2.5-sunburst"
            | "gpt-image-2.5-flare-2026-09-08"
            | "gpt-image-2.5-sunburst-2026-09-08"
            | "gpt-image-2.6-flare"
            | "gpt-image-2.6-sunburst"
    )
}

fn validate_image_options(
    config: &ResolvedImageConfig,
    args: &GenerateImageArgs,
    model: &str,
    provider: ImageProvider,
    output_format: &str,
) -> Result<(), CoreError> {
    let invalid = |message: &str| CoreError::InvalidInput(message.to_string());
    let dimensions = || {
        let size = selected_image_size(config, args, model);
        let (w, h) = size.split_once('x')?;
        Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))
    };
    if is_meta_image_endpoint(config) {
        if model == "muse-image-2.0"
            && !dimensions().is_some_and(|(w, h)| {
                let (w, h) = (u64::from(w), u64::from(h));
                w.min(h) > 0
                    && w.max(h) <= 4 * w.min(h)
                    && w.max(h) <= 4608000
                    && (262144..=4608000).contains(&(w.div_ceil(16) * h.div_ceil(16) * 256))
            })
        {
            return Err(invalid("Muse Image 2 requires WxH pixels, 1:4 to 4:1, and 262144–4608000 pixels after rounding each edge up to 16."));
        }
        if args
            .background
            .as_deref()
            .is_some_and(|background| background != "auto" && background != "opaque")
        {
            return Err(invalid("Meta Muse Image supports opaque backgrounds only."));
        }
        if args.quality.is_some() || args.output_compression.is_some() {
            return Err(invalid(
                "Meta Muse Image does not accept quality or output_compression.",
            ));
        }
        if !matches!(output_format, "png" | "jpeg" | "webp") {
            return Err(invalid(
                "Meta Muse Image supports png, jpeg and webp output.",
            ));
        }
        return Ok(());
    }
    if config.provider == "zhipu" && model == "glm-image" {
        if args
            .quality
            .as_deref()
            .is_some_and(|quality| quality != "hd")
        {
            return Err(invalid("GLM Image accepts hd quality only."));
        }
        if args.prompt.chars().count() > 1000 {
            return Err(invalid(
                "GLM Image prompts must contain at most 1000 characters.",
            ));
        }
        if !dimensions().is_some_and(|(w, h)| {
            [w, h]
                .iter()
                .all(|d| (512..=2048).contains(d) && d.is_multiple_of(32))
        }) {
            return Err(invalid(
                "GLM Image requires WxH dimensions, each 512–2048 pixels and a multiple of 32.",
            ));
        }
    }
    let wan27 = is_wan27_image(model);
    let qwen21 = matches!(model, "qwen-image-2.1-pro" | "qwen-image-2.1-turbo");
    if provider == ImageProvider::Qwen
        && (wan27 || qwen21 || matches!(model, "qwen-image-3.0" | "qwen-image-3.0-pro"))
    {
        if (wan27 || qwen21)
            && args
                .negative_prompt
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
        {
            return Err(invalid(
                "This DashScope model does not support negative_prompt.",
            ));
        }
        if args
            .background
            .as_deref()
            .is_some_and(|value| value != "auto")
            || args.output_compression.is_some()
        {
            return Err(invalid("Qwen Image does not accept background or output_compression; describe transparency in the prompt."));
        }
        if output_format != "png" {
            return Err(invalid("This Qwen Image model returns PNG images."));
        }
        if let Some(size) =
            selected_optional(args.size.as_deref(), configured_image_size(config, model))
                .filter(|size| *size != "auto")
        {
            let wan_pro = model == "wan2.7-image-pro";
            if wan27 && (matches!(size, "1K" | "2K") || (wan_pro && size == "4K")) {
                return Ok(());
            }
            let min_pixels = if wan27 { 768 * 768 } else { 512 * 512 };
            let max_pixels = if wan_pro { 4096 * 4096 } else { 2048 * 2048 };
            let valid = size
                .split_once(['x', '*'])
                .and_then(|(w, h)| Some((w.parse::<u64>().ok()?, h.parse::<u64>().ok()?)))
                .is_some_and(|(w, h)| {
                    w > 0
                        && h > 0
                        && w.checked_mul(h)
                            .is_some_and(|area| (min_pixels..=max_pixels).contains(&area))
                        && w <= h.saturating_mul(8)
                        && h <= w.saturating_mul(8)
                });
            if !valid {
                return Err(invalid(&format!("This DashScope model requires {min_pixels}-{max_pixels} pixels and an aspect ratio between 1:8 and 8:1.")));
            }
        }
        return Ok(());
    }
    if provider == ImageProvider::Xai {
        build_xai_images_body(config, args, model)?;
        if args
            .background
            .as_deref()
            .is_some_and(|value| value != "auto")
            || args.output_compression.is_some()
        {
            return Err(invalid(
                "xAI image generation does not accept background or output_compression.",
            ));
        }
        return Ok(());
    }
    if !is_gpt_image(model) {
        return Ok(());
    }
    if let Some(quality) = selected_image_quality(config, args, model) {
        let supported = matches!(quality, "auto" | "low" | "medium" | "high")
            || (supports_gpt_image_extended_quality(model) && matches!(quality, "xhigh" | "max"));
        if !supported {
            return Err(invalid(
                "Unsupported GPT Image quality. xhigh and max require GPT Image 2.5 or 2.6.",
            ));
        }
    }
    if args
        .output_compression
        .is_some_and(|compression| compression > 100)
        || (args.output_compression.is_some() && !matches!(output_format, "jpeg" | "webp"))
    {
        return Err(invalid(
            "output_compression must be 0-100 and requires jpeg or webp.",
        ));
    }
    if args.background.as_deref() == Some("transparent") && output_format == "jpeg" {
        return Err(invalid("Transparent backgrounds require png or webp."));
    }
    let size = selected_image_size(config, args, model);
    if matches!(
        model,
        "gpt-image-1.5"
            | "gpt-image-1.5-2025-12-16"
            | "chatgpt-image-latest"
            | "gpt-image-1"
            | "gpt-image-1-mini"
    ) && !matches!(
        size.as_str(),
        "auto" | "1024x1024" | "1024x1536" | "1536x1024"
    ) {
        return Err(invalid(
            "This GPT Image model supports only auto, 1024x1024, 1024x1536 or 1536x1024.",
        ));
    }
    if (supports_gpt_image_extended_quality(model)
        || matches!(model, "gpt-image-2" | "gpt-image-2-2026-04-21"))
        && size != "auto"
    {
        let valid = size
            .split_once('x')
            .and_then(|(width, height)| {
                Some((width.parse::<u64>().ok()?, height.parse::<u64>().ok()?))
            })
            .is_some_and(|(width, height)| {
                width > 0
                    && height > 0
                    && width <= 3840
                    && height <= 3840
                    && width % 16 == 0
                    && height % 16 == 0
                    && width <= height * 3
                    && height <= width * 3
                    && (655_360..=8_294_400).contains(&(width * height))
            });
        if !valid {
            return Err(invalid("GPT Image size must use multiples of 16, at most 3840 per edge, a 1:3 to 3:1 ratio, and 655360-8294400 total pixels."));
        }
    }
    Ok(())
}

fn build_xai_images_body(
    config: &ResolvedImageConfig,
    args: &GenerateImageArgs,
    model: &str,
) -> Result<Value, CoreError> {
    let size = selected_text(
        args.size.as_deref(),
        configured_image_size(config, model),
        "auto|1k",
    );
    let (size_ratio, size_resolution) = size.split_once('|').unwrap_or((&size, "1k"));
    let ratio = args.aspect_ratio.as_deref().unwrap_or(size_ratio).trim();
    let resolution = args
        .resolution
        .as_deref()
        .unwrap_or(size_resolution)
        .trim()
        .to_ascii_lowercase();
    if ![
        "auto", "1:1", "16:9", "9:16", "4:3", "3:4", "3:2", "2:3", "2:1", "1:2", "19.5:9",
        "9:19.5", "20:9", "9:20", "21:9", "5:2",
    ]
    .contains(&ratio)
    {
        return Err(CoreError::InvalidInput(
            "Unsupported xAI aspect ratio. Use size like 16:9|2k or aspect_ratio and resolution."
                .to_string(),
        ));
    }
    if !matches!(resolution.as_str(), "1k" | "2k") {
        return Err(CoreError::InvalidInput(
            "xAI resolution must be 1k or 2k.".to_string(),
        ));
    }
    let mut body = json!({ "model": model, "prompt": args.prompt, "n": 1, "aspect_ratio": ratio, "resolution": resolution, "response_format": "b64_json" });
    if let Some(quality) = selected_image_quality(config, args, model) {
        if model != "grok-imagine-image-2.0" || !matches!(quality, "auto" | "low" | "medium") {
            return Err(CoreError::InvalidInput(
                "xAI quality accepts auto, low or medium on grok-imagine-image-2.0 only."
                    .to_string(),
            ));
        }
        body["quality"] = json!(quality);
    }
    Ok(body)
}

fn should_send_openai_output_format(config: &ResolvedImageConfig, model: &str) -> bool {
    if is_dalle_model(model) {
        return false;
    }
    let haystack = format!(
        "{} {} {} {}",
        config.provider,
        config.api_style.as_deref().unwrap_or(""),
        config.base_url.as_deref().unwrap_or(""),
        model
    )
    .to_lowercase();
    !(haystack.contains("zhipu")
        || haystack.contains("bigmodel")
        || haystack.contains("cogview")
        || haystack.contains("glm-image"))
}

fn is_dalle_model(model: &str) -> bool {
    model.trim().to_lowercase().starts_with("dall-e")
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ImagePayload<'a> {
    Base64(&'a str),
    Url(&'a str),
}

#[derive(Debug, Clone)]
struct ParsedImageResponse<'a> {
    payload: ImagePayload<'a>,
    media_type: String,
    usage: Option<Value>,
    revised_prompt: Option<String>,
}

#[derive(Debug)]
struct MaterializedImage {
    bytes: Vec<u8>,
    media_type: String,
    provider_image_url: Option<String>,
}

fn parse_openai_image_response<'a>(
    value: &'a Value,
    output_format: &str,
) -> Result<ParsedImageResponse<'a>, CoreError> {
    if let Some(item) = value
        .get("data")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
    {
        return parse_openai_image_item(item, value.get("usage").cloned(), value, output_format);
    }

    if let Some(item) = value
        .get("output")
        .and_then(Value::as_array)
        .and_then(|items| {
            items.iter().find(|item| {
                item.get("type").and_then(Value::as_str) == Some("image_generation_call")
            })
        })
    {
        return parse_responses_image_call(item, value.get("usage").cloned(), output_format);
    }

    if value.get("type").and_then(Value::as_str) == Some("response.output_item.done") {
        if let Some(item) = value.get("item") {
            return parse_responses_image_call(item, value.get("usage").cloned(), output_format);
        }
    }

    if matches!(
        value.get("type").and_then(Value::as_str),
        Some("image_generation.completed") | Some("image_edit.completed")
    ) {
        if let Some(b64) = value.get("b64_json").and_then(Value::as_str) {
            return Ok(ParsedImageResponse {
                payload: ImagePayload::Base64(b64),
                media_type: media_type_from_value(value, output_format),
                usage: value.get("usage").cloned(),
                revised_prompt: value
                    .get("revised_prompt")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            });
        }
    }

    if let Some(url) = value
        .pointer("/choices/0/message/images/0/image_url/url")
        .and_then(Value::as_str)
    {
        return Ok(ParsedImageResponse {
            payload: ImagePayload::Url(url),
            media_type: media_type_from_data_url(url)
                .unwrap_or_else(|| media_type_for_format(output_format).to_string()),
            usage: value.get("usage").cloned(),
            revised_prompt: None,
        });
    }

    Err(CoreError::Llm(
        "OpenAI-compatible image response did not include a supported image payload. Expected Images API data[0].b64_json/url, Responses API image_generation_call.result, streaming b64_json, or chat image_url.".into(),
    ))
}

fn parse_openai_image_item<'a>(
    item: &'a Value,
    usage: Option<Value>,
    top_level: &Value,
    output_format: &str,
) -> Result<ParsedImageResponse<'a>, CoreError> {
    let media_type = explicit_media_type_from_value(item)
        .or_else(|| explicit_media_type_from_value(top_level))
        .unwrap_or_else(|| media_type_for_format(output_format).to_string());
    let revised_prompt = item
        .get("revised_prompt")
        .and_then(Value::as_str)
        .map(str::to_string);

    if let Some(b64) = item.get("b64_json").and_then(Value::as_str) {
        return Ok(ParsedImageResponse {
            payload: ImagePayload::Base64(b64),
            media_type,
            usage,
            revised_prompt,
        });
    }
    if let Some(url) = item.get("url").and_then(Value::as_str) {
        return Ok(ParsedImageResponse {
            payload: ImagePayload::Url(url),
            media_type: media_type_from_data_url(url).unwrap_or(media_type),
            usage,
            revised_prompt,
        });
    }

    Err(CoreError::Llm(
        "OpenAI image response data[0] did not include b64_json or url.".into(),
    ))
}

fn parse_responses_image_call<'a>(
    item: &'a Value,
    usage: Option<Value>,
    output_format: &str,
) -> Result<ParsedImageResponse<'a>, CoreError> {
    if item.get("type").and_then(Value::as_str) != Some("image_generation_call") {
        return Err(CoreError::Llm(
            "OpenAI Responses image output item was not an image_generation_call.".into(),
        ));
    }
    let result = item.get("result").and_then(Value::as_str).ok_or_else(|| {
        CoreError::Llm("OpenAI Responses image_generation_call did not include result.".into())
    })?;
    Ok(ParsedImageResponse {
        payload: ImagePayload::Base64(result),
        media_type: media_type_from_value(item, output_format),
        usage,
        revised_prompt: item
            .get("revised_prompt")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

fn media_type_from_value(value: &Value, output_format: &str) -> String {
    explicit_media_type_from_value(value)
        .unwrap_or_else(|| media_type_for_format(output_format).to_string())
}

fn explicit_media_type_from_value(value: &Value) -> Option<String> {
    value
        .get("mime_type")
        .or_else(|| value.get("media_type"))
        .and_then(Value::as_str)
        .filter(|media_type| media_type.starts_with("image/"))
        .map(str::to_string)
        .or_else(|| {
            value
                .get("output_format")
                .and_then(Value::as_str)
                .map(media_type_for_format)
                .map(str::to_string)
        })
}

async fn materialize_image_payload(
    client: &reqwest::Client,
    payload: &ImagePayload<'_>,
    fallback_media_type: &str,
    provider: &str,
) -> Result<MaterializedImage, CoreError> {
    match payload {
        ImagePayload::Base64(b64) => {
            let media_type =
                media_type_from_data_url(b64).unwrap_or_else(|| fallback_media_type.to_string());
            Ok(MaterializedImage {
                bytes: decode_base64_image(b64, provider)?,
                media_type,
                provider_image_url: None,
            })
        }
        ImagePayload::Url(url) => {
            if let Some((media_type, b64)) = parse_image_data_url(url) {
                return Ok(MaterializedImage {
                    bytes: decode_base64_image(b64, provider)?,
                    media_type,
                    provider_image_url: None,
                });
            }
            Ok(MaterializedImage {
                bytes: download_image(client, url).await?,
                media_type: fallback_media_type.to_string(),
                provider_image_url: Some(url.to_string()),
            })
        }
    }
}

async fn generate_google_image(
    client: &reqwest::Client,
    config: &ResolvedImageConfig,
    args: &GenerateImageArgs,
    model: &str,
) -> Result<GeneratedImage, CoreError> {
    let base_url = config.endpoint(ImageProvider::Google);
    let base = base_url.trim_end_matches('/');
    let url = format!("{base}/models/{model}:generateContent");
    let body = build_google_image_body(args, configured_image_size(config, model), Some(base));

    let response = client
        .post(url)
        .header("x-goog-api-key", config.api_key.trim())
        .json(&body)
        .send()
        .await
        .map_err(|error| image_request_error("Google image", error))?;
    let value =
        read_provider_json(response, "Google Gemini image API", config.api_key.trim()).await?;

    let parts = value
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|candidate| candidate.get("content"))
        .and_then(|content| content.get("parts"))
        .and_then(Value::as_array)
        .ok_or_else(|| {
            CoreError::Llm(
                "Google image response did not include candidates[0].content.parts.".into(),
            )
        })?;

    for part in parts {
        let inline = part.get("inlineData").or_else(|| part.get("inline_data"));
        if let Some(inline) = inline {
            let data = inline.get("data").and_then(Value::as_str).ok_or_else(|| {
                CoreError::Llm("Google image inlineData was missing data.".into())
            })?;
            let media_type = inline
                .get("mimeType")
                .or_else(|| inline.get("mime_type"))
                .and_then(Value::as_str)
                .unwrap_or("image/png")
                .to_string();
            return Ok(GeneratedImage {
                bytes: decode_base64_image(data, "Google")?,
                media_type,
                provider_image_url: None,
                usage: value.get("usageMetadata").cloned(),
                revised_prompt: None,
            });
        }
    }

    Err(CoreError::Llm(
        "Google image response did not include inline image data.".into(),
    ))
}

async fn generate_qwen_image(
    client: &reqwest::Client,
    config: &ResolvedImageConfig,
    args: &GenerateImageArgs,
    model: &str,
) -> Result<GeneratedImage, CoreError> {
    let url = config.endpoint(ImageProvider::Qwen);
    let body = build_qwen_image_body(config, args, model);

    let response = client
        .post(url)
        .bearer_auth(config.api_key.trim())
        .json(&body)
        .send()
        .await
        .map_err(|error| image_request_error("Qwen image", error))?;
    let value = read_provider_json(response, "Qwen image API", config.api_key.trim()).await?;

    let image_url = value
        .get("output")
        .and_then(|output| output.get("choices"))
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .and_then(|choice| choice.get("message"))
        .and_then(|message| message.get("content"))
        .and_then(Value::as_array)
        .and_then(|content| content.iter().find_map(|item| item.get("image").and_then(Value::as_str)))
        .or_else(|| {
            value
                .get("output")
                .and_then(|output| output.get("results"))
                .and_then(Value::as_array)
                .and_then(|results| results.first())
                .and_then(|item| item.get("url").or_else(|| item.get("image")))
                .and_then(Value::as_str)
        })
        .ok_or_else(|| {
            CoreError::Llm(
                "Qwen image response did not include output.choices[0].message.content[0].image or output.results[0].url."
                    .into(),
            )
        })?;

    let output = materialize_image_payload(
        client,
        &ImagePayload::Url(image_url),
        "image/png",
        "Qwen image",
    )
    .await?;
    Ok(GeneratedImage {
        bytes: output.bytes,
        media_type: output.media_type,
        provider_image_url: output.provider_image_url,
        usage: value.get("usage").cloned(),
        revised_prompt: value
            .pointer("/output/actual_prompt")
            .or_else(|| value.pointer("/output/results/0/orig_prompt"))
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

fn build_qwen_image_body(
    config: &ResolvedImageConfig,
    args: &GenerateImageArgs,
    model: &str,
) -> Value {
    let mut parameters = json!({ "watermark": args.watermark.unwrap_or(false) });
    if !is_wan27_image(model) {
        parameters["prompt_extend"] =
            json!(args.effective_prompt_mode().provider_enhancement_enabled());
    }
    if let Some(size) =
        selected_optional(args.size.as_deref(), configured_image_size(config, model))
            .filter(|size| *size != "auto")
    {
        parameters["size"] = json!(size.replace('x', "*"));
    }
    if let Some(negative) = args
        .negative_prompt
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        parameters["negative_prompt"] = json!(negative);
    }

    let mut content = args
        .input_references
        .iter()
        .map(|url| json!({"image":url}))
        .collect::<Vec<_>>();
    content.push(json!({"text":args.prompt.as_str()}));
    json!({
        "model": model,
        "input": {
            "messages": [{
                "role": "user",
                "content": content
            }]
        },
        "parameters": parameters
    })
}

async fn download_image(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, CoreError> {
    let parsed = Url::parse(url)
        .map_err(|e| CoreError::Llm(format!("Provider returned an invalid image URL: {e}")))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(CoreError::Llm(format!(
                "Provider returned unsupported image URL scheme '{other}'."
            )))
        }
    }
    let response = client.get(parsed).send().await.map_err(|e| {
        CoreError::TransientLlm(format!(
            "Failed to download generated image: {}",
            e.without_url()
        ))
    })?;
    let status = response.status();
    if !status.is_success() {
        return Err(CoreError::Llm(format!(
            "Generated image download failed with HTTP {status}."
        )));
    }
    image_response_bytes(response, "Image download", GENERATED_IMAGE_MAX_BYTES).await
}

fn oversized_image(provider: &str) -> CoreError {
    CoreError::InvalidInput(format!(
        "{provider} returned an image exceeding the 50 MiB preview and save limit. Choose a smaller size or a compressed format."
    ))
}

async fn image_response_bytes(
    response: reqwest::Response,
    provider: &str,
    limit: usize,
) -> Result<Vec<u8>, CoreError> {
    if response
        .content_length()
        .is_some_and(|len| len > limit as u64)
    {
        return Err(oversized_image(provider));
    }
    let (bytes, truncated) = super::fetch_url_tool::read_limited_body(response, limit)
        .await
        .map_err(|_| CoreError::Llm(format!("Failed to read {provider} response.")))?;
    if truncated {
        return Err(oversized_image(provider));
    }
    Ok(bytes)
}

fn decode_base64_image(b64: &str, provider: &str) -> Result<Vec<u8>, CoreError> {
    let data = parse_image_data_url(b64)
        .map(|(_, data)| data)
        .unwrap_or(b64)
        .trim();
    if data.len() > GENERATED_IMAGE_MAX_BASE64_BYTES {
        return Err(oversized_image(provider));
    }
    let bytes = STANDARD
        .decode(data)
        .or_else(|_| STANDARD_NO_PAD.decode(data))
        .or_else(|_| URL_SAFE.decode(data))
        .or_else(|_| URL_SAFE_NO_PAD.decode(data))
        .map_err(|e| {
            CoreError::Llm(format!(
                "{provider} returned invalid base64 image data: {e}"
            ))
        })?;
    if bytes.len() > GENERATED_IMAGE_MAX_BYTES {
        return Err(oversized_image(provider));
    }
    Ok(bytes)
}

fn image_request_error(provider: &str, error: reqwest::Error) -> CoreError {
    CoreError::TransientLlm(format!(
        "{provider} request failed: {}",
        error.without_url()
    ))
}

async fn read_provider_body(
    response: reqwest::Response,
    provider_name: &str,
    credential: &str,
) -> Result<(String, Vec<u8>), CoreError> {
    let status = response.status();
    if !status.is_success() {
        // A gateway may include the prompt, headers and input assets in its
        // response. Only a complete, recognized diagnostic can enter tool output.
        let detail = crate::llm::transport::read_provider_error_body(response, 16 * 1024)
            .await
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|value| {
                crate::llm::transport::sanitized_error_field(
                    &value,
                    &[
                        "/error/message",
                        "/error/code",
                        "/message",
                        "/Message",
                        "/msg",
                        "/error",
                        "/code",
                    ],
                    Some(credential),
                )
            });
        let mut message = format!("{provider_name} returned HTTP {status}");
        if let Some(detail) = detail {
            message.push_str(": ");
            message.push_str(&detail);
        }
        return Err(CoreError::Llm(message));
    }
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    let limit = if image_media_type_from_content_type(&content_type).is_some() {
        GENERATED_IMAGE_MAX_BYTES
    } else {
        MAX_IMAGE_JSON_BYTES
    };
    let bytes = image_response_bytes(response, provider_name, limit).await?;
    Ok((content_type, bytes))
}

async fn read_provider_json(
    response: reqwest::Response,
    provider_name: &str,
    credential: &str,
) -> Result<Value, CoreError> {
    let (_, bytes) = read_provider_body(response, provider_name, credential).await?;
    parse_json_body(provider_name, &bytes)
}

fn parse_json_body(provider_name: &str, bytes: &[u8]) -> Result<Value, CoreError> {
    serde_json::from_slice(bytes).map_err(|e| {
        CoreError::Llm(format!(
            "{provider_name} returned invalid JSON at line {}, column {}.",
            e.line(),
            e.column()
        ))
    })
}

fn image_media_type_from_content_type(content_type: &str) -> Option<String> {
    let media_type = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if media_type.starts_with("image/") {
        Some(media_type)
    } else {
        None
    }
}

fn parse_image_data_url(data_url: &str) -> Option<(String, &str)> {
    let rest = data_url.trim().strip_prefix("data:")?;
    let (header, data) = rest.split_once(',')?;
    if !header.to_ascii_lowercase().contains(";base64") {
        return None;
    }
    let media_type = header.split(';').next()?.trim().to_lowercase();
    if !media_type.starts_with("image/") {
        return None;
    }
    Some((media_type, data))
}

fn media_type_from_data_url(data_url: &str) -> Option<String> {
    parse_image_data_url(data_url).map(|(media_type, _)| media_type)
}

fn media_type_for_format(format: &str) -> &'static str {
    match format {
        "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => "image/png",
    }
}

fn extension_for_format(format: &str) -> &'static str {
    match format {
        "jpeg" => "jpg",
        "webp" => "webp",
        "svg" => "svg",
        _ => "png",
    }
}

fn extension_for_media_type(media_type: &str) -> Option<String> {
    match media_type.to_lowercase().as_str() {
        "image/jpeg" | "image/jpg" => Some("jpg".into()),
        "image/webp" => Some("webp".into()),
        "image/gif" => Some("gif".into()),
        "image/svg+xml" => Some("svg".into()),
        "image/png" => Some("png".into()),
        _ => None,
    }
}

fn resolve_preview_path(
    args: &GenerateImageArgs,
    extension: &str,
) -> Result<(PathBuf, String), CoreError> {
    let suggested_filename = resolve_filename(args.filename.as_deref(), extension);
    let preview_filename = preview_cache_filename(&suggested_filename, extension);
    let preview_dir = std::env::temp_dir()
        .join("nexa")
        .join("generated-image-previews");
    Ok((preview_dir.join(preview_filename), suggested_filename))
}

fn resolve_filename(filename: Option<&str>, extension: &str) -> String {
    let extension = extension.trim_start_matches('.');
    let raw = filename
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("generated-image-{}.{}", Uuid::new_v4(), extension));
    let mut safe: String = raw
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            _ => ch,
        })
        .collect();
    match Path::new(&safe)
        .extension()
        .and_then(|value| value.to_str())
    {
        Some(current_extension) if current_extension.eq_ignore_ascii_case(extension) => {}
        _ => {
            let mut path = PathBuf::from(&safe);
            path.set_extension(extension);
            safe = path.to_string_lossy().to_string();
        }
    }
    safe
}

fn preview_cache_filename(suggested_filename: &str, extension: &str) -> String {
    let stem = Path::new(suggested_filename)
        .file_stem()
        .and_then(|value| value.to_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("generated-image");
    format!("{stem}-{}.{}", Uuid::new_v4(), extension)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscription_image_import_preserves_prompt_provenance_and_validates_bytes() {
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/p9sAAAAASUVORK5CYII=";
        for revised in [None, Some("a blue circle")] {
            let result = codex_subscription_image_result(
                "image-test",
                "circle",
                png,
                revised,
                Some("circle.png"),
            )
            .unwrap();
            let artifact = result.artifacts.unwrap();
            assert_eq!(artifact["requestedPrompt"], "circle");
            assert_eq!(artifact["promptRewriteObservable"], revised.is_some());
            assert_eq!(
                artifact["promptIntegrity"],
                if revised.is_some() {
                    "revised"
                } else {
                    "unobservable"
                }
            );
            assert!(artifact.get("promptMode").is_none());
            let path = Path::new(artifact["previewPath"].as_str().unwrap());
            assert!(std::fs::read(path)
                .unwrap()
                .starts_with(b"\x89PNG\r\n\x1a\n"));
            std::fs::remove_file(path).unwrap();
        }
        assert!(codex_subscription_image_result("bad", "circle", "c2VjcmV0", None, None).is_err());
    }

    fn test_args() -> GenerateImageArgs {
        GenerateImageArgs {
            prompt: "a precise product photo".to_string(),
            edit_current_image: false,
            input_mask: None,
            input_guide: None,
            reference_image_paths: Vec::new(),
            input_references: Vec::new(),
            prompt_mode: Some(ImagePromptMode::Verbatim),
            prompt_extend: None,
            provider: None,
            api_style: None,
            provider_config_id: None,
            model: None,
            size: None,
            quality: None,
            aspect_ratio: None,
            resolution: None,
            output_compression: None,
            background: None,
            output_format: None,
            negative_prompt: None,
            watermark: None,
            filename: None,
        }
    }

    fn test_config(provider: &str, base_url: Option<&str>) -> ResolvedImageConfig {
        ResolvedImageConfig {
            provider: provider.to_string(),
            api_style: Some("openai_images".to_string()),
            api_key: "test-key".to_string(),
            base_url: base_url.map(str::to_string),
            model: None,
            size: None,
            quality: None,
            output_format: None,
        }
    }

    #[test]
    fn image_routes_reject_invalid_muse_and_glm_requests_before_network() {
        let muse = test_config("open_ai", Some("https://api.meta.ai/v1"));
        let mut args = test_args();
        for (size, ok) in [
            ("1280x720", true),
            ("2144x2144", true),
            ("2145x2145", false),
            ("16x9", false),
            ("4096x512", false),
            ("0x0", false),
        ] {
            args.size = Some(size.to_string());
            assert_eq!(
                validate_image_options(
                    &muse,
                    &args,
                    "muse-image-2.0",
                    ImageProvider::OpenAi,
                    "png"
                )
                .is_ok(),
                ok,
                "{size}"
            );
        }
        let glm = test_config("zhipu", Some("https://open.bigmodel.cn/api/paas/v4"));
        args.size = Some("1568x1056".into());
        args.prompt = "图".repeat(1000);
        assert!(
            validate_image_options(&glm, &args, "glm-image", ImageProvider::OpenAi, "png").is_ok()
        );
        args.prompt.push('字');
        assert!(
            validate_image_options(&glm, &args, "glm-image", ImageProvider::OpenAi, "png").is_err()
        );
        args.prompt.clear();
        args.size = Some("1025x1024".into());
        assert!(
            validate_image_options(&glm, &args, "glm-image", ImageProvider::OpenAi, "png").is_err()
        );
    }

    #[test]
    fn meta_muse_generation_uses_supported_fields_and_rejects_transparency() {
        let mut config = test_config("open_ai", Some("https://api.meta.ai/v1"));
        config.quality = Some("high".into());
        let mut args = test_args();
        args.background = Some("opaque".into());
        validate_image_options(
            &config,
            &args,
            "muse-image-1.0",
            ImageProvider::OpenAi,
            "webp",
        )
        .unwrap();
        let body = build_openai_images_body(&config, &args, "muse-image-1.0", "webp");
        assert_eq!(body["output_format"], "webp");
        assert!(body.get("background").is_none());
        assert!(body.get("quality").is_none());
        let next = build_openai_images_body(&config, &args, "muse-image-2.0", "png");
        assert_eq!(next["output_format"], "png");
        assert_eq!(next["model"], "muse-image-2.0");
        assert!(next.get("quality").is_none());
        args.background = Some("transparent".into());
        assert!(validate_image_options(
            &config,
            &args,
            "muse-image-1.0",
            ImageProvider::OpenAi,
            "webp"
        )
        .is_err());
    }

    #[test]
    fn image_25_and_26_transmit_extended_quality_and_transparent_output() {
        let config = test_config("open_ai", Some("https://api.openai.com/v1"));
        let mut args = test_args();
        args.size = Some("3840x2160".to_string());
        args.quality = Some("max".to_string());
        args.background = Some("transparent".to_string());
        args.output_compression = Some(85);
        for model in [
            "gpt-image-2.5-flare",
            "gpt-image-2.5-sunburst",
            "gpt-image-2.5-flare-2026-09-08",
            "gpt-image-2.5-sunburst-2026-09-08",
            "gpt-image-2.6-flare",
            "gpt-image-2.6-sunburst",
        ] {
            validate_image_options(&config, &args, model, ImageProvider::OpenAi, "webp").unwrap();
            let body = build_openai_images_body(&config, &args, model, "webp");
            assert_eq!(body["model"], model);
            assert_eq!(body["quality"], "max");
            assert_eq!(body["size"], "3840x2160");
            assert_eq!(body["background"], "transparent");
            assert_eq!(body["output_compression"], 85);
        }
        assert!(validate_image_options(
            &config,
            &args,
            "gpt-image-2",
            ImageProvider::OpenAi,
            "webp"
        )
        .is_err());
        assert!(validate_image_options(
            &config,
            &args,
            "gpt-image-2.5-flare",
            ImageProvider::OpenAi,
            "jpeg"
        )
        .is_err());
        args.size = Some("3840x3840".to_string());
        for model in ["gpt-image-2.6-flare", "gpt-image-2.6-sunburst"] {
            assert!(
                validate_image_options(&config, &args, model, ImageProvider::OpenAi, "webp")
                    .is_err()
            );
        }
        assert!(validate_image_options(
            &config,
            &args,
            "gpt-image-2.5-flare",
            ImageProvider::OpenAi,
            "webp"
        )
        .is_err());
    }

    #[test]
    fn xai_image_2_uses_its_own_wire_contract() {
        let config = test_config("open_ai", Some("https://api.x.ai/v1"));
        let mut args = test_args();
        args.size = Some("16:9|2k".to_string());
        args.quality = Some("medium".to_string());
        let body = build_xai_images_body(&config, &args, "grok-imagine-image-2.0").unwrap();
        assert_eq!(
            body,
            json!({ "model":"grok-imagine-image-2.0", "prompt":args.prompt, "n":1, "aspect_ratio":"16:9", "resolution":"2k", "quality":"medium", "response_format":"b64_json" })
        );
        args.quality = Some("high".to_string());
        assert!(build_xai_images_body(&config, &args, "grok-imagine-image-2.0").is_err());
        args.quality = None;
        args.aspect_ratio = Some("9:20".to_string());
        args.resolution = Some("1k".to_string());
        let body = build_xai_images_body(&config, &args, "grok-imagine-image").unwrap();
        assert_eq!(body["aspect_ratio"], "9:20");
        assert_eq!(body["resolution"], "1k");
        assert!(body.get("quality").is_none());
        args.resolution = Some("4k".to_string());
        assert!(build_xai_images_body(&config, &args, "grok-imagine-image-2.0").is_err());
    }

    #[test]
    fn image_model_override_does_not_inherit_another_models_options() {
        let mut config = test_config("open_ai", Some("https://api.x.ai/v1"));
        config.model = Some("grok-imagine-image-2.0".to_string());
        config.quality = Some("medium".to_string());
        config.size = Some("5:2|2k".to_string());
        let mut args = test_args();
        let legacy = build_xai_images_body(&config, &args, "grok-imagine-image").unwrap();
        assert!(legacy.get("quality").is_none());
        assert_eq!(legacy["resolution"], "1k");
        assert_eq!(legacy["aspect_ratio"], "auto");
        assert_eq!(
            build_xai_images_body(&config, &args, "grok-imagine-image-2.0").unwrap()["quality"],
            "medium"
        );
        args.quality = Some("medium".to_string());
        assert!(build_xai_images_body(&config, &args, "grok-imagine-image").is_err());

        args.quality = None;
        config.model = Some("gpt-image-2.5-flare".to_string());
        config.quality = Some("max".to_string());
        validate_image_options(&config, &args, "gpt-image-2", ImageProvider::OpenAi, "png")
            .unwrap();
        assert!(
            build_openai_images_body(&config, &args, "gpt-image-2", "png")
                .get("quality")
                .is_none()
        );
        assert_eq!(
            build_openai_images_body(&config, &args, "gpt-image-2.5-flare", "png")["quality"],
            "max"
        );
        config.size = Some("3840x2160".to_string());
        assert_eq!(
            build_openai_images_body(&config, &args, "gpt-image-2.5-flare", "png")["size"],
            "3840x2160"
        );
        for model in [
            "gpt-image-1.5",
            "gpt-image-1.5-2025-12-16",
            "chatgpt-image-latest",
            "gpt-image-1",
            "gpt-image-1-mini",
        ] {
            assert_eq!(
                build_openai_images_body(&config, &args, model, "png")["size"],
                "1024x1024"
            );
            validate_image_options(&config, &args, model, ImageProvider::OpenAi, "png").unwrap();
            args.size = Some("3840x2160".to_string());
            assert!(
                validate_image_options(&config, &args, model, ImageProvider::OpenAi, "png")
                    .is_err()
            );
            args.size = Some("1536x1024".to_string());
            validate_image_options(&config, &args, model, ImageProvider::OpenAi, "png").unwrap();
            assert_eq!(
                build_openai_images_body(&config, &args, model, "png")["size"],
                "1536x1024"
            );
            args.size = None;
        }
    }

    #[tokio::test]
    async fn image_download_budget_handles_declared_and_streamed_sizes() {
        use tokio_tungstenite::tungstenite::http::Response;
        let declared = Response::new(reqwest::Body::from(vec![0_u8; 5]));
        assert!(image_response_bytes(declared.into(), "fixture", 4)
            .await
            .is_err());
        for (limit, fits) in [(4, false), (5, true)] {
            let chunks = futures::stream::iter([
                Ok::<_, std::io::Error>(bytes::Bytes::from_static(b"abc")),
                Ok(bytes::Bytes::from_static(b"de")),
            ]);
            let body = Response::new(reqwest::Body::wrap_stream(chunks));
            let result = image_response_bytes(body.into(), "fixture", limit).await;
            assert_eq!(result.is_ok(), fits);
            if fits {
                assert_eq!(result.unwrap(), b"abcde");
            }
        }
    }

    #[tokio::test]
    async fn image_adapters_send_the_selected_model_and_decode_the_http_result() {
        use std::io::{Read, Write};
        for (provider, model, quality) in [
            (ImageProvider::OpenAi, "gpt-image-2.5-flare", "xhigh"),
            (ImageProvider::OpenAi, "gpt-image-2.5-sunburst", "max"),
            (ImageProvider::OpenAi, "gpt-image-2.6-flare", "xhigh"),
            (ImageProvider::OpenAi, "gpt-image-2.6-sunburst", "max"),
            (ImageProvider::Xai, "grok-imagine-image-2.0", "medium"),
        ] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut request = Vec::new();
                let (header_end, length) = loop {
                    let mut chunk = [0u8; 2048];
                    let count = stream.read(&mut chunk).unwrap();
                    assert!(count > 0);
                    request.extend_from_slice(&chunk[..count]);
                    if let Some(offset) =
                        request.windows(4).position(|window| window == b"\r\n\r\n")
                    {
                        let headers = String::from_utf8_lossy(&request[..offset]).to_lowercase();
                        assert!(headers.starts_with("post /v1/images/generations "));
                        assert!(headers.contains("authorization: bearer test-key"));
                        let length = headers
                            .lines()
                            .find_map(|line| {
                                line.strip_prefix("content-length:")
                                    .map(|value| value.trim().parse::<usize>().unwrap())
                            })
                            .unwrap();
                        break (offset + 4, length);
                    }
                };
                while request.len() < header_end + length {
                    let mut chunk = [0u8; 2048];
                    let count = stream.read(&mut chunk).unwrap();
                    assert!(count > 0);
                    request.extend_from_slice(&chunk[..count]);
                }
                let body: Value =
                    serde_json::from_slice(&request[header_end..header_end + length]).unwrap();
                let response =
                    json!({ "data": [{ "b64_json": STANDARD.encode(b"test-image-bytes") }] })
                        .to_string();
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", response.len(), response).unwrap();
                body
            });
            let config = test_config("open_ai", Some(&format!("http://{address}/v1")));
            let mut args = test_args();
            args.quality = Some(quality.to_string());
            if provider == ImageProvider::Xai {
                args.size = Some("9:16|2k".to_string());
            }
            let client = reqwest::Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(5))
                .build()
                .unwrap();
            let result = generate_openai_image(&client, &config, &args, model, "jpeg", provider)
                .await
                .unwrap();
            assert_eq!(result.bytes, b"test-image-bytes");
            assert_eq!(result.media_type, "image/jpeg");
            let body = server.join().unwrap();
            assert_eq!(body["model"], model);
            assert_eq!(body["quality"], quality);
            if provider == ImageProvider::Xai {
                assert_eq!(body["aspect_ratio"], "9:16");
                assert!(body.get("size").is_none());
                assert!(body.get("output_format").is_none());
            } else {
                assert_eq!(body["output_format"], "jpeg");
            }
        }
    }

    #[test]
    fn reference_images_preserve_pixels_and_enforce_file_scope_before_disclosure() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let image_path = root.path().join("reference.png");
        image::RgbaImage::new(2, 2).save(&image_path).unwrap();
        let bytes = std::fs::read(&image_path).unwrap();
        let foreign = outside.path().join("reference.png");
        std::fs::write(&foreign, &bytes).unwrap();
        let db = crate::db::Database::open_memory().unwrap();
        let mut config = db.load_app_config().unwrap();
        config.shell_access_mode = crate::app_settings::ShellAccessMode::Restricted;
        config.tool_approval_mode = crate::approval::ToolApprovalMode::Ask;
        db.save_app_config(&config).unwrap();
        db.conn().execute("INSERT INTO sources(id,kind,root_path) VALUES('reference-source','local_folder',?1)", [root.path().to_string_lossy().as_ref()]).unwrap();
        let scope = vec!["reference-source".into()];
        let context = super::super::ToolExecutionContext::new("edit", "{}", &db, &scope);
        let references =
            load_reference_images(&context, &[image_path.to_string_lossy().into()]).unwrap();
        assert_eq!(
            references,
            vec![format!("data:image/png;base64,{}", STANDARD.encode(&bytes))]
        );
        let qwen = test_config("qwen", None);
        let mut args = test_args();
        for (model, limit) in [
            ("qwen-image-3.0", 3),
            ("qwen-image-3.0-pro", 3),
            ("qwen-image-2.1-pro", 10),
            ("qwen-image-2.1-turbo", 10),
        ] {
            args.input_references = vec![references[0].clone(); limit];
            validate_qwen_references(model, &args.input_references).unwrap();
            let body = build_qwen_image_body(&qwen, &args, model);
            let content = body["input"]["messages"][0]["content"].as_array().unwrap();
            assert_eq!(content.len(), limit + 1);
            assert!(content[..limit]
                .iter()
                .all(|item| item["image"] == references[0]));
            assert_eq!(content[limit]["text"], args.prompt);
            args.input_references.push(references[0].clone());
            assert!(validate_qwen_references(model, &args.input_references).is_err());
        }
        assert!(validate_qwen_references("qwen-image-2.0", &references).is_err());
        assert!(
            validate_qwen_references("qwen-image-3.0", &["https://example.test/pixel".into()])
                .is_err()
        );
        assert!(load_reference_images(&context, &[foreign.to_string_lossy().into()]).is_err());
        let malformed = root.path().join("invalid.png");
        std::fs::write(&malformed, b"not image pixels").unwrap();
        assert!(load_reference_images(&context, &[malformed.to_string_lossy().into()]).is_err());
        let tool = GenerateImageTool;
        assert!(tool.requires_confirmation(&json!({"reference_image_paths":["reference.png"]})));
        assert!(!tool.requires_confirmation(&json!({"prompt":"new image"})));
        let model = crate::openrouter_images::catalog_fallback()
            .into_iter()
            .find(|m| m.id == "krea/k3-edit")
            .unwrap();
        let mut body = crate::openrouter_images::generation_body(
            &model,
            "keep the lettering",
            Some("1:1|2K"),
            None,
            "png",
        )
        .unwrap();
        assert!(crate::openrouter_images::set_reference_images(&mut body, &model, &[]).is_err());
        crate::openrouter_images::set_reference_images(&mut body, &model, &references).unwrap();
        assert_eq!(
            body["input_references"][0]["image_url"]["url"],
            references[0]
        );
        assert_eq!(body["input_references"][0]["type"], "image_url");
        assert!(body.get("output_format").is_none());
        assert!(body.get("n").is_none());
        assert!(crate::openrouter_images::set_reference_images(
            &mut body,
            &model,
            &vec![references[0].clone(); 9]
        )
        .is_err());
    }

    #[test]
    fn tool_contract_exposes_three_auditable_prompt_policies() {
        let definition: Value = serde_json::from_str(DEF_JSON).expect("valid tool definition");
        let prompt_mode = &definition["parameters"]["properties"]["prompt_mode"];

        assert_eq!(
            prompt_mode["enum"],
            json!(["verbatim", "agent_refined", "provider_enhanced"])
        );
        assert_eq!(prompt_mode["default"], "verbatim");
        assert!(!definition["parameters"]["required"]
            .as_array()
            .is_some_and(|required| required.contains(&json!("prompt_mode"))));
        assert!(prompt_mode["description"]
            .as_str()
            .is_some_and(|description| description.contains("verbatim")));
        let legacy_prompt_extend = &definition["parameters"]["properties"]["prompt_extend"];
        assert_eq!(legacy_prompt_extend["type"], "boolean");
        assert!(legacy_prompt_extend["description"]
            .as_str()
            .is_some_and(|description| description.contains("Deprecated compatibility")));
    }

    #[test]
    fn prompt_mode_defaults_to_verbatim_for_legacy_callers() {
        let args: GenerateImageArgs = serde_json::from_value(json!({
            "prompt": "  保留标点：猫。\r\n--style raw  "
        }))
        .expect("legacy arguments parse");

        assert_eq!(args.effective_prompt_mode(), ImagePromptMode::Verbatim);
        assert_eq!(args.prompt, "  保留标点：猫。\r\n--style raw  ");
    }

    #[test]
    fn google_generate_content_uses_string_image_config_not_enum_response_format() {
        let mut args = test_args();
        args.size = Some("16:9|2K".into());
        let body = build_google_image_body(&args, None, None);
        assert_eq!(
            body["generationConfig"]["imageConfig"],
            json!({"aspectRatio":"16:9","imageSize":"2K"})
        );
        assert!(body["generationConfig"].get("responseFormat").is_none());
        assert_eq!(body["store"], false);
        for endpoint in [
            "https://example.com/v1beta",
            "https://generativelanguage.googleapis.com/proxy",
            "https://aiplatform.googleapis.com/v1",
        ] {
            assert!(build_google_image_body(&args, None, Some(endpoint))
                .get("store")
                .is_none());
        }
    }

    #[test]
    fn qwen_image3_keeps_the_sync_single_image_contract_and_validates_sizes() {
        let config = test_config("qwen", None);
        let mut args = test_args();
        args.size = Some("2048x2048".into());
        for model in ["qwen-image-2.1-pro", "qwen-image-3.0", "qwen-image-3.0-pro"] {
            validate_image_options(&config, &args, model, ImageProvider::Qwen, "png").unwrap();
            let body = build_qwen_image_body(&config, &args, model);
            assert_eq!(body["model"], model);
            assert_eq!(body["parameters"]["size"], "2048*2048");
            assert_eq!(body["parameters"]["prompt_extend"], false);
            assert_eq!(
                body["input"]["messages"][0]["content"][0]["text"],
                args.prompt
            );
            args.size = Some("4096x4096".into());
            assert!(
                validate_image_options(&config, &args, model, ImageProvider::Qwen, "png").is_err()
            );
            args.size = Some("2048x2048".into());
        }
        args.negative_prompt = Some("blur".into());
        assert!(validate_image_options(
            &config,
            &args,
            "qwen-image-2.1-pro",
            ImageProvider::Qwen,
            "png"
        )
        .is_err());
        validate_image_options(
            &config,
            &args,
            "qwen-image-3.0-pro",
            ImageProvider::Qwen,
            "png",
        )
        .unwrap();
    }

    #[test]
    fn wan_27_text_to_image_uses_its_native_sizes_without_prompt_extend() {
        let config = test_config("qwen", None);
        let mut args = test_args();
        args.size = Some("4K".into());
        let pro = "wan2.7-image-pro";
        let standard = "wan2.7-image";
        validate_image_options(&config, &args, pro, ImageProvider::Qwen, "png").unwrap();
        assert!(
            validate_image_options(&config, &args, standard, ImageProvider::Qwen, "png").is_err()
        );
        let wire = build_qwen_image_body(&config, &args, pro);
        assert_eq!(wire["parameters"], json!({"size":"4K","watermark":false}));
        args.size = Some("512x512".into());
        assert!(validate_image_options(&config, &args, pro, ImageProvider::Qwen, "png").is_err());
    }

    #[test]
    fn legacy_prompt_extend_preserves_explicit_qwen_enhancement() {
        let config = test_config("qwen", None);
        for field in ["prompt_extend", "promptExtend"] {
            let mut value = json!({
                "prompt": "A legacy prompt that requested enhancement"
            });
            value[field] = json!(true);
            let args: GenerateImageArgs =
                serde_json::from_value(value).expect("legacy prompt enhancement arguments parse");

            assert_eq!(
                args.effective_prompt_mode(),
                ImagePromptMode::ProviderEnhanced
            );
            assert_eq!(
                build_qwen_image_body(&config, &args, "qwen-image-plus")["parameters"]
                    ["prompt_extend"],
                true
            );
        }

        let args: GenerateImageArgs = serde_json::from_value(json!({
            "prompt": "Explicit new policy wins",
            "prompt_mode": "verbatim",
            "prompt_extend": true
        }))
        .expect("mixed legacy and current arguments parse");
        assert_eq!(args.effective_prompt_mode(), ImagePromptMode::Verbatim);
    }

    #[test]
    fn adapters_preserve_prompt_bytes_and_only_enhance_on_explicit_mode() {
        let exact_prompt = "  保留标点：猫。\r\n--style raw  ";
        let mut args = test_args();
        args.prompt = exact_prompt.to_string();
        let config = test_config("qwen", None);

        let openai = build_openai_images_body(&config, &args, "gpt-image-2", "png");
        let google = build_google_image_body(&args, None, None);
        let qwen = build_qwen_image_body(&config, &args, "qwen-image-plus");
        assert_eq!(openai["prompt"], exact_prompt);
        assert_eq!(google["contents"][0]["parts"][0]["text"], exact_prompt);
        assert_eq!(
            qwen["input"]["messages"][0]["content"][0]["text"],
            exact_prompt
        );
        assert_eq!(qwen["parameters"]["prompt_extend"], false);
        assert!(supports_explicit_prompt_enhancement(ImageProvider::Qwen));
        assert!(!supports_explicit_prompt_enhancement(ImageProvider::OpenAi));
        assert!(!supports_explicit_prompt_enhancement(ImageProvider::Google));

        args.prompt_mode = Some(ImagePromptMode::AgentRefined);
        assert_eq!(
            build_qwen_image_body(&config, &args, "qwen-image-plus")["parameters"]["prompt_extend"],
            false
        );
        args.prompt_mode = Some(ImagePromptMode::ProviderEnhanced);
        assert_eq!(
            build_qwen_image_body(&config, &args, "qwen-image-plus")["parameters"]["prompt_extend"],
            true
        );
    }

    #[test]
    fn openai_parser_accepts_images_api_b64() {
        let image_b64 = STANDARD.encode(b"fake-png");
        let value = json!({
            "created": 1713833628,
            "data": [{
                "b64_json": image_b64,
                "mime_type": "image/png",
                "revised_prompt": "a refined prompt"
            }],
            "usage": { "total_tokens": 12 }
        });

        let parsed = parse_openai_image_response(&value, "png").expect("parse image");

        assert_eq!(parsed.payload, ImagePayload::Base64(&image_b64));
        assert_eq!(parsed.media_type, "image/png");
        assert_eq!(parsed.revised_prompt.as_deref(), Some("a refined prompt"));
        assert_eq!(parsed.usage.as_ref().unwrap()["total_tokens"], 12);
    }

    #[test]
    fn openai_parser_accepts_data_url_image_payloads() {
        let data_url = format!("data:image/webp;base64,{}", STANDARD.encode(b"fake-webp"));
        let value = json!({
            "data": [{ "url": data_url }]
        });

        let parsed = parse_openai_image_response(&value, "png").expect("parse data url");

        assert_eq!(parsed.media_type, "image/webp");
        assert_eq!(parsed.payload, ImagePayload::Url(&data_url));
        assert_eq!(
            decode_base64_image(&data_url, "OpenAI").unwrap(),
            b"fake-webp"
        );
    }

    #[test]
    fn openai_parser_accepts_responses_image_generation_call() {
        let image_b64 = STANDARD.encode(b"responses-png");
        let value = json!({
            "output": [{
                "type": "image_generation_call",
                "result": image_b64,
                "revised_prompt": "revised by mainline model"
            }]
        });

        let parsed = parse_openai_image_response(&value, "png").expect("parse responses call");

        assert_eq!(parsed.payload, ImagePayload::Base64(&image_b64));
        assert_eq!(
            parsed.revised_prompt.as_deref(),
            Some("revised by mainline model")
        );
    }

    #[test]
    fn openai_parser_accepts_stream_completion_event() {
        let image_b64 = STANDARD.encode(b"stream-png");
        let value = json!({
            "type": "image_generation.completed",
            "b64_json": image_b64,
            "output_format": "jpeg",
            "usage": { "total_tokens": 7 }
        });

        let parsed = parse_openai_image_response(&value, "png").expect("parse stream event");

        assert_eq!(parsed.payload, ImagePayload::Base64(&image_b64));
        assert_eq!(parsed.media_type, "image/jpeg");
        assert_eq!(parsed.usage.as_ref().unwrap()["total_tokens"], 7);
    }

    #[tokio::test]
    async fn image_provider_errors_only_show_complete_redacted_diagnostics() {
        use tokio_tungstenite::tungstenite::http::Response;

        let failure = async |body: reqwest::Body| {
            let response = Response::builder().status(502).body(body).unwrap();
            let result = read_provider_json(response.into(), "image API", "fixture-key").await;
            let Err(CoreError::Llm(message)) = result else {
                panic!("expected the original image HTTP error classification")
            };
            message
        };
        let message = failure(reqwest::Body::from(
            r#"{"request":"private input","error":{"message":"Bad format. fixture-key https://example.test/image?signature=signed-secret"}}"#,
        )).await;
        assert!(message.contains("HTTP 502 Bad Gateway: Bad format."));
        for private in ["fixture-key", "signed-secret", "private input"] {
            assert!(!message.contains(private));
        }
        let status_only = "image API returned HTTP 502 Bad Gateway";
        for unknown in [
            "<html>private input</html>",
            "private input",
            r#"{"request":"private input"}"#,
            r#"{"error":{"message":"private input"}"#,
        ] {
            assert_eq!(failure(reqwest::Body::from(unknown)).await, status_only);
        }
        // Losing the end of a valid JSON object must not expose its request prefix.
        let chunks = futures::stream::iter([
            Ok::<_, std::io::Error>(bytes::Bytes::from_static(
                br#"{"request":"private input","padding":""#,
            )),
            Ok(bytes::Bytes::from(vec![b'x'; 16 * 1024])),
            Ok(bytes::Bytes::from_static(
                br#"","error":{"message":"Bad format."}}"#,
            )),
        ]);
        assert_eq!(
            failure(reqwest::Body::wrap_stream(chunks)).await,
            status_only
        );
        let malformed = parse_json_body("image API", b"<html>private input</html>").unwrap_err();
        assert!(!malformed.to_string().contains("private input"));
    }

    #[tokio::test(start_paused = true)]
    async fn stalled_image_errors_stop_without_echoing_the_request_url() {
        use reqwest::ResponseBuilderExt;
        use tokio_tungstenite::tungstenite::http::Response;
        let stream = futures::stream::pending::<Result<bytes::Bytes, std::io::Error>>();
        let response: reqwest::Response = Response::builder()
            .url("https://example.test/v1?signature=private".parse().unwrap())
            .status(429)
            .body(reqwest::Body::wrap_stream(stream))
            .unwrap()
            .into();
        let error = image_request_error("image API", response.error_for_status_ref().unwrap_err());
        assert!(matches!(error, CoreError::TransientLlm(_)));
        assert!(!error.to_string().contains("private"));
        let error = tokio::time::timeout(
            Duration::from_secs(6),
            read_provider_json(response, "image API", "fixture-key"),
        )
        .await
        .expect("the error body must have its own deadline")
        .unwrap_err();
        assert!(matches!(error, CoreError::Llm(message) if message.contains("HTTP 429")));
    }

    #[test]
    fn openai_body_uses_output_format_only_when_supported() {
        let args = test_args();
        let openai = test_config("open_ai", Some("https://api.openai.com/v1"));
        let mut zhipu = test_config("zhipu", Some("https://open.bigmodel.cn/api/paas/v4"));
        zhipu.model = Some("glm-image".into());
        zhipu.quality = Some("standard".into());

        let gpt_body = build_openai_images_body(&openai, &args, "gpt-image-2", "webp");
        assert_eq!(gpt_body["output_format"], "webp");
        assert!(gpt_body.get("response_format").is_none());

        let dalle_body = build_openai_images_body(&openai, &args, "dall-e-3", "png");
        assert!(dalle_body.get("output_format").is_none());
        assert_eq!(dalle_body["response_format"], "b64_json");

        let zhipu_body = build_openai_images_body(&zhipu, &args, "glm-image", "png");
        assert!(zhipu_body.get("output_format").is_none());
        assert!(zhipu_body.get("response_format").is_none());
        assert!(zhipu_body.get("quality").is_none());
        let mut explicit = args;
        explicit.quality = Some("standard".into());
        assert!(validate_image_options(
            &zhipu,
            &explicit,
            "glm-image",
            ImageProvider::OpenAi,
            "png"
        )
        .is_err());
    }

    #[test]
    fn generated_images_materialize_as_transient_previews() {
        let mut args = test_args();
        args.filename = Some("launch poster".to_string());

        let (preview_path, suggested_filename) =
            resolve_preview_path(&args, "png").expect("preview path");

        assert_eq!(suggested_filename, "launch poster.png");
        assert!(preview_path.starts_with(
            std::env::temp_dir()
                .join("nexa")
                .join("generated-image-previews")
        ));
        assert!(!preview_path.to_string_lossy().contains("generated-images"));
    }

    #[test]
    fn generated_image_suggested_filename_matches_actual_format() {
        let mut args = test_args();
        args.filename = Some("launch poster.jpg".to_string());

        let (_preview_path, suggested_filename) =
            resolve_preview_path(&args, "png").expect("preview path");

        assert_eq!(suggested_filename, "launch poster.png");
    }
}
