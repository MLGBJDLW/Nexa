//! Shared text-to-speech provider/model preset catalog and live voice discovery.

use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::Duration;

use reqwest::header::{ACCEPT, CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::app_settings::TextToSpeechConfig;
use crate::error::CoreError;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsProviderPreset {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub api_style: String,
    #[serde(default = "default_true")]
    pub requires_api_key: bool,
    #[serde(default)]
    pub local: bool,
    pub base_url: String,
    pub description: String,
    pub models: Vec<TtsCatalogItem>,
    pub voices: Vec<TtsCatalogItem>,
    #[serde(default, skip_serializing)]
    voice_groups: Vec<TtsVoiceGroup>,
    pub output_formats: Vec<String>,
    #[serde(default)]
    pub speed_range: Option<[f32; 2]>,
    #[serde(default)]
    pub last_verified_at: String,
    #[serde(default)]
    pub documentation_urls: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TtsVoiceGroup {
    model_ids: Vec<String>,
    voices: Vec<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsCatalogItem {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default)]
    pub recommended: bool,
    #[serde(default)]
    pub model_ids: Vec<String>,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub gender: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub preview_url: Option<String>,
    #[serde(default)]
    pub max_input_characters: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_formats: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_range: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub voice_optional: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pcm_sample_rate_hz: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_voice_ids: Vec<String>,
}

impl TtsCatalogItem {
    pub(crate) fn voice_removed(&self, voice: &str) -> bool {
        self.removed_voice_ids.iter().any(|id| id == voice.trim())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TtsVoiceCatalogEntry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub recommended: bool,
    pub source: String,
    #[serde(default)]
    pub model_ids: Vec<String>,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub gender: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub preview_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TtsVoiceCatalogSnapshot {
    pub provider: String,
    pub api_style: String,
    #[serde(default)]
    pub base_url: Option<String>,
    pub model: String,
    pub voices: Vec<TtsVoiceCatalogEntry>,
    pub refreshed_at: String,
    pub live_discovery_succeeded: bool,
}

const TTS_PROVIDER_PRESETS_JSON: &str = include_str!("../../../shared/tts-provider-presets.json");

pub fn load_tts_provider_presets() -> Result<Vec<TtsProviderPreset>, serde_json::Error> {
    let mut presets: Vec<TtsProviderPreset> = serde_json::from_str(TTS_PROVIDER_PRESETS_JSON)?;
    for preset in &mut presets {
        for group in std::mem::take(&mut preset.voice_groups) {
            preset
                .voices
                .extend(group.voices.into_iter().map(|id| TtsCatalogItem {
                    name: id.clone(),
                    id,
                    model_ids: group.model_ids.clone(),
                    ..Default::default()
                }));
        }
    }
    Ok(presets)
}

pub(crate) fn cached_tts_provider_presets() -> Result<&'static [TtsProviderPreset], CoreError> {
    static PRESETS: OnceLock<Result<Vec<TtsProviderPreset>, String>> = OnceLock::new();
    PRESETS
        .get_or_init(|| load_tts_provider_presets().map_err(|error| error.to_string()))
        .as_ref()
        .map(Vec::as_slice)
        .map_err(|error| CoreError::Parse(format!("Invalid speech catalog: {error}")))
}

pub fn tts_api_base_url(config: &TextToSpeechConfig) -> String {
    config
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| match config.api_style.as_str() {
            "deepgram_aura_speech" => "https://api.deepgram.com/v1".to_string(),
            "deepgram_flux_speech" => "https://api.deepgram.com/v2".to_string(),
            "elevenlabs_speech" => "https://api.elevenlabs.io/v1".to_string(),
            "gemini_interactions_speech" => {
                "https://generativelanguage.googleapis.com/v1beta".to_string()
            }
            "minimax_speech" => "https://api.minimax.io/v1".to_string(),
            "mistral_speech" | "mistral_realtime_speech" => "https://api.mistral.ai/v1".to_string(),
            "azure_speech" => {
                "https://eastus.tts.speech.microsoft.com/cognitiveservices/v1".to_string()
            }
            "dashscope_speech" => {
                "https://dashscope.aliyuncs.com/api/v1/services/audio/tts".to_string()
            }
            "openai_speech" if config.provider == "openrouter" => {
                "https://openrouter.ai/api/v1".to_string()
            }
            _ => "https://api.openai.com/v1".to_string(),
        })
}

fn dashscope_tts_region(mut endpoint: reqwest::Url) -> Option<&'static str> {
    if !matches!(
        endpoint.path().trim_end_matches('/'),
        "" | "/api-ws/v1"
            | "/api-ws/v1/inference"
            | "/api/v1/services/audio/tts"
            | "/api/v1/services/audio/tts/SpeechSynthesizer"
    ) {
        return None;
    }
    if endpoint.scheme() == "wss" {
        endpoint.set_scheme("https").ok()?;
    }
    endpoint.set_path("/compatible-mode/v1");
    crate::provider_catalog::alibaba_model_catalog_region(endpoint.as_str())
}

pub fn tts_catalog_preset_for_endpoint(
    config: &TextToSpeechConfig,
) -> Option<&'static TtsProviderPreset> {
    let endpoint = reqwest::Url::parse(&tts_api_base_url(config))
        .ok()
        .filter(|url| {
            url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
        });
    cached_tts_provider_presets().ok()?.iter().find(|preset| {
        if preset.provider != config.provider || preset.api_style != config.api_style {
            return false;
        }
        if preset.local {
            return true;
        }
        let Some(url) = endpoint.as_ref() else {
            return false;
        };
        if reqwest::Url::parse(&preset.base_url).is_ok_and(|known| {
            url.origin() == known.origin()
                && url.path().trim_end_matches('/') == known.path().trim_end_matches('/')
        }) {
            return true;
        }
        preset.api_style == "dashscope_speech"
            && matches!(
                dashscope_tts_region(url.clone()),
                Some("cn-beijing" | "ap-southeast-1")
            )
    })
}

pub fn tts_catalog_model(
    config: &TextToSpeechConfig,
    model: &str,
) -> Option<&'static TtsCatalogItem> {
    tts_catalog_preset_for_endpoint(config)?
        .models
        .iter()
        .find(|item| item.id == model.trim())
}

/// Match the settings picker when an agent overrides only the model. Never
/// reinterpret a private voice ID or silently replace an explicit choice.
pub(crate) fn tts_voice_for_request<'a>(
    config: &'a TextToSpeechConfig,
    model: &str,
    voice_override: Option<&'a str>,
) -> &'a str {
    if let Some(voice) = voice_override
        .map(str::trim)
        .filter(|voice| !voice.is_empty())
    {
        return voice;
    }
    let current = config.voice.trim();
    if config.api_style != "dashscope_speech" || model == config.model.trim() {
        return current;
    }
    let Some(preset) = tts_catalog_preset_for_endpoint(config) else {
        return current;
    };
    if !preset
        .voices
        .iter()
        .any(|voice| voice.id == current && !catalog_item_matches_model(voice, model))
    {
        return current;
    }
    preset
        .voices
        .iter()
        .filter(|voice| catalog_item_matches_model(voice, model))
        .min_by_key(|voice| !voice.recommended)
        .map_or(current, |voice| voice.id.as_str())
}

/// Curated constraints apply to known model IDs only. Private models and voices
/// stay editable; a known system voice cannot cross a documented model boundary.
pub fn validate_tts_selection(
    config: &TextToSpeechConfig,
    model: &str,
    voice: &str,
    text: &str,
) -> Result<(), CoreError> {
    if config.provider == "qwen" && model.trim() == "qwen-audio-4-tts" {
        // The Next audio-generation route sends text_prompt without a voice.
        // Qwen Audio 4 requires a voice-bound SpeechSynthesizer task.
        if let Some(region) = reqwest::Url::parse(&tts_api_base_url(config))
            .ok()
            .and_then(dashscope_tts_region)
        {
            if !matches!(region, "cn-beijing" | "ap-southeast-1") {
                return Err(CoreError::InvalidInput(
                    "Qwen Audio 4 TTS requires a Beijing or Singapore speech endpoint.".into(),
                ));
            }
            if config.api_style == "dashscope_audio_generation" || voice.trim().is_empty() {
                return Err(CoreError::InvalidInput(
                    "Choose Alibaba CosyVoice / Qwen TTS and a voice for Qwen Audio 4 TTS.".into(),
                ));
            }
        }
    }
    let Some(preset) = tts_catalog_preset_for_endpoint(config) else {
        return Ok(());
    };
    let Some(selected_model) = preset.models.iter().find(|item| item.id == model.trim()) else {
        return Ok(());
    };
    if selected_model.status.as_deref() == Some("removed") {
        return Err(CoreError::InvalidInput(format!(
            "Speech model '{model}' has been retired by this provider. Choose another model in Settings."
        )));
    }
    if selected_model.voice_removed(voice) {
        return Err(CoreError::InvalidInput(
            "This voice is no longer available for the selected speech model. Choose another voice in Settings.".into(),
        ));
    }
    if preset.id == "openrouter" && !selected_model.voice_optional && voice.trim().is_empty() {
        return Err(CoreError::InvalidInput(format!(
            "Select a voice for {model} in Speech settings."
        )));
    }
    if let Some(limit) = selected_model.max_input_characters {
        if text.chars().count() > limit {
            return Err(CoreError::InvalidInput(format!(
                "Nexa limits speech requests with {model} to {limit} characters. Split the text into shorter passages."
            )));
        }
    }
    let formats = selected_model
        .output_formats
        .as_ref()
        .unwrap_or(&preset.output_formats);
    if !formats
        .iter()
        .any(|format| format == config.output_format.trim())
    {
        return Err(CoreError::InvalidInput(format!(
            "{} does not support '{}' audio in Nexa. Select {}.",
            preset.name,
            config.output_format,
            formats.join(", ")
        )));
    }
    if preset
        .voices
        .iter()
        .any(|item| item.id == voice.trim() && !catalog_item_matches_model(item, model))
    {
        return Err(CoreError::InvalidInput(format!(
            "Voice '{voice}' is not compatible with {model}. Select a voice for that model in Speech settings."
        )));
    }
    Ok(())
}

pub fn tts_request_speed(config: &TextToSpeechConfig, requested: f32) -> f32 {
    tts_request_speed_for_model(config, &config.model, requested)
}

pub(crate) fn tts_request_speed_for_model(
    config: &TextToSpeechConfig,
    model: &str,
    requested: f32,
) -> f32 {
    let [min, max] = tts_catalog_preset_for_endpoint(config)
        .and_then(|preset| {
            preset
                .models
                .iter()
                .find(|item| item.id == model.trim())
                .and_then(|item| item.speed_range)
                .or(preset.speed_range)
        })
        .unwrap_or([0.5, 2.0]);
    if requested.is_finite() {
        requested.clamp(min, max)
    } else {
        1.0
    }
}

pub fn supports_dynamic_tts_voice_catalog(api_style: &str) -> bool {
    matches!(
        api_style.trim(),
        "elevenlabs_speech" | "azure_speech" | "dashscope_speech" | "minimax_speech"
    )
}

pub fn is_openrouter_speech_endpoint(config: &TextToSpeechConfig) -> bool {
    config.provider == "openrouter"
        && tts_catalog_preset_for_endpoint(config).is_some_and(|preset| preset.id == "openrouter")
}

pub fn build_tts_voice_catalog(
    config: &TextToSpeechConfig,
    discovered: Option<Vec<TtsVoiceCatalogEntry>>,
    refreshed_at: impl Into<String>,
) -> TtsVoiceCatalogSnapshot {
    let mut matches = cached_tts_provider_presets()
        .unwrap_or_default()
        .iter()
        .filter(|preset| {
            preset.provider == config.provider && preset.api_style == config.api_style
        });
    let first = matches.next();
    let curated = if config.provider == "openrouter" && discovered.is_some() {
        // A successful operation-specific listing also reports withdrawn voices.
        None
    } else if matches.next().is_some() || config.provider == "openrouter" {
        tts_catalog_preset_for_endpoint(config)
    } else {
        first
    }
    .map(|preset| preset.voices.as_slice())
    .unwrap_or_default();
    let mut emitted = HashSet::new();
    let mut voices = Vec::new();
    let selected_model = tts_catalog_model(config, &config.model);
    let withdrawn = |id: &str| selected_model.is_some_and(|model| model.voice_removed(id));

    if let Some(live_voices) = discovered.as_ref() {
        for voice in live_voices {
            let normalized = normalize_voice_id(&voice.id);
            if normalized.is_empty()
                || withdrawn(&voice.id)
                || !voice_matches_model(voice, &config.model)
            {
                continue;
            }
            if emitted.insert(normalized) {
                voices.push(voice.clone());
            }
        }
    }

    for voice in curated {
        let normalized = normalize_voice_id(&voice.id);
        if normalized.is_empty()
            || withdrawn(&voice.id)
            || !catalog_item_matches_model(voice, &config.model)
            || !emitted.insert(normalized)
        {
            continue;
        }
        voices.push(TtsVoiceCatalogEntry {
            id: voice.id.clone(),
            name: voice.name.clone(),
            recommended: voice.recommended,
            source: "curated".to_string(),
            model_ids: voice.model_ids.clone(),
            languages: voice.languages.clone(),
            gender: voice.gender.clone(),
            description: voice.description.clone(),
            preview_url: voice.preview_url.clone(),
        });
    }

    TtsVoiceCatalogSnapshot {
        provider: config.provider.trim().to_string(),
        api_style: config.api_style.trim().to_string(),
        base_url: config
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned),
        model: config.model.trim().to_string(),
        voices,
        refreshed_at: refreshed_at.into(),
        live_discovery_succeeded: discovered.is_some(),
    }
}

pub async fn discover_tts_voices(
    config: &TextToSpeechConfig,
) -> Result<Vec<TtsVoiceCatalogEntry>, CoreError> {
    let openrouter = is_openrouter_speech_endpoint(config);
    if !openrouter && config.api_key.trim().is_empty() {
        return Err(CoreError::InvalidInput(
            "A provider API key is required to refresh voices.".into(),
        ));
    }
    let client = reqwest::Client::builder()
        .user_agent(crate::USER_AGENT)
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| {
            CoreError::InvalidInput(format!("Failed to build HTTP client: {error}"))
        })?;

    if openrouter {
        // This public directory is sufficient. Keep the account key off this request.
        let catalog = read_json_response(
            client.get("https://openrouter.ai/api/v1/audio/speech/models"),
            "OpenRouter",
            "",
        )
        .await?;
        return openrouter_catalog_voices(&catalog, config);
    }
    match config.api_style.trim() {
        "elevenlabs_speech" => discover_elevenlabs_voices(&client, config).await,
        "azure_speech" => discover_azure_voices(&client, config).await,
        "dashscope_speech" => discover_dashscope_voices(&client, config).await,
        "minimax_speech" => discover_minimax_voices(&client, config).await,
        value => Err(CoreError::InvalidInput(format!(
            "Provider style '{value}' does not expose a dynamic voice catalog."
        ))),
    }
}

fn openrouter_catalog_voices(
    catalog: &Value,
    config: &TextToSpeechConfig,
) -> Result<Vec<TtsVoiceCatalogEntry>, CoreError> {
    fn voice_values(row: &Value) -> Result<&[Value], CoreError> {
        let voice = row["output_modalities"]
            .as_array()
            .and_then(|outputs| outputs.iter().find(|output| output["type"] == "speech"))
            .and_then(|output| output["supported_parameters"].get("voice"));
        match voice.and_then(|parameter| parameter["type"].as_str()) {
            Some("unknown") => Ok(&[]),
            Some("enum") => voice
                .and_then(|parameter| parameter["values"].as_array())
                .map(Vec::as_slice)
                .ok_or_else(|| {
                    CoreError::Parse("OpenRouter speech directory lacks voice values.".into())
                }),
            _ => Err(CoreError::Parse(
                "OpenRouter speech directory lacks voice capabilities.".into(),
            )),
        }
    }
    let model_id = config.model.trim();
    let model = catalog["data"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["id"].as_str() == Some(model_id)))
        .ok_or_else(|| {
            CoreError::InvalidInput("Model is absent from OpenRouter's speech directory.".into())
        })?;
    let endpoints = model["endpoints"].as_array().ok_or_else(|| {
        CoreError::Parse("OpenRouter speech directory lacks serving endpoints.".into())
    })?;
    let mut backends = Vec::new();
    for endpoint in endpoints {
        if endpoint["provider_slug"].as_str().is_none_or(str::is_empty) {
            return Err(CoreError::Parse(
                "OpenRouter speech directory lacks a provider slug.".into(),
            ));
        }
        backends.push(
            voice_values(endpoint)?
                .iter()
                .filter_map(Value::as_str)
                .collect::<HashSet<_>>(),
        );
    }
    let mut voices = Vec::new();
    for value in voice_values(model)? {
        let Some(id) = value.as_str().filter(|id| !id.trim().is_empty()) else {
            continue;
        };
        // The gateway can choose any serving backend for this model.
        if !backends.is_empty() && backends.iter().all(|ids| ids.contains(id)) {
            voices.push(TtsVoiceCatalogEntry {
                id: id.into(),
                name: id.into(),
                source: "discovered".into(),
                model_ids: vec![model_id.into()],
                recommended: false,
                languages: vec![],
                gender: None,
                description: None,
                preview_url: None,
            });
        }
    }
    Ok(voices)
}

async fn discover_elevenlabs_voices(
    client: &reqwest::Client,
    config: &TextToSpeechConfig,
) -> Result<Vec<TtsVoiceCatalogEntry>, CoreError> {
    let root = configured_base_url(config, "https://api.elevenlabs.io/v1");
    let root = root.trim_end_matches('/').trim_end_matches("/v1");
    let endpoint = format!("{root}/v2/voices?page_size=100&include_total_count=false&sort=name");
    let value = read_json_response(
        client
            .get(endpoint)
            .header("xi-api-key", config.api_key.trim())
            .header(ACCEPT, "application/json"),
        "ElevenLabs",
        &config.api_key,
    )
    .await?;

    Ok(value
        .get("voices")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|voice| {
            let id = voice.get("voice_id")?.as_str()?.trim();
            if id.is_empty() {
                return None;
            }
            let mut languages = voice
                .get("verified_languages")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|language| {
                    language
                        .get("locale")
                        .or_else(|| language.get("language"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .collect::<Vec<_>>();
            languages.sort();
            languages.dedup();
            Some(TtsVoiceCatalogEntry {
                id: id.to_string(),
                name: voice
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(id)
                    .to_string(),
                recommended: false,
                source: "discovered".to_string(),
                // ElevenLabs exposes high-quality recommendations rather than
                // a complete compatibility matrix; treating it as a hard
                // filter would hide valid account voices.
                model_ids: Vec::new(),
                languages,
                gender: voice
                    .pointer("/labels/gender")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                description: voice
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                preview_url: voice
                    .get("preview_url")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            })
        })
        .collect())
}

async fn discover_azure_voices(
    client: &reqwest::Client,
    config: &TextToSpeechConfig,
) -> Result<Vec<TtsVoiceCatalogEntry>, CoreError> {
    let base = configured_base_url(
        config,
        "https://eastus.tts.speech.microsoft.com/cognitiveservices/v1",
    );
    let endpoint = if base.contains(".tts.speech.microsoft.com/cognitiveservices/v1") {
        base.replace("/cognitiveservices/v1", "/cognitiveservices/voices/list")
    } else if base.contains("/cognitiveservices/v1") {
        base.replace(
            "/cognitiveservices/v1",
            "/tts/cognitiveservices/voices/list",
        )
    } else {
        format!(
            "{}/tts/cognitiveservices/voices/list",
            base.trim_end_matches('/')
        )
    };
    let value = read_json_response(
        client
            .get(endpoint)
            .header("Ocp-Apim-Subscription-Key", config.api_key.trim())
            .header(ACCEPT, "application/json"),
        "Azure Speech",
        &config.api_key,
    )
    .await?;

    Ok(value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|voice| {
            let id = voice
                .get("ShortName")
                .or_else(|| voice.get("Name"))?
                .as_str()?
                .trim();
            if id.is_empty() {
                return None;
            }
            Some(TtsVoiceCatalogEntry {
                id: id.to_string(),
                name: voice
                    .get("DisplayName")
                    .and_then(Value::as_str)
                    .unwrap_or(id)
                    .to_string(),
                recommended: false,
                source: "discovered".to_string(),
                model_ids: Vec::new(),
                languages: voice
                    .get("Locale")
                    .and_then(Value::as_str)
                    .map(|value| vec![value.to_string()])
                    .unwrap_or_default(),
                gender: voice
                    .get("Gender")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                description: voice
                    .pointer("/VoiceTag/VoicePersonalities/0")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                preview_url: None,
            })
        })
        .collect())
}

async fn discover_minimax_voices(
    client: &reqwest::Client,
    config: &TextToSpeechConfig,
) -> Result<Vec<TtsVoiceCatalogEntry>, CoreError> {
    let base = configured_base_url(config, "https://api.minimax.io/v1");
    let endpoint = format!("{}/get_voice", base.trim_end_matches('/'));
    let value = read_json_response(
        client
            .post(endpoint)
            .bearer_auth(config.api_key.trim())
            .header(CONTENT_TYPE, "application/json")
            .json(&json!({ "voice_type": "all" })),
        "MiniMax",
        &config.api_key,
    )
    .await?;

    let mut voices = Vec::new();
    for key in ["system_voice", "voice_cloning", "voice_generation"] {
        for voice in value
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(id) = voice.get("voice_id").and_then(Value::as_str) else {
                continue;
            };
            let id = id.trim();
            if id.is_empty() {
                continue;
            }
            voices.push(TtsVoiceCatalogEntry {
                id: id.to_string(),
                name: voice
                    .get("voice_name")
                    .and_then(Value::as_str)
                    .unwrap_or(id)
                    .to_string(),
                recommended: false,
                source: "discovered".to_string(),
                model_ids: Vec::new(),
                languages: Vec::new(),
                gender: None,
                description: voice
                    .get("description")
                    .and_then(Value::as_array)
                    .and_then(|items| items.first())
                    .and_then(Value::as_str)
                    .map(str::to_string),
                preview_url: None,
            });
        }
    }
    Ok(voices)
}

fn dashscope_voice_endpoint(base: &str) -> Result<reqwest::Url, CoreError> {
    let mut url = reqwest::Url::parse(base).map_err(|e| CoreError::InvalidInput(e.to_string()))?;
    // List cloned voices on the same workspace, even for a saved HTTP
    // SpeechSynthesizer URL. Leave custom gateway prefixes intact.
    let path = url.path().trim_end_matches('/');
    let listing = if let Some(prefix) = path
        .strip_suffix("/api-ws/v1/inference")
        .or_else(|| path.strip_suffix("/api-ws/v1"))
    {
        format!("{prefix}/api/v1/services/audio/tts/customization")
    } else if path.is_empty() && dashscope_tts_region(url.clone()).is_some() {
        "/api/v1/services/audio/tts/customization".to_string()
    } else if let Some(prefix) = path.strip_suffix("/tts/SpeechSynthesizer") {
        format!("{prefix}/tts/customization")
    } else if path.ends_with("/tts") {
        format!("{path}/customization")
    } else {
        return Ok(url);
    };
    if matches!(url.scheme(), "wss" | "ws") {
        let scheme = if url.scheme() == "wss" {
            "https"
        } else {
            "http"
        };
        url.set_scheme(scheme)
            .map_err(|_| CoreError::InvalidInput("Invalid DashScope URL scheme".into()))?;
    }
    url.set_path(&listing);
    Ok(url)
}

async fn discover_dashscope_voices(
    client: &reqwest::Client,
    config: &TextToSpeechConfig,
) -> Result<Vec<TtsVoiceCatalogEntry>, CoreError> {
    let endpoint = dashscope_voice_endpoint(&configured_base_url(
        config,
        "https://dashscope.aliyuncs.com/api/v1/services/audio/tts",
    ))?;
    let qwen = config.model.to_ascii_lowercase().starts_with("qwen3-tts");
    let (model, action) = if qwen {
        ("qwen-voice-design", "list")
    } else {
        ("voice-enrollment", "list_voice")
    };
    let value = read_json_response(
        client
            .post(endpoint)
            .bearer_auth(config.api_key.trim())
            .header(CONTENT_TYPE, "application/json")
            .json(&json!({
                "model": model,
                "input": { "action": action, "page_size": 100, "page_index": 0 }
            })),
        "DashScope",
        &config.api_key,
    )
    .await?;

    Ok(value
        .pointer("/output/voice_list")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|voice| {
            if voice
                .get("status")
                .and_then(Value::as_str)
                .is_some_and(|status| !status.eq_ignore_ascii_case("ok"))
            {
                return None;
            }
            let id = voice
                .get("voice_id")
                .or_else(|| voice.get("voice"))?
                .as_str()?
                .trim();
            if id.is_empty() {
                return None;
            }
            Some(TtsVoiceCatalogEntry {
                id: id.to_string(),
                name: voice
                    .get("preferred_name")
                    .and_then(Value::as_str)
                    .unwrap_or(id)
                    .to_string(),
                recommended: false,
                source: "discovered".to_string(),
                model_ids: voice
                    .get("target_model")
                    .and_then(Value::as_str)
                    .map(|value| vec![value.to_string()])
                    .unwrap_or_default(),
                languages: voice
                    .get("language")
                    .and_then(Value::as_str)
                    .map(|value| vec![value.to_string()])
                    .unwrap_or_default(),
                gender: None,
                description: voice
                    .get("voice_prompt")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                preview_url: None,
            })
        })
        .collect())
}

async fn read_json_response(
    request: reqwest::RequestBuilder,
    provider: &str,
    credential: &str,
) -> Result<Value, CoreError> {
    const MAX_CATALOG_BYTES: usize = 4 * 1024 * 1024;
    let mut response =
        crate::speech_http::send(request, &format!("{provider} voice discovery"), credential)
            .await?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| {
        CoreError::Llm(format!(
            "Failed to read {provider} voice catalog: {}",
            error.without_url()
        ))
    })? {
        if bytes.len().saturating_add(chunk.len()) > MAX_CATALOG_BYTES {
            return Err(CoreError::Llm(format!(
                "{provider} voice catalog exceeds the {MAX_CATALOG_BYTES}-byte safety limit."
            )));
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|error| {
        CoreError::Llm(format!(
            "{provider} returned invalid voice metadata: {error}"
        ))
    })
}

fn configured_base_url(config: &TextToSpeechConfig, fallback: &str) -> String {
    config
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(fallback)
        .to_string()
}

fn normalize_voice_id(value: &str) -> String {
    value.trim().to_string()
}

fn voice_matches_model(voice: &TtsVoiceCatalogEntry, model: &str) -> bool {
    voice.model_ids.is_empty()
        || voice
            .model_ids
            .iter()
            .any(|candidate| candidate == model.trim())
}

fn catalog_item_matches_model(voice: &TtsCatalogItem, model: &str) -> bool {
    voice.model_ids.is_empty()
        || voice
            .model_ids
            .iter()
            .any(|candidate| candidate == model.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_catalog_has_fast_defaults_and_voices() {
        let presets = load_tts_provider_presets().expect("valid tts provider catalog");
        for preset in presets {
            assert!(!preset.documentation_urls.is_empty());
            assert!(!preset.last_verified_at.is_empty());
            if preset.id == "openai" {
                // The Speech endpoint has no active replacement; Realtime is a
                // different protocol. Retain deprecated choices for explicit use.
                assert!(preset
                    .models
                    .iter()
                    .all(|model| model.status.as_deref() == Some("deprecated")));
                assert!(!preset.models.iter().any(|model| model.recommended));
            } else {
                assert!(preset.models.iter().any(|model| model.recommended));
            }
            if preset.provider == "deepgram" {
                assert!(preset.voices.is_empty());
                assert!(preset
                    .models
                    .iter()
                    .all(|m| m.voice_optional && m.max_input_characters == Some(2000)));
                let (base, example) = match preset.api_style.as_str() {
                    "deepgram_aura_speech" => ("https://api.deepgram.com/v1", "aura-2-thalia-en"),
                    "deepgram_flux_speech" => ("https://api.deepgram.com/v2", "flux-bo-zh"),
                    _ => panic!("unexpected Deepgram speech route"),
                };
                assert_eq!(preset.base_url, base);
                assert!(preset.models.iter().any(|m| m.id == example));
            } else if preset.api_style == "dashscope_audio_generation" {
                // TTS Next describes the voice in text_prompt instead of a voice ID.
                assert!(preset.voices.is_empty());
            } else {
                assert!(preset.voices.iter().any(|voice| voice.recommended));
            }
        }
        let local = load_tts_provider_presets()
            .expect("valid tts provider catalog")
            .into_iter()
            .find(|preset| preset.id == "sherpa-onnx")
            .expect("sherpa-onnx preset");
        assert!(local.local);
        assert!(!local.requires_api_key);
        let siliconflow = load_tts_provider_presets()
            .expect("valid tts provider catalog")
            .into_iter()
            .find(|preset| preset.id == "siliconflow")
            .expect("SiliconFlow preset");
        assert_eq!(siliconflow.models[0].id, "fnlp/MOSS-TTSD-v0.5");
        assert_eq!(siliconflow.voices[0].id, "fnlp/MOSS-TTSD-v0.5:alex");
    }

    #[test]
    fn catalog_filters_curated_voices_by_selected_model() {
        let mut config = TextToSpeechConfig::default();
        config.provider = "groq".into();
        config.api_style = "openai_speech".into();
        config.base_url = Some("https://api.groq.com/openai/v1".into());
        config.model = "canopylabs/orpheus-arabic-saudi".into();

        let snapshot = build_tts_voice_catalog(&config, None, "2026-07-31T09:00:00Z");
        assert!(!snapshot.live_discovery_succeeded);
        assert!(snapshot.voices.iter().any(|voice| voice.id == "fahad"));
        assert!(snapshot.voices.iter().any(|voice| voice.id == "lulwa"));
        assert!(!snapshot.voices.iter().any(|voice| voice.id == "hannah"));
    }

    #[test]
    fn live_account_voice_precedes_curated_fallbacks() {
        let mut config = TextToSpeechConfig::default();
        config.provider = "minimax".into();
        config.api_style = "minimax_speech".into();
        config.base_url = Some("https://api.minimax.io/v1".into());
        config.model = "speech-2.8-turbo".into();
        let live = TtsVoiceCatalogEntry {
            id: "private-voice".into(),
            name: "Private Voice".into(),
            recommended: false,
            source: "discovered".into(),
            model_ids: Vec::new(),
            languages: vec!["zh-CN".into()],
            gender: None,
            description: None,
            preview_url: None,
        };

        let snapshot = build_tts_voice_catalog(&config, Some(vec![live]), "2026-07-31T09:00:00Z");
        assert!(snapshot.live_discovery_succeeded);
        assert_eq!(snapshot.voices[0].id, "private-voice");
        assert!(snapshot
            .voices
            .iter()
            .any(|voice| voice.id == "male-qn-qingse"));
        assert!(supports_dynamic_tts_voice_catalog("minimax_speech"));
        assert!(!supports_dynamic_tts_voice_catalog("openai_speech"));
    }

    #[test]
    fn openrouter_speech_matches_the_serving_route_in_saved_connections() {
        let mut config = TextToSpeechConfig {
            provider: "openrouter".into(),
            api_style: "openai_speech".into(),
            base_url: Some("https://OPENROUTER.AI:443/api/v1/".into()),
            ..Default::default()
        };
        assert!(is_openrouter_speech_endpoint(&config));
        for endpoint in [
            "https://user@openrouter.ai/api/v1",
            "https://openrouter.ai/api/v1?",
            "https://openrouter.ai/other",
        ] {
            config.base_url = Some(endpoint.into());
            assert!(!is_openrouter_speech_endpoint(&config));
            assert!(build_tts_voice_catalog(&config, None, "now")
                .voices
                .is_empty());
        }
    }

    #[test]
    fn withdrawn_openrouter_voice_is_scoped_to_its_model_and_endpoint() {
        let mut config = TextToSpeechConfig {
            provider: "openrouter".into(),
            api_style: "openai_speech".into(),
            model: "canopylabs/orpheus-3b-0.1-ft".into(),
            voice: "zoe".into(),
            api_key: "fixture-key".into(),
            output_format: "mp3".into(),
            base_url: Some("https://openrouter.ai/api/v1/".into()),
            ..Default::default()
        };
        assert!(!config.is_configured());
        assert_eq!(config.voice, "zoe");
        let mut voices = build_tts_voice_catalog(&config, None, "now").voices;
        let mut stale = voices.first().unwrap().clone();
        stale.id = "zoe".into();
        voices.push(stale);
        let catalog = build_tts_voice_catalog(&config, Some(voices), "now");
        assert!(catalog.voices.iter().any(|voice| voice.id == "tara"));
        assert!(!catalog.voices.iter().any(|voice| voice.id == "zoe"));
        config.voice = "tara".into();
        assert!(config.is_configured());
        assert!(validate_tts_selection(&config, &config.model, " zoe ", "hello").is_err());
        validate_tts_selection(&config, &config.model, "new-account-voice", "hello").unwrap();
        validate_tts_selection(&config, "private/model", "zoe", "hello").unwrap();
        config.voice = "zoe".into();
        config.base_url = Some("https://private.example/v1".into());
        assert!(config.is_configured());
        validate_tts_selection(&config, &config.model, &config.voice, "hello").unwrap();
    }

    #[test]
    fn openrouter_catalog_uses_exact_model_and_eligible_backend_voices() {
        let config = TextToSpeechConfig {
            provider: "openrouter".into(),
            api_style: "openai_speech".into(),
            model: "canopylabs/orpheus-3b-0.1-ft".into(),
            base_url: Some("https://openrouter.ai/api/v1".into()),
            ..Default::default()
        };
        let speech = |voices: &[&str]| json!([{"type":"speech","supported_parameters":{"voice":{"type":"enum","values":voices}}}]);
        let mut catalog = json!({"data": [
            {"id":"different-model","output_modalities":speech(&["wrong"])},
            {"id":config.model,"output_modalities":speech(&["zoe","new-shared","only-one"]),
             "endpoints":[{"provider_slug":"together","output_modalities":speech(&["zoe","new-shared","only-one"])},
                          {"provider_slug":"deepinfra/us","output_modalities":speech(&["new-shared"])}]}
        ]});
        let discovered = openrouter_catalog_voices(&catalog, &config).unwrap();
        let snapshot = build_tts_voice_catalog(&config, Some(discovered), "now");
        assert_eq!(
            snapshot
                .voices
                .iter()
                .map(|v| v.id.as_str())
                .collect::<Vec<_>>(),
            ["new-shared"]
        );
        catalog["data"][1]["endpoints"] = json!([]);
        assert!(openrouter_catalog_voices(&catalog, &config)
            .unwrap()
            .is_empty());
        catalog["data"][1]["output_modalities"] =
            json!([{"type":"speech","supported_parameters":{"voice":{"type":"unknown"}}}]);
        assert!(openrouter_catalog_voices(&catalog, &config)
            .unwrap()
            .is_empty());
        catalog["data"][1]["output_modalities"] = json!([]);
        assert!(openrouter_catalog_voices(&catalog, &config).is_err());
        assert!(openrouter_catalog_voices(&json!({"data":[]}), &config).is_err());
    }

    #[test]
    fn qwen_audio4_binds_system_voices_to_the_synthesis_model_and_workspace() {
        let mut config = TextToSpeechConfig {
            provider: "qwen".into(),
            api_style: "dashscope_speech".into(),
            model: "qwen-audio-4-tts".into(),
            voice: "longanhuan_v4".into(),
            output_format: "mp3".into(),
            ..Default::default()
        };
        let catalog = build_tts_voice_catalog(&config, None, "2026-12-31");
        assert_eq!(catalog.voices.len(), 33);
        assert!(catalog.voices.iter().any(|v| v.id == "Ethan_v4"));
        for (region, path) in [
            ("cn-beijing", "api-ws/v1/inference"),
            (
                "ap-southeast-1",
                "api/v1/services/audio/tts/SpeechSynthesizer",
            ),
        ] {
            let host = format!("workspace.{region}.maas.aliyuncs.com");
            let url = format!("wss://{host}/{path}");
            config.base_url = Some(url.clone());
            assert_eq!(
                dashscope_voice_endpoint(&url).unwrap().as_str(),
                format!("https://{host}/api/v1/services/audio/tts/customization")
            );
            validate_tts_selection(&config, &config.model, &config.voice, "你好").unwrap();
            validate_tts_selection(&config, &config.model, "private-voice", "hello").unwrap();
            assert!(validate_tts_selection(&config, &config.model, "Emily_v3.1", "hello").is_err());
            assert!(validate_tts_selection(
                &config,
                "qwen-audio-3.1-tts-plus",
                &config.voice,
                "hello"
            )
            .is_err());
        }
        let previous = TextToSpeechConfig {
            model: "qwen-audio-3.1-tts-flash".into(),
            voice: "longanhuan_v3.1".into(),
            ..config.clone()
        };
        assert_eq!(
            tts_voice_for_request(&previous, &config.model, None),
            config.voice
        );
        assert_eq!(
            tts_voice_for_request(&previous, &config.model, Some("Claire_v4")),
            "Claire_v4"
        );
        assert_eq!(
            tts_voice_for_request(&previous, &config.model, Some("Emily_v3.1")),
            "Emily_v3.1"
        );
        assert!(validate_tts_selection(
            &config,
            &config.model,
            &config.voice,
            &"a".repeat(200_001)
        )
        .is_err());
        config.base_url =
            Some("https://workspace.eu-central-1.maas.aliyuncs.com/api-ws/v1/inference".into());
        assert!(validate_tts_selection(&config, &config.model, &config.voice, "hello").is_err());
        config.base_url = Some("https://workspace.cn-beijing.maas.aliyuncs.com/api/v1/services/audio/tts/SpeechSynthesizer".into());
        config.api_style = "dashscope_audio_generation".into();
        assert!(validate_tts_selection(&config, &config.model, "", "hello").is_err());
    }

    #[test]
    fn qwen_audio31_supports_beijing_and_singapore_with_model_specific_voices() {
        let mut config = TextToSpeechConfig {
            provider: "qwen".into(),
            api_style: "dashscope_speech".into(),
            model: "qwen-audio-3.1-tts-flash".into(),
            output_format: "mp3".into(),
            base_url: Some(
                "https://workspace.cn-beijing.maas.aliyuncs.com/api-ws/v1/inference".into(),
            ),
            ..Default::default()
        };
        validate_tts_selection(&config, &config.model, "Emily_v3.1", "hello").unwrap();
        assert!(
            validate_tts_selection(&config, &config.model, "longanhuan_v3.6", "hello").is_err()
        );
        for base in [
            "https://dashscope-intl.aliyuncs.com/api-ws/v1/inference",
            "https://workspace.ap-southeast-1.maas.aliyuncs.com/api-ws/v1/inference",
        ] {
            config.base_url = Some(base.into());
            validate_tts_selection(&config, &config.model, "Emily_v3.1", "hello").unwrap();
            validate_tts_selection(
                &config,
                "qwen-audio-3.1-tts-plus",
                "longanlingxin_v3.1",
                "hello",
            )
            .unwrap();
            assert!(validate_tts_selection(
                &config,
                "qwen-audio-3.1-tts-plus",
                "Emily_v3.1",
                "hello"
            )
            .is_err());
        }
    }

    #[test]
    fn documented_voice_model_boundaries_reject_system_mismatches_preserve_private_voices() {
        let mut config = TextToSpeechConfig {
            provider: "qwen".into(),
            api_style: "dashscope_speech".into(),
            model: "qwen-audio-3.0-tts-plus".into(),
            output_format: "mp3".into(),
            base_url: Some("https://dashscope.aliyuncs.com/api-ws/v1/inference".into()),
            ..Default::default()
        };
        let plus = build_tts_voice_catalog(&config, None, "2026-09-29");
        assert!(plus.voices.iter().any(|voice| voice.id == "longanlingxin"));
        assert!(!plus.voices.iter().any(|voice| voice.id == "longanfengyue"));
        assert!(!plus
            .voices
            .iter()
            .any(|voice| voice.id == "longanhuan_v3.6"));
        assert!(
            validate_tts_selection(&config, &config.model, "longanhuan_v3.6", "Hello.").is_err()
        );
        assert!(
            validate_tts_selection(&config, &config.model, "private-account-voice", "Hello.")
                .is_ok()
        );
        config.model = "cosyvoice-v3.5-flash".into();
        assert!(build_tts_voice_catalog(&config, None, "2026-09-29")
            .voices
            .is_empty());
        config.model = "cosyvoice-v3-flash".into();
        assert!(build_tts_voice_catalog(&config, None, "2026-09-29")
            .voices
            .iter()
            .any(|voice| voice.id == "longanyang"));
        config = TextToSpeechConfig {
            model: "tts-1".into(),
            ..Default::default()
        };
        assert!(validate_tts_selection(&config, &config.model, "marin", "Hello.").is_err());
        assert!(validate_tts_selection(&config, &config.model, "coral", "Hello.").is_ok());
    }

    #[test]
    fn voice_ids_remain_case_sensitive_and_limits_are_provider_specific() {
        assert_ne!(
            normalize_voice_id("PrivateVoice"),
            normalize_voice_id("privatevoice")
        );
        let config = TextToSpeechConfig {
            provider: "groq".into(),
            base_url: Some("https://api.groq.com/openai/v1".into()),
            model: "canopylabs/orpheus-v1-english".into(),
            ..Default::default()
        };
        assert!(
            validate_tts_selection(&config, &config.model, "hannah", &"中".repeat(201)).is_err()
        );
        assert!(
            validate_tts_selection(&config, &config.model, "hannah", &"中".repeat(200)).is_ok()
        );
        assert_eq!(tts_request_speed(&config, 1.8), 1.8);
        let eleven = TextToSpeechConfig {
            provider: "elevenlabs".into(),
            api_style: "elevenlabs_speech".into(),
            base_url: Some("https://api.elevenlabs.io/v1".into()),
            ..Default::default()
        };
        assert_eq!(tts_request_speed(&eleven, 2.0), 1.2);
        assert_eq!(tts_request_speed(&eleven, f32::NAN), 1.0);
        let custom = TextToSpeechConfig {
            base_url: Some("https://tenant.example/v1".into()),
            ..config
        };
        assert!(validate_tts_selection(
            &custom,
            &custom.model,
            "not-a-groq-voice",
            &"中".repeat(201)
        )
        .is_ok());
        assert_eq!(tts_request_speed(&custom, 1.8), 1.8);
    }

    #[test]
    fn empty_and_equivalent_urls_use_the_same_synthesis_constraints() {
        for base in [
            None,
            Some(""),
            Some("  "),
            Some("https://api.openai.com/v1/"),
        ] {
            let config = TextToSpeechConfig {
                base_url: base.map(str::to_string),
                model: "tts-1".into(),
                ..Default::default()
            };
            assert_eq!(
                tts_catalog_preset_for_endpoint(&config).unwrap().id,
                "openai"
            );
            assert!(validate_tts_selection(&config, "tts-1", "marin", "Hello").is_err());
        }
        let custom = TextToSpeechConfig {
            base_url: Some("https://api.openai.com.evil.example/v1".into()),
            ..Default::default()
        };
        assert!(tts_catalog_preset_for_endpoint(&custom).is_none());
    }
}
