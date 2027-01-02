#[path = "capability_links.rs"]
mod capability_links;
use crate::db::Database;
use crate::error::CoreError;
use crate::web_search::{WebSearchProviderProfile, WebSearchReranker};
pub use capability_links::CapabilityLinkPatch;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

const APP_CONFIG_KEY: &str = "app_config";
const UI_LOCALE_KEY: &str = "ui_locale";
const WIZARD_STATE_KEY: &str = "wizard_state";
const CURRENT_TOOL_VISIBILITY_DEFAULTS_VERSION: u32 = 3;
const CURRENT_DICTATION_DEFAULTS_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ImageGenerationSource {
    #[default]
    Auto,
    Subscription,
    ApiKey,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageGenerationConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_id: Option<String>,
    #[serde(default)]
    pub source: ImageGenerationSource,
    #[serde(default = "default_image_provider")]
    pub provider: String,
    #[serde(default = "default_image_api_style")]
    pub api_style: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_image_base_url_option")]
    pub base_url: Option<String>,
    #[serde(default = "default_image_model")]
    pub model: String,
    #[serde(default = "default_image_size_option")]
    pub size: Option<String>,
    #[serde(default)]
    pub quality: Option<String>,
    #[serde(default = "default_image_output_format_option")]
    pub output_format: Option<String>,
}

impl Default for ImageGenerationConfig {
    fn default() -> Self {
        Self {
            connection_id: None,
            source: ImageGenerationSource::Auto,
            provider: default_image_provider(),
            api_style: default_image_api_style(),
            api_key: String::new(),
            base_url: default_image_base_url_option(),
            model: default_image_model(),
            size: default_image_size_option(),
            quality: None,
            output_format: default_image_output_format_option(),
        }
    }
}

impl ImageGenerationConfig {
    pub fn is_configured(&self) -> bool {
        !self.api_key.trim().is_empty() && !self.model.trim().is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextToSpeechConfig {
    /// Optional saved model connection selected for this speech account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_id: Option<String>,
    #[serde(default = "default_tts_provider")]
    pub provider: String,
    #[serde(default = "default_tts_api_style")]
    pub api_style: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_tts_base_url_option")]
    pub base_url: Option<String>,
    #[serde(default = "default_tts_model")]
    pub model: String,
    #[serde(default = "default_tts_voice")]
    pub voice: String,
    #[serde(default = "default_tts_output_format")]
    pub output_format: String,
    #[serde(default = "default_tts_speed")]
    pub speed: f32,
    /// Local sherpa-onnx executable (a bare PATH command or absolute path).
    #[serde(default)]
    pub executable_path: Option<String>,
    /// Primary ONNX model file for local synthesis.
    #[serde(default)]
    pub model_path: Option<String>,
    /// Model token table used by VITS, Kokoro, and Kitten.
    #[serde(default)]
    pub tokens_path: Option<String>,
    /// Optional voices.bin used by multi-voice Kokoro and Kitten models.
    #[serde(default)]
    pub voices_path: Option<String>,
    /// Optional espeak-ng data directory bundled with a model.
    #[serde(default)]
    pub data_dir: Option<String>,
    /// Optional lexicon file or comma-separated lexicon files.
    #[serde(default)]
    pub lexicon_path: Option<String>,
    /// Local inference thread count.
    #[serde(default = "default_tts_num_threads")]
    pub num_threads: u32,
    /// Automatically read the final answer of each successful turn.
    #[serde(default)]
    pub auto_speak_final_answers: bool,
}

impl Default for TextToSpeechConfig {
    fn default() -> Self {
        Self {
            connection_id: None,
            provider: default_tts_provider(),
            api_style: default_tts_api_style(),
            api_key: String::new(),
            base_url: default_tts_base_url_option(),
            model: String::new(),
            voice: default_tts_voice(),
            output_format: default_tts_output_format(),
            speed: default_tts_speed(),
            executable_path: None,
            model_path: None,
            tokens_path: None,
            voices_path: None,
            data_dir: None,
            lexicon_path: None,
            num_threads: default_tts_num_threads(),
            auto_speak_final_answers: false,
        }
    }
}

impl TextToSpeechConfig {
    pub fn is_configured(&self) -> bool {
        if self.api_style == "sherpa_onnx" {
            let family = self.model.trim();
            let has_common_paths = self
                .executable_path
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
                && self
                    .model_path
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty())
                && self
                    .tokens_path
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty());
            let has_family_paths = !matches!(family, "kokoro" | "kitten")
                || self
                    .voices_path
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty());
            return has_common_paths && has_family_paths;
        }

        !self.api_key.trim().is_empty() && self.has_model_configuration()
    }

    pub fn has_model_configuration(&self) -> bool {
        !self.model.trim().is_empty()
            && if self.api_style == "dashscope_audio_generation" {
                self.base_url
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty())
            } else {
                let model = crate::tts_provider_catalog::tts_catalog_model(self, &self.model);
                if model.is_some_and(|model| model.status.as_deref() == Some("removed"))
                    || (matches!(
                        self.api_style.as_str(),
                        "deepgram_aura_speech" | "deepgram_flux_speech"
                    ) && (!self.voice.trim().is_empty() || self.output_format != "mp3"))
                {
                    false
                } else if self.voice.trim().is_empty() {
                    model.is_some_and(|model| model.voice_optional)
                } else {
                    model.is_none_or(|model| !model.voice_removed(&self.voice))
                }
            }
    }
}

/// Dedicated voice-input transcription settings. Media ingestion can inherit
/// this backend so microphone and file transcription share one provider
/// contract, while an explicit local-Whisper media override remains available.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechToTextConfig {
    /// Optional saved model connection selected for this speech account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_id: Option<String>,
    #[serde(default = "default_stt_provider")]
    pub provider: String,
    #[serde(default = "default_stt_api_style")]
    pub api_style: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_stt_base_url_option")]
    pub base_url: Option<String>,
    #[serde(default = "default_stt_model")]
    pub model: String,
    #[serde(default)]
    pub language: Option<String>,
    /// Local sherpa-onnx command line executable.
    #[serde(default)]
    pub executable_path: Option<String>,
    /// `sense_voice` for a single-model offline recognizer, or `zipformer`
    /// for encoder/decoder/joiner streaming models.
    #[serde(default = "default_stt_sherpa_model_family")]
    pub sherpa_model_family: String,
    #[serde(default)]
    pub model_path: Option<String>,
    #[serde(default)]
    pub tokens_path: Option<String>,
    #[serde(default)]
    pub encoder_path: Option<String>,
    #[serde(default)]
    pub decoder_path: Option<String>,
    #[serde(default)]
    pub joiner_path: Option<String>,
    #[serde(default = "default_stt_num_threads")]
    pub num_threads: u32,
}

impl Default for SpeechToTextConfig {
    fn default() -> Self {
        Self {
            connection_id: None,
            provider: default_stt_provider(),
            api_style: default_stt_api_style(),
            api_key: String::new(),
            base_url: default_stt_base_url_option(),
            model: default_stt_model(),
            language: None,
            executable_path: None,
            sherpa_model_family: default_stt_sherpa_model_family(),
            model_path: None,
            tokens_path: None,
            encoder_path: None,
            decoder_path: None,
            joiner_path: None,
            num_threads: default_stt_num_threads(),
        }
    }
}

impl SpeechToTextConfig {
    pub fn native_diarization(&self) -> bool {
        crate::speech_credentials::speech_input_presets()
            .iter()
            .find(|preset| preset.api_style == self.api_style)
            .and_then(|preset| preset.resolve_model(Some(&self.model)))
            .is_some_and(|model| model.native_diarization)
    }

    pub(crate) fn deepgram_language(&self) -> Option<&str> {
        let model = crate::speech_credentials::speech_input_presets()
            .iter()
            .find(|preset| preset.api_style == self.api_style)?
            .resolve_model(Some(&self.model))?;
        let language = self
            .language
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "auto");
        let Some(options) = &model.language_options else {
            return Some(language.unwrap_or("multi"));
        };
        match language {
            None => options.first(),
            Some(code) => options
                .iter()
                .find(|option| option.eq_ignore_ascii_case(code)),
        }
        .map(String::as_str)
    }

    /// The microphone's Qwen preset is realtime. Upgrade the old official
    /// file-only preset without changing the account, region, or custom URLs.
    fn normalize_dictation(&mut self) -> bool {
        if self.provider != "alibaba_model_studio"
            || self.api_style != "dashscope_asr"
            || self.model.trim() != "qwen3-asr-flash"
        {
            return false;
        }
        let Some(base) = self.base_url.as_deref() else {
            return false;
        };
        let Ok(mut url) = url::Url::parse(base.trim()) else {
            return false;
        };
        if url.scheme() != "https"
            || !matches!(
                url.host_str(),
                Some(
                    "dashscope.aliyuncs.com"
                        | "dashscope-intl.aliyuncs.com"
                        | "dashscope-us.aliyuncs.com"
                )
            )
            || url.path().trim_end_matches('/') != "/compatible-mode/v1"
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return false;
        }
        url.set_path("/api-ws/v1");
        self.base_url = Some(url.to_string());
        self.api_style = "dashscope_realtime_asr".to_string();
        self.model = "qwen3-asr-flash-realtime".to_string();
        true
    }

    pub fn is_configured(&self) -> bool {
        if crate::speech_to_text::retired_transcription_model(self) {
            return false;
        }
        match self.api_style.as_str() {
            "local_whisper" => true,
            "sherpa_onnx" => {
                let common = self
                    .executable_path
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty())
                    && self
                        .tokens_path
                        .as_deref()
                        .is_some_and(|value| !value.trim().is_empty());
                if self.sherpa_model_family == "zipformer" {
                    common
                        && [&self.encoder_path, &self.decoder_path, &self.joiner_path]
                            .into_iter()
                            .all(|path| {
                                path.as_deref()
                                    .is_some_and(|value| !value.trim().is_empty())
                            })
                } else {
                    common
                        && self
                            .model_path
                            .as_deref()
                            .is_some_and(|value| !value.trim().is_empty())
                }
            }
            "openai_realtime_transcription" | "mistral_realtime_asr" | "gemini_realtime_asr" => {
                crate::speech_credentials::speech_input_presets()
                    .iter()
                    .find(|preset| preset.api_style == self.api_style)
                    .and_then(|preset| preset.resolve_model(Some(&self.model)))
                    .is_some()
                    && !self.api_key.trim().is_empty()
                    && self
                        .base_url
                        .as_deref()
                        .is_some_and(|value| !value.trim().is_empty())
            }
            "tencent_realtime_asr" => {
                let mut parts = self.api_key.trim().split(':');
                crate::speech_credentials::speech_input_presets()
                    .iter()
                    .any(|preset| {
                        preset.api_style == self.api_style
                            && preset.resolve_model(Some(&self.model)).is_some()
                    })
                    && self.base_url.as_deref() == Some("wss://asr.cloud.tencent.com/asr/v2")
                    && parts
                        .next()
                        .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
                    && parts.next().is_some_and(|id| {
                        !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())
                    })
                    && parts
                        .next()
                        .is_some_and(|key| !key.is_empty() && !key.contains(char::is_whitespace))
                    && parts.next().is_none()
            }
            "deepgram_flux_realtime_asr" => {
                self.provider == "deepgram"
                    && !self.api_key.trim().is_empty()
                    && self.base_url.as_deref() == Some("wss://api.deepgram.com/v2/listen")
                    && self.deepgram_language().is_some()
            }
            "deepgram_realtime_asr" => {
                !self.api_key.trim().is_empty()
                    && matches!(
                        self.base_url.as_deref(),
                        Some(
                            "wss://api.deepgram.com/v1/listen"
                                | "wss://api.eu.deepgram.com/v1/listen"
                        )
                    )
                    && self.deepgram_language().is_some()
            }
            "dashscope_realtime_asr" => {
                crate::dashscope_speech::is_realtime_asr_model(&self.model)
                    && !self.api_key.trim().is_empty()
                    && self
                        .base_url
                        .as_deref()
                        .is_some_and(|value| !value.trim().is_empty())
            }
            "dashscope_streaming_asr" => {
                crate::dashscope_speech::is_streaming_asr_model(&self.model)
                    && !self.api_key.trim().is_empty()
                    && self.base_url.as_deref().is_some_and(|base| {
                        crate::dashscope_speech::streaming_model_available(base, &self.model)
                    })
            }
            "elevenlabs_asr" => {
                crate::speech_credentials::speech_input_presets()
                    .iter()
                    .any(|preset| {
                        preset.provider == self.provider
                            && preset.api_style == self.api_style
                            && preset.resolve_model(Some(&self.model)).is_some()
                    })
                    && !self.api_key.trim().is_empty()
                    && self
                        .base_url
                        .as_deref()
                        .is_some_and(|v| !v.trim().is_empty())
            }
            "dashscope_audio_asr"
                if self.model.trim() == crate::speech_to_text::QWEN_AUDIO_4_FILE_ASR =>
            {
                !self.api_key.trim().is_empty()
                    && self
                        .base_url
                        .as_deref()
                        .is_some_and(crate::speech_to_text::qwen4_file_asr_endpoint)
            }
            "openai_transcription"
            | "dashscope_asr"
            | "dashscope_audio_asr"
            | "gemini_interactions_asr"
            | "meta_asr" => {
                !self.api_key.trim().is_empty()
                    && !self.model.trim().is_empty()
                    && self
                        .base_url
                        .as_deref()
                        .is_some_and(|value| !value.trim().is_empty())
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebSearchConfig {
    #[serde(default)]
    pub execution_mode: crate::llm::native_search::SearchExecutionMode,
    #[serde(default)]
    pub provider_native_engine: crate::llm::native_search::ProviderNativeSearchEngine,
    #[serde(default)]
    pub provider_profile: WebSearchProviderProfile,
    #[serde(default)]
    pub reranker: WebSearchReranker,
    #[serde(default)]
    pub provider_mode: WebSearchProviderMode,
    #[serde(default = "default_web_search_custom_providers")]
    pub custom_providers: Vec<WebSearchCustomProviderConfig>,
}

impl Default for WebSearchConfig {
    fn default() -> Self {
        Self {
            execution_mode: crate::llm::native_search::SearchExecutionMode::Auto,
            provider_native_engine: crate::llm::native_search::ProviderNativeSearchEngine::Auto,
            provider_profile: WebSearchProviderProfile::Default,
            reranker: WebSearchReranker::Auto,
            provider_mode: WebSearchProviderMode::BuiltInFirst,
            custom_providers: default_web_search_custom_providers(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DreamingConfig {
    /// Enables background consolidation triggers. Manual runs remain available.
    #[serde(default = "default_dreaming_enabled")]
    pub enabled: bool,
    /// Queue a consolidation pass when the app is idle for the configured interval.
    #[serde(default)]
    pub idle: bool,
    /// Queue a consolidation pass after scan/compile completes.
    #[serde(default)]
    pub after_scan: bool,
    /// Queue a consolidation pass after a successful agent turn.
    #[serde(default)]
    pub after_successful_turn: bool,
    /// Queue a scheduled consolidation pass at a fixed interval.
    #[serde(default)]
    pub schedule: bool,
    /// Minimum minutes between idle-triggered consolidation runs.
    #[serde(default = "default_dreaming_idle_interval_minutes")]
    pub idle_interval_minutes: usize,
    /// Minimum minutes between schedule-triggered consolidation runs.
    #[serde(default = "default_dreaming_schedule_interval_minutes")]
    pub schedule_interval_minutes: usize,
    /// Soft cap for created review artifacts per run.
    #[serde(default = "default_dreaming_max_artifacts_per_run")]
    pub max_artifacts_per_run: usize,
    /// Maximum background consolidation runs allowed per day. Manual runs are not blocked.
    #[serde(default = "default_dreaming_max_runs_per_day")]
    pub max_runs_per_day: usize,
    /// Keep dreaming consolidation local-first. Reserved for future LLM-backed planners.
    #[serde(default = "default_dreaming_local_only")]
    pub local_only: bool,
    /// Optional source opt-in list. Empty means all sources are eligible.
    #[serde(default)]
    pub source_ids: Vec<String>,
    /// Optional project opt-in list. Empty means all projects are eligible.
    #[serde(default)]
    pub project_ids: Vec<String>,
}

impl Default for DreamingConfig {
    fn default() -> Self {
        Self {
            enabled: default_dreaming_enabled(),
            idle: false,
            after_scan: false,
            after_successful_turn: false,
            schedule: false,
            idle_interval_minutes: default_dreaming_idle_interval_minutes(),
            schedule_interval_minutes: default_dreaming_schedule_interval_minutes(),
            max_artifacts_per_run: default_dreaming_max_artifacts_per_run(),
            max_runs_per_day: default_dreaming_max_runs_per_day(),
            local_only: default_dreaming_local_only(),
            source_ids: Vec::new(),
            project_ids: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WebSearchProviderMode {
    #[default]
    BuiltInFirst,
    CustomFirst,
    CustomOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebSearchCustomProviderPreset {
    Deepseek,
    Bailian,
    Brave,
    Tavily,
    #[serde(rename = "anysearch", alias = "any_search")]
    AnySearch,
    #[serde(rename = "serpapi_google", alias = "serp_api_google")]
    SerpApiGoogle,
    Searxng,
}

impl WebSearchCustomProviderPreset {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Deepseek => "deepseek",
            Self::Bailian => "bailian",
            Self::Brave => "brave",
            Self::Tavily => "tavily",
            Self::AnySearch => "anysearch",
            Self::SerpApiGoogle => "serpapi_google",
            Self::Searxng => "searxng",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Deepseek => "DeepSeek Search & Fetch",
            Self::Bailian => "Alibaba Cloud Model Studio Search",
            Self::Brave => "Brave Search API",
            Self::Tavily => "Tavily Search",
            Self::AnySearch => "AnySearch",
            Self::SerpApiGoogle => "SerpAPI Google",
            Self::Searxng => "SearXNG",
        }
    }

    pub fn default_base_url(self) -> Option<String> {
        match self {
            Self::Deepseek => Some("https://api.deepseek.com/v1/tools/search".to_string()),
            Self::Bailian => Some("https://dashscope.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation".to_string()),
            Self::Brave => Some("https://api.search.brave.com/res/v1/web/search".to_string()),
            Self::Tavily => Some("https://api.tavily.com/search".to_string()),
            Self::AnySearch => Some("https://api.anysearch.com/v1/search".to_string()),
            Self::SerpApiGoogle => Some("https://serpapi.com/search.json".to_string()),
            Self::Searxng => None,
        }
    }

    pub fn requires_api_key(self) -> bool {
        !matches!(self, Self::AnySearch | Self::Searxng)
    }

    pub fn requires_base_url(self) -> bool {
        matches!(self, Self::Searxng)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebSearchCustomProviderConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_id: Option<String>,
    pub id: String,
    pub preset: WebSearchCustomProviderPreset,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub priority: u32,
}

impl WebSearchCustomProviderConfig {
    pub fn is_configured(&self) -> bool {
        (!self.preset.requires_api_key() || !self.api_key.trim().is_empty())
            && (!self.preset.requires_base_url()
                || self
                    .base_url
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty()))
    }

    pub fn effective_base_url(&self) -> Option<String> {
        self.base_url
            .as_ref()
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| self.preset.default_base_url())
    }
}

fn default_true() -> bool {
    true
}

fn default_web_search_custom_providers() -> Vec<WebSearchCustomProviderConfig> {
    [
        (WebSearchCustomProviderPreset::Deepseek, 15u32),
        (WebSearchCustomProviderPreset::Brave, 10u32),
        (WebSearchCustomProviderPreset::Tavily, 20u32),
        (WebSearchCustomProviderPreset::AnySearch, 25u32),
        (WebSearchCustomProviderPreset::SerpApiGoogle, 30u32),
        (WebSearchCustomProviderPreset::Searxng, 40u32),
        (WebSearchCustomProviderPreset::Bailian, 50u32),
    ]
    .into_iter()
    .map(|(preset, priority)| WebSearchCustomProviderConfig {
        connection_id: None,
        id: preset.as_str().to_string(),
        preset,
        name: preset.display_name().to_string(),
        enabled: false,
        api_key: String::new(),
        base_url: preset.default_base_url(),
        priority,
    })
    .collect()
}

/// First-run setup wizard state. Persisted in the `app_config` table.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WizardState {
    /// Whether the user has completed (or explicitly finished) the wizard.
    #[serde(default)]
    pub completed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ShellAccessMode {
    #[default]
    Restricted,
    ConfirmAll,
    Open,
}

impl ShellAccessMode {
    pub fn requires_confirmation(self) -> bool {
        matches!(self, Self::ConfirmAll)
    }

    pub fn is_restricted(self) -> bool {
        matches!(self, Self::Restricted)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WindowCloseBehavior {
    #[default]
    Exit,
    MinimizeToTray,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CompanionDisplayMode {
    #[default]
    Always,
    DuringTasks,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CompanionInteractionMode {
    #[default]
    Smart,
    Locked,
    ClickThrough,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CompanionActiveRunPolicy {
    #[default]
    HighestPriority,
    PinnedRun,
    PinnedProject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CompanionAnchor {
    BottomLeft,
    #[default]
    BottomRight,
    Free,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionLogicalPosition {
    pub x: f64,
    pub y: f64,
    #[serde(default = "default_companion_scale_factor")]
    pub scale_factor: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub selected_pet_id: Option<String>,
    #[serde(default)]
    pub display_mode: CompanionDisplayMode,
    #[serde(default)]
    pub interaction_mode: CompanionInteractionMode,
    #[serde(default)]
    pub auto_show_on_start: bool,
    #[serde(default = "default_true")]
    pub continue_when_main_hidden: bool,
    #[serde(default = "default_companion_scale")]
    pub scale: f32,
    #[serde(default = "default_companion_fps_cap")]
    pub animation_fps_cap: u8,
    #[serde(default)]
    pub reduced_motion: bool,
    #[serde(default = "default_true")]
    pub idle_actions: bool,
    #[serde(default)]
    pub auto_walk: bool,
    #[serde(default = "default_true")]
    pub show_bubbles: bool,
    #[serde(default)]
    pub bubble_task_titles: bool,
    #[serde(default = "default_true")]
    pub privacy_mode: bool,
    #[serde(default = "default_success_hold_ms")]
    pub success_hold_ms: u32,
    #[serde(default = "default_failure_hold_ms")]
    pub failure_hold_ms: u32,
    #[serde(default = "default_true")]
    pub always_on_top: bool,
    #[serde(default)]
    pub visible_on_all_workspaces: bool,
    #[serde(default)]
    pub lock_position: bool,
    #[serde(default)]
    pub active_run_policy: CompanionActiveRunPolicy,
    #[serde(default)]
    pub pinned_run_id: Option<String>,
    #[serde(default)]
    pub pinned_project_id: Option<String>,
    #[serde(default)]
    pub monitor_id: Option<String>,
    #[serde(default)]
    pub anchor: CompanionAnchor,
    #[serde(default)]
    pub position: Option<CompanionLogicalPosition>,
    #[serde(default = "default_true")]
    pub edge_snap: bool,
    #[serde(default = "default_true")]
    pub avoid_taskbar: bool,
    #[serde(default = "default_true")]
    pub allow_monitor_move: bool,
    #[serde(default)]
    pub codex_import_path: Option<String>,
}

impl CompanionSettings {
    fn normalize(&mut self) {
        self.scale = self.scale.clamp(0.5, 2.0);
        self.animation_fps_cap = match self.animation_fps_cap {
            0..=24 => 24,
            25..=30 => 30,
            _ => 60,
        };
        self.success_hold_ms = self.success_hold_ms.clamp(1_000, 30_000);
        self.failure_hold_ms = self.failure_hold_ms.clamp(1_000, 30_000);
        if let Some(position) = &mut self.position {
            if !position.x.is_finite() || !position.y.is_finite() {
                self.position = None;
            } else {
                position.scale_factor = if position.scale_factor.is_finite() {
                    position.scale_factor.clamp(0.5, 8.0)
                } else {
                    default_companion_scale_factor()
                };
            }
        }
        for value in [
            &mut self.selected_pet_id,
            &mut self.pinned_run_id,
            &mut self.pinned_project_id,
            &mut self.monitor_id,
            &mut self.codex_import_path,
        ] {
            if value
                .as_deref()
                .is_some_and(|value| value.trim().is_empty())
            {
                *value = None;
            }
        }
    }
}

impl Default for CompanionSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            selected_pet_id: None,
            display_mode: CompanionDisplayMode::Always,
            interaction_mode: CompanionInteractionMode::Smart,
            auto_show_on_start: false,
            continue_when_main_hidden: true,
            scale: default_companion_scale(),
            animation_fps_cap: default_companion_fps_cap(),
            reduced_motion: false,
            idle_actions: true,
            auto_walk: false,
            show_bubbles: true,
            bubble_task_titles: false,
            privacy_mode: true,
            success_hold_ms: default_success_hold_ms(),
            failure_hold_ms: default_failure_hold_ms(),
            always_on_top: true,
            visible_on_all_workspaces: false,
            lock_position: false,
            active_run_policy: CompanionActiveRunPolicy::HighestPriority,
            pinned_run_id: None,
            pinned_project_id: None,
            monitor_id: None,
            anchor: CompanionAnchor::BottomRight,
            position: None,
            edge_snap: true,
            avoid_taskbar: true,
            allow_monitor_move: true,
            codex_import_path: None,
        }
    }
}

/// Host preference for presentation, sampling and model evidence. Never an
/// input permission or an argument supplied by the model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ComputerUseMode {
    #[default]
    Standard,
    Fast,
}

impl ComputerUseMode {
    pub fn is_fast(self) -> bool {
        self == Self::Fast
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    /// Distinguishes legacy microphone defaults from an explicit current preset.
    #[serde(default)]
    pub dictation_defaults_version: u32,
    /// UI locale shared with native desktop surfaces such as the system tray.
    #[serde(default = "default_ui_locale")]
    pub ui_locale: String,

    /// Default search result limit. Default: 20
    #[serde(default = "default_search_limit")]
    pub default_search_limit: usize,

    /// Minimum vector similarity threshold for search. Default: 0.2
    #[serde(default = "default_min_search_similarity")]
    pub min_search_similarity: f32,

    /// Maximum file size for text ingestion in bytes. Default: 100 MB
    #[serde(default = "default_max_text_file_size")]
    pub max_text_file_size: u64,

    /// Maximum file size for video ingestion in bytes. Default: 2 GB
    #[serde(default = "default_max_video_file_size")]
    pub max_video_file_size: u64,

    /// Maximum file size for audio ingestion in bytes. Default: 500 MB
    #[serde(default = "default_max_audio_file_size")]
    pub max_audio_file_size: u64,

    /// Whether to send only context-selected tools to the main agent. Default: false.
    #[serde(default = "default_dynamic_tool_visibility")]
    pub dynamic_tool_visibility: bool,

    /// Allow sandboxed analysis of prior tool results in the current conversation.
    #[serde(default)]
    pub experimental_code_mode: bool,

    /// Local context maintenance policy. Existing installations keep summaries.
    #[serde(default)]
    pub context_management_mode: crate::context_history::ContextManagementMode,

    /// Version marker for agent tool-visibility defaults. Older configs used
    /// dynamic visibility by default, which hurts prompt-cache stability.
    #[serde(default)]
    pub tool_visibility_defaults_version: u32,

    /// Whether to collect detailed agent traces. Default: true.
    #[serde(default = "default_trace_enabled")]
    pub trace_enabled: bool,

    /// What the main window close button does. Default: exit the application.
    #[serde(default)]
    pub window_close_behavior: WindowCloseBehavior,

    /// Optional root directory for managed local model downloads. An empty
    /// value uses the shared Nexa home with read compatibility for old models.
    #[serde(default)]
    pub local_model_root: String,

    /// Whether destructive tool calls require user confirmation. Default: false
    #[serde(default)]
    pub confirm_destructive: bool,

    /// Shell command access mode for run_shell. Default: restricted.
    #[serde(default)]
    pub shell_access_mode: ShellAccessMode,

    /// Shared shell profile for command strings and new interactive terminals.
    /// Empty means automatic discovery. Explicit choices never silently fall back.
    #[serde(default)]
    pub default_shell: String,

    /// Global tool-approval mode. Default: `Ask` (per-call GUI dialog for
    /// high-risk tools). `AllowAll` bypasses the gate entirely; `DenyAll`
    /// rejects every gated call without prompting.
    #[serde(default)]
    pub tool_approval_mode: crate::approval::ToolApprovalMode,

    #[serde(default)]
    pub computer_use_mode: ComputerUseMode,

    /// Whether to automatically extract memories from conversations. Default: true
    #[serde(default = "default_auto_memory_extraction")]
    pub auto_memory_extraction: bool,

    /// Allow user notes and feedback preferences to be read by agents.
    #[serde(default = "default_true")]
    pub personal_memory_reads: bool,

    /// Allow explicit agent tool changes to user notes, separately from extraction.
    #[serde(default = "default_true")]
    pub personal_memory_writes: bool,

    /// Distill and retrieve examples from positively rated answers.
    #[serde(default = "default_true")]
    pub feedback_learning: bool,

    /// Whether successful complex turns should create pending skill proposals.
    /// Default: true. Proposals remain reviewed drafts until applied.
    #[serde(default = "default_auto_skill_learning")]
    pub auto_skill_learning: bool,

    /// HuggingFace mirror base URL used as fallback when `huggingface.co` is blocked.
    /// Empty string disables the fallback. Default: `https://hf-mirror.com`.
    #[serde(default = "default_hf_mirror_base_url")]
    pub hf_mirror_base_url: String,

    /// GitHub reverse-proxy base URL used for built-in GitHub downloads.
    /// Empty string disables the fallback. Default: `https://mirror.ghproxy.com`.
    #[serde(default = "default_ghproxy_base_url")]
    pub ghproxy_base_url: String,

    /// Dedicated image generation provider settings used by the generate_image tool.
    #[serde(default)]
    pub image_generation: ImageGenerationConfig,

    /// Dedicated cloud speech provider settings used by the synthesize_speech tool.
    #[serde(default)]
    pub text_to_speech: TextToSpeechConfig,

    /// Dedicated low-latency microphone transcription settings.
    #[serde(default)]
    pub speech_to_text: SpeechToTextConfig,

    /// Opt-in typed decisions; never used as the main generative agent model.
    #[serde(default)]
    pub system_one: crate::system_one::SystemOneConfig,

    /// Defaults for native no-key public web search tools.
    #[serde(default)]
    pub web_search: WebSearchConfig,

    /// Background knowledge consolidation and review queue settings.
    #[serde(default)]
    pub dreaming: DreamingConfig,

    /// Desktop Companion runtime, rendering, and pack-discovery settings.
    #[serde(default)]
    pub companion: CompanionSettings,
}

fn default_companion_scale() -> f32 {
    1.0
}
fn default_companion_scale_factor() -> f64 {
    1.0
}
fn default_companion_fps_cap() -> u8 {
    24
}
fn default_success_hold_ms() -> u32 {
    4_000
}
fn default_failure_hold_ms() -> u32 {
    6_000
}

fn default_ui_locale() -> String {
    "en".to_string()
}
fn default_search_limit() -> usize {
    20
}
fn default_min_search_similarity() -> f32 {
    0.2
}
fn default_max_text_file_size() -> u64 {
    100 * 1024 * 1024
}
fn default_max_video_file_size() -> u64 {
    2 * 1024 * 1024 * 1024
}
fn default_max_audio_file_size() -> u64 {
    500 * 1024 * 1024
}
fn default_dynamic_tool_visibility() -> bool {
    true
}
fn default_trace_enabled() -> bool {
    true
}
fn default_auto_memory_extraction() -> bool {
    true
}
fn default_auto_skill_learning() -> bool {
    true
}
fn default_dreaming_enabled() -> bool {
    true
}
fn default_dreaming_idle_interval_minutes() -> usize {
    180
}
fn default_dreaming_schedule_interval_minutes() -> usize {
    720
}
fn default_dreaming_max_artifacts_per_run() -> usize {
    24
}
fn default_dreaming_max_runs_per_day() -> usize {
    12
}
fn default_dreaming_local_only() -> bool {
    true
}
fn default_hf_mirror_base_url() -> String {
    "https://hf-mirror.com".to_string()
}
fn default_ghproxy_base_url() -> String {
    "https://mirror.ghproxy.com".to_string()
}
fn default_image_provider() -> String {
    "open_ai".to_string()
}
fn default_image_api_style() -> String {
    "openai_images".to_string()
}
fn default_image_base_url_option() -> Option<String> {
    Some("https://api.openai.com/v1".to_string())
}
fn default_image_model() -> String {
    "gpt-image-2.6-flare".to_string()
}
fn default_image_size_option() -> Option<String> {
    Some("1024x1024".to_string())
}
fn default_image_output_format_option() -> Option<String> {
    Some("png".to_string())
}
fn default_tts_provider() -> String {
    "open_ai".to_string()
}
fn default_tts_api_style() -> String {
    "openai_speech".to_string()
}
fn default_tts_base_url_option() -> Option<String> {
    Some("https://api.openai.com/v1".to_string())
}
// Preserve the historical model only when reading a saved pre-model-field configuration.
fn default_tts_model() -> String {
    "gpt-4o-mini-tts".to_string()
}
fn default_tts_voice() -> String {
    "coral".to_string()
}
fn default_tts_output_format() -> String {
    "wav".to_string()
}
fn default_tts_speed() -> f32 {
    1.0
}

fn default_tts_num_threads() -> u32 {
    2
}

fn default_stt_provider() -> String {
    "local_whisper".to_string()
}
fn default_stt_api_style() -> String {
    "local_whisper".to_string()
}
fn default_stt_base_url_option() -> Option<String> {
    None
}
fn default_stt_model() -> String {
    "whisper-local".to_string()
}
fn default_stt_sherpa_model_family() -> String {
    "sense_voice".to_string()
}
fn default_stt_num_threads() -> u32 {
    2
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            dictation_defaults_version: CURRENT_DICTATION_DEFAULTS_VERSION,
            ui_locale: default_ui_locale(),
            default_search_limit: default_search_limit(),
            min_search_similarity: default_min_search_similarity(),
            max_text_file_size: default_max_text_file_size(),
            max_video_file_size: default_max_video_file_size(),
            max_audio_file_size: default_max_audio_file_size(),
            dynamic_tool_visibility: default_dynamic_tool_visibility(),
            experimental_code_mode: false,
            context_management_mode: crate::context_history::ContextManagementMode::default(),
            tool_visibility_defaults_version: CURRENT_TOOL_VISIBILITY_DEFAULTS_VERSION,
            trace_enabled: default_trace_enabled(),
            window_close_behavior: WindowCloseBehavior::default(),
            local_model_root: String::new(),
            confirm_destructive: false,
            shell_access_mode: ShellAccessMode::Restricted,
            default_shell: String::new(),
            tool_approval_mode: crate::approval::ToolApprovalMode::default(),
            computer_use_mode: ComputerUseMode::default(),
            auto_memory_extraction: true,
            personal_memory_reads: true,
            personal_memory_writes: true,
            feedback_learning: true,
            auto_skill_learning: true,
            hf_mirror_base_url: default_hf_mirror_base_url(),
            ghproxy_base_url: default_ghproxy_base_url(),
            image_generation: ImageGenerationConfig::default(),
            text_to_speech: TextToSpeechConfig::default(),
            speech_to_text: SpeechToTextConfig::default(),
            system_one: crate::system_one::SystemOneConfig::default(),
            web_search: WebSearchConfig::default(),
            dreaming: DreamingConfig::default(),
            companion: CompanionSettings::default(),
        }
    }
}

fn encrypt_app_config_secrets(mut config: AppConfig) -> Result<AppConfig, CoreError> {
    config.companion.normalize();
    // Saving is an explicit choice. Only loading an unversioned legacy
    // configuration may upgrade the former microphone default.
    config.dictation_defaults_version = CURRENT_DICTATION_DEFAULTS_VERSION;
    for (binding, key) in [
        (
            &config.image_generation.connection_id,
            &mut config.image_generation.api_key,
        ),
        (
            &config.text_to_speech.connection_id,
            &mut config.text_to_speech.api_key,
        ),
        (
            &config.speech_to_text.connection_id,
            &mut config.speech_to_text.api_key,
        ),
        (
            &config.system_one.connection_id,
            &mut config.system_one.api_key,
        ),
    ] {
        if binding.is_some() {
            key.clear();
        } else {
            *key = crate::crypto::encrypt_api_key(key)?;
        }
    }
    for provider in &mut config.web_search.custom_providers {
        if provider.connection_id.is_some() {
            provider.api_key.clear();
        } else {
            provider.api_key = crate::crypto::encrypt_api_key(&provider.api_key)?;
        }
    }
    Ok(config)
}

fn decrypt_app_config_secrets(mut config: AppConfig) -> Result<AppConfig, CoreError> {
    config.image_generation.api_key =
        crate::crypto::decrypt_api_key(&config.image_generation.api_key)?;
    config.text_to_speech.api_key = crate::crypto::decrypt_api_key(&config.text_to_speech.api_key)?;
    config.speech_to_text.api_key = crate::crypto::decrypt_api_key(&config.speech_to_text.api_key)?;
    config.system_one.api_key = crate::crypto::decrypt_api_key(&config.system_one.api_key)?;
    for provider in &mut config.web_search.custom_providers {
        provider.api_key = crate::crypto::decrypt_api_key(&provider.api_key)?;
    }
    config.companion.normalize();
    Ok(config)
}

fn migrate_tool_visibility_defaults(mut config: AppConfig) -> (AppConfig, bool) {
    if config.tool_visibility_defaults_version >= CURRENT_TOOL_VISIBILITY_DEFAULTS_VERSION {
        return (config, false);
    }

    // Keep the default tool surface task-local. Exact-prefix providers now
    // persist replayable turn scaffolding, so the old full-registry default is
    // no longer needed for prompt-cache continuity and bloats most requests.
    config.dynamic_tool_visibility = true;
    config.tool_visibility_defaults_version = CURRENT_TOOL_VISIBILITY_DEFAULTS_VERSION;
    (config, true)
}

fn write_app_config(
    transaction: &rusqlite::Transaction<'_>,
    config: &AppConfig,
) -> Result<(), CoreError> {
    transaction.execute_batch(
        "CREATE TABLE IF NOT EXISTS app_config (
                 key TEXT PRIMARY KEY NOT NULL,
                 value TEXT NOT NULL,
                 updated_at TEXT NOT NULL DEFAULT (datetime('now'))
             )",
    )?;
    let persisted_ui_locale = transaction
        .query_row(
            "SELECT value FROM app_config WHERE key = ?1",
            params![UI_LOCALE_KEY],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    let mut config = config.clone();
    if let Some(locale) = persisted_ui_locale {
        config.ui_locale = locale;
    }
    let json = serde_json::to_string(&encrypt_app_config_secrets(config)?)?;
    transaction.execute(
        "INSERT INTO app_config (key, value, updated_at)
             VALUES (?1, ?2, datetime('now'))
             ON CONFLICT(key) DO UPDATE SET value = excluded.value,
                                            updated_at = excluded.updated_at",
        params![APP_CONFIG_KEY, &json],
    )?;
    crate::settings_schema_v2::sync_legacy_app_config_in_transaction(transaction)?;
    crate::capability_registry::sync_registry_in_transaction(transaction)?;
    Ok(())
}

fn read_companion_settings(conn: &rusqlite::Connection) -> Result<CompanionSettings, CoreError> {
    if !conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='app_config')",
        [],
        |row| row.get::<_, bool>(0),
    )? {
        return Ok(CompanionSettings::default());
    }
    let json = conn
        .query_row(
            "SELECT json_extract(value,'$.companion') FROM app_config WHERE key=?1",
            [APP_CONFIG_KEY],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten();
    let mut settings: CompanionSettings = json
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default();
    settings.normalize();
    Ok(settings)
}

fn read_computer_use_mode(conn: &rusqlite::Connection) -> Result<ComputerUseMode, CoreError> {
    if !conn.table_exists(None, "app_config")? {
        return Ok(ComputerUseMode::default());
    }
    let mode = conn
        .query_row(
            "SELECT json_extract(value,'$.computerUseMode') FROM app_config WHERE key=?1",
            [APP_CONFIG_KEY],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten();
    Ok(if mode.as_deref() == Some("fast") {
        ComputerUseMode::Fast
    } else {
        ComputerUseMode::Standard
    })
}

/// Read both gates in the caller's transaction. A workflow poll or input
/// must never decrypt service credentials or migrate unrelated settings.
pub(crate) fn control_workflow_allowed(conn: &rusqlite::Connection) -> Result<bool, CoreError> {
    if !conn.table_exists(None, "app_config")? {
        return Ok(false);
    }
    // A legacy row without toolApprovalMode uses the default Ask policy.
    // Reject explicit nulls and unrecognized values.
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM app_config WHERE key=?1
            AND json_extract(value,'$.computerUseMode')='fast'
            AND (json_type(value,'$.toolApprovalMode') IS NULL
              OR json_extract(value,'$.toolApprovalMode') IN ('ask','allow_all')))",
        [APP_CONFIG_KEY],
        |r| r.get(0),
    )?)
}

impl Database {
    /// Reading live routing must not decrypt provider keys or migrate settings.
    pub fn load_computer_use_mode(&self) -> Result<ComputerUseMode, CoreError> {
        read_computer_use_mode(&self.conn())
    }

    /// A speed toggle must never commit edits to approval policy, credentials
    /// or another settings form that the user has not saved.
    pub fn save_computer_use_mode(&self, mode: ComputerUseMode) -> Result<(), CoreError> {
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if read_computer_use_mode(&tx)? != mode {
            if tx.table_exists(None, "app_config")? && tx.execute(
                "UPDATE app_config SET value=json_set(value,'$.computerUseMode',json(?2)), updated_at=datetime('now') WHERE key=?1",
                params![APP_CONFIG_KEY, serde_json::to_string(&mode)?],
            )? != 0 {
                crate::settings_schema_v2::sync_legacy_app_config_in_transaction(&tx)?;
            } else {
                write_app_config(&tx, &AppConfig { computer_use_mode: mode, ..AppConfig::default() })?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Read-only projection for the renderer and task events. Never migrate
    /// unrelated preferences or open provider secrets on this path.
    pub fn load_companion_settings(&self) -> Result<CompanionSettings, CoreError> {
        read_companion_settings(&self.conn())
    }

    /// A tray action or a late drag must not overwrite a concurrent settings edit.
    pub fn update_companion_settings(
        &self,
        update: impl FnOnce(&mut CompanionSettings) -> Result<(), CoreError>,
    ) -> Result<CompanionSettings, CoreError> {
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut settings = read_companion_settings(&tx)?;
        let previous = settings.clone();
        update(&mut settings)?;
        settings.normalize();
        if previous != settings {
            tx.execute_batch("CREATE TABLE IF NOT EXISTS app_config (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL, updated_at TEXT NOT NULL DEFAULT (datetime('now')))")?;
            if tx.execute(
                "UPDATE app_config SET value=json_set(value,'$.companion',json(?2)), updated_at=datetime('now') WHERE key=?1",
                params![APP_CONFIG_KEY, serde_json::to_string(&settings)?],
            )? == 0 {
                write_app_config(&tx, &AppConfig { companion: settings.clone(), ..AppConfig::default() })?;
            } else {
                crate::settings_schema_v2::sync_legacy_app_config_in_transaction(&tx)?;
            }
        }
        tx.commit()?;
        Ok(settings)
    }

    pub fn load_app_config(&self) -> Result<AppConfig, CoreError> {
        let conn = self.conn();
        let table_exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='app_config')",
            [],
            |row| row.get(0),
        )?;
        if !table_exists {
            return Ok(AppConfig::default());
        }
        let persisted_ui_locale = conn
            .query_row(
                "SELECT value FROM app_config WHERE key = ?1",
                params![UI_LOCALE_KEY],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        let result = conn.query_row(
            "SELECT value FROM app_config WHERE key = ?1",
            params![APP_CONFIG_KEY],
            |row| row.get::<_, String>(0),
        );
        match result {
            Ok(json) => {
                drop(conn);
                let config: AppConfig = serde_json::from_str(&json)?;
                let mut config = decrypt_app_config_secrets(config)?;
                if let Some(locale) = persisted_ui_locale {
                    config.ui_locale = locale;
                }
                let (mut config, visibility_migrated) = migrate_tool_visibility_defaults(config);
                let speech_migrated =
                    config.dictation_defaults_version < CURRENT_DICTATION_DEFAULTS_VERSION;
                if speech_migrated {
                    config.speech_to_text.normalize_dictation();
                    config.dictation_defaults_version = CURRENT_DICTATION_DEFAULTS_VERSION;
                }
                if visibility_migrated || speech_migrated {
                    self.save_app_config(&config)?;
                }
                Ok(config)
            }
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                let mut config = AppConfig::default();
                if let Some(locale) = persisted_ui_locale {
                    config.ui_locale = locale;
                }
                Ok(config)
            }
            Err(e) => Err(CoreError::Database(e)),
        }
    }

    pub fn save_app_config(&self, config: &AppConfig) -> Result<(), CoreError> {
        let mut conn = self.conn();
        let transaction =
            conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        write_app_config(&transaction, config)?;
        transaction.commit()?;
        Ok(())
    }

    /// The main webview can hold a snapshot from before a tray action or drag.
    /// Companion and Computer Use preferences have their own writers.
    pub fn save_app_config_preserving_companion(
        &self,
        mut config: AppConfig,
    ) -> Result<(), CoreError> {
        let mut conn = self.conn();
        let transaction =
            conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        config.companion = read_companion_settings(&transaction)?;
        config.computer_use_mode = read_computer_use_mode(&transaction)?;
        write_app_config(&transaction, &config)?;
        transaction.commit()?;
        Ok(())
    }

    pub fn import_service_accounts(
        &self,
        peer: &str,
        ids: &[String],
        accounts: &[crate::service_credentials::ServiceAccount],
    ) -> Result<(), CoreError> {
        crate::service_credentials::verify_received(ids, accounts)?;
        // Apply legacy configuration migrations before opening the import transaction.
        self.load_app_config()?;
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        // The native acknowledgement may be lost after commit. A retry must not roll back a later local edit.
        tx.execute_batch("CREATE TABLE IF NOT EXISTS service_account_receipts(peer TEXT NOT NULL, offer TEXT NOT NULL, received INTEGER NOT NULL, PRIMARY KEY(peer,offer)); DELETE FROM service_account_receipts WHERE received < unixepoch()-86400")?;
        let mut pending = Vec::new();
        for (id, account) in ids.iter().zip(accounts) {
            if tx.execute("INSERT OR IGNORE INTO service_account_receipts(peer,offer,received) VALUES(?1,?2,unixepoch())",params![peer,id])?>0 { pending.push(account.clone()); }
        }
        if pending.is_empty() {
            tx.commit()?;
            return Ok(());
        }
        tx.execute_batch("CREATE TABLE IF NOT EXISTS app_config (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL, updated_at TEXT NOT NULL DEFAULT (datetime('now')))")?;
        let saved: Option<String> = tx
            .query_row(
                "SELECT value FROM app_config WHERE key=?1",
                [APP_CONFIG_KEY],
                |r| r.get(0),
            )
            .optional()?;
        let mut config = match saved {
            Some(json) => decrypt_app_config_secrets(serde_json::from_str(&json)?)?,
            None => AppConfig::default(),
        };
        crate::service_credentials::apply(&mut config, &pending)?;
        write_app_config(&tx, &config)?;
        tx.commit()?;
        Ok(())
    }

    /// Persist the UI locale independently from whole AppConfig snapshots.
    /// This prevents a stale renderer snapshot from reverting native surfaces.
    pub fn save_ui_locale(&self, locale: &str) -> Result<(), CoreError> {
        let locale = locale.trim();
        if locale.is_empty() {
            return Err(CoreError::InvalidInput(
                "UI locale must not be empty".to_string(),
            ));
        }
        let mut conn = self.conn();
        let transaction =
            conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS app_config (
                 key TEXT PRIMARY KEY NOT NULL,
                 value TEXT NOT NULL,
                 updated_at TEXT NOT NULL DEFAULT (datetime('now'))
             )",
        )?;
        transaction.execute(
            "INSERT INTO app_config (key, value, updated_at)
             VALUES (?1, ?2, datetime('now'))
             ON CONFLICT(key) DO UPDATE SET value = excluded.value,
                                            updated_at = excluded.updated_at",
            params![UI_LOCALE_KEY, locale],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Load the first-run wizard state. Returns `WizardState::default()` (not
    /// completed) when no record exists or the `app_config` table hasn't been
    /// created yet.
    pub fn load_wizard_state(&self) -> Result<WizardState, CoreError> {
        let conn = self.conn();
        let table_exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='app_config')",
            [],
            |row| row.get(0),
        )?;
        if !table_exists {
            return Ok(WizardState::default());
        }
        let result = conn.query_row(
            "SELECT value FROM app_config WHERE key = ?1",
            params![WIZARD_STATE_KEY],
            |row| row.get::<_, String>(0),
        );
        match result {
            Ok(json) => Ok(serde_json::from_str(&json).unwrap_or_default()),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(WizardState::default()),
            Err(e) => Err(CoreError::Database(e)),
        }
    }

    /// Persist the wizard state (creates the table lazily if needed).
    pub fn save_wizard_state(&self, state: &WizardState) -> Result<(), CoreError> {
        let json = serde_json::to_string(state)?;
        let conn = self.conn();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS app_config (
                 key TEXT PRIMARY KEY NOT NULL,
                 value TEXT NOT NULL,
                 updated_at TEXT NOT NULL DEFAULT (datetime('now'))
             )",
        )?;
        conn.execute(
            "INSERT INTO app_config (key, value, updated_at)
             VALUES (?1, ?2, datetime('now'))
             ON CONFLICT(key) DO UPDATE SET value = excluded.value,
                                            updated_at = excluded.updated_at",
            params![WIZARD_STATE_KEY, &json],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wizard_state_roundtrip() {
        let db = Database::open_memory().expect("open_memory");

        // No record → not completed.
        let initial = db.load_wizard_state().expect("load initial");
        assert!(!initial.completed);

        // Save completed=true.
        db.save_wizard_state(&WizardState { completed: true })
            .expect("save completed");
        let loaded = db.load_wizard_state().expect("load completed");
        assert!(loaded.completed);

        // Reset.
        db.save_wizard_state(&WizardState { completed: false })
            .expect("save reset");
        let reset = db.load_wizard_state().expect("load reset");
        assert!(!reset.completed);
    }

    #[test]
    fn app_config_defaults_agent_behavior() {
        let config = AppConfig::default();

        assert_eq!(config.computer_use_mode, ComputerUseMode::Standard);
        assert!(config.dynamic_tool_visibility);
        assert_eq!(
            config.tool_visibility_defaults_version,
            CURRENT_TOOL_VISIBILITY_DEFAULTS_VERSION
        );
        assert!(config.trace_enabled);
        assert_eq!(config.window_close_behavior, WindowCloseBehavior::Exit);
        assert!(config.local_model_root.is_empty());
        let provider_ids: std::collections::HashSet<_> = config
            .web_search
            .custom_providers
            .iter()
            .map(|provider| &provider.id)
            .collect();
        assert_eq!(
            provider_ids.len(),
            config.web_search.custom_providers.len(),
            "provider IDs must remain unique as the catalog grows"
        );
        assert!(config
            .web_search
            .custom_providers
            .iter()
            .any(|provider| provider.preset == WebSearchCustomProviderPreset::Brave));
        assert!(config
            .web_search
            .custom_providers
            .iter()
            .any(|provider| provider.preset == WebSearchCustomProviderPreset::AnySearch));
        assert!(!config.companion.enabled);
        assert_eq!(
            config.companion.interaction_mode,
            CompanionInteractionMode::Smart
        );
        assert_eq!(config.companion.anchor, CompanionAnchor::BottomRight);
    }

    #[test]
    fn computer_use_mode_is_host_owned_and_survives_registry_projection() {
        let db = Database::open_memory().unwrap();
        let mut saved = serde_json::to_value(AppConfig::default()).unwrap();
        saved.as_object_mut().unwrap().remove("computerUseMode");
        let mut config: AppConfig = serde_json::from_value(saved).unwrap();
        assert!(!config.computer_use_mode.is_fast());
        config.tool_approval_mode = crate::approval::ToolApprovalMode::DenyAll;
        db.save_app_config(&config).unwrap();
        db.save_computer_use_mode(ComputerUseMode::Fast).unwrap();
        db.save_app_config_preserving_companion(config).unwrap();
        let persisted = db.load_app_config().unwrap();
        assert_eq!(
            persisted.tool_approval_mode,
            crate::approval::ToolApprovalMode::DenyAll
        );
        let mode = db.load_computer_use_mode().unwrap();
        assert_eq!(persisted.computer_use_mode, mode);
        assert_eq!(serde_json::to_value(mode).unwrap(), "fast");
        let cached = crate::tools::ToolRegistry::new();
        let tools = cached
            .clone()
            .with_computer_use_mode(mode)
            .filtered_for_execution(&[])
            .without_names(&[])
            .plan_mode_filtered();
        let mut context =
            crate::tools::ToolExecutionContext::new("test", r#"{"mode":"fast"}"#, &db, &[]);
        assert!(!context.computer_use_mode().is_fast());
        context.tool_registry = Some(&tools);
        assert!(context.computer_use_mode().is_fast());
        assert!(!cached.computer_use_mode().is_fast());
        assert!(tools.tool_names().is_empty());
    }

    #[test]
    fn independently_persisted_ui_locale_survives_stale_app_config_saves() {
        let db = Database::open_memory().expect("open_memory");
        let mut config = AppConfig::default();
        config.default_search_limit = 12;
        db.save_app_config(&config).expect("save initial config");
        db.save_ui_locale("zh-CN").expect("save UI locale");

        let mut stale_snapshot = config;
        stale_snapshot.ui_locale = "en".to_string();
        stale_snapshot.default_search_limit = 48;
        db.save_app_config(&stale_snapshot)
            .expect("save stale whole-config snapshot");

        let loaded = db.load_app_config().expect("load merged config");
        assert_eq!(loaded.ui_locale, "zh-CN");
        assert_eq!(loaded.default_search_limit, 48);
    }

    #[test]
    fn independently_persisted_ui_locale_applies_before_app_config_exists() {
        let db = Database::open_memory().expect("open_memory");
        db.save_ui_locale("ja").expect("save UI locale");

        let loaded = db.load_app_config().expect("load default config");
        assert_eq!(loaded.ui_locale, "ja");
    }

    #[test]
    fn companion_settings_are_backward_compatible_and_normalized_on_save() {
        let legacy: AppConfig = serde_json::from_value(serde_json::json!({}))
            .expect("legacy app config should use companion defaults");
        assert_eq!(legacy.companion, CompanionSettings::default());

        let db = Database::open_memory().expect("open_memory");
        let mut config = AppConfig::default();
        config.companion.enabled = true;
        config.companion.scale = 9.0;
        config.companion.animation_fps_cap = 29;
        config.companion.position = Some(CompanionLogicalPosition {
            x: f64::NAN,
            y: 42.0,
            scale_factor: 1.0,
        });
        db.save_app_config(&config).expect("save normalized config");
        let loaded = db.load_app_config().expect("load normalized config");

        assert!(loaded.companion.enabled);
        assert_eq!(loaded.companion.scale, 2.0);
        assert_eq!(loaded.companion.animation_fps_cap, 30);
        assert_eq!(loaded.companion.position, None);
        let updated = db
            .update_companion_settings(|settings| {
                settings.selected_pet_id = Some("builtin:miso".to_string());
                settings.scale = 0.1;
                Ok(())
            })
            .unwrap();
        assert_eq!(updated.scale, 0.5);
        assert!(updated.enabled);
        assert_eq!(updated, db.load_companion_settings().unwrap());
        assert_eq!(updated, db.load_app_config().unwrap().companion);
        db.save_app_config_preserving_companion(loaded).unwrap();
        assert_eq!(updated, db.load_app_config().unwrap().companion);
        assert!(db
            .update_companion_settings(|settings| {
                settings.enabled = false;
                Err(CoreError::InvalidInput("invalid patch".into()))
            })
            .is_err());
        assert_eq!(updated, db.load_companion_settings().unwrap());
    }

    #[test]
    fn app_config_drops_obsolete_global_timeout_fields() {
        let config: AppConfig = serde_json::from_value(serde_json::json!({
            "toolTimeoutSecs": 17,
            "agentTimeoutSecs": 23,
            "llmTimeoutSecs": 29,
            "mcpCallTimeoutSecs": 31,
            "timeoutDefaultsVersion": 1
        }))
        .expect("legacy app config should remain readable");

        let serialized = serde_json::to_value(config).expect("serialize app config");
        for field in [
            "toolTimeoutSecs",
            "agentTimeoutSecs",
            "llmTimeoutSecs",
            "mcpCallTimeoutSecs",
            "timeoutDefaultsVersion",
        ] {
            assert!(
                serialized.get(field).is_none(),
                "obsolete global timeout field {field} must not be persisted"
            );
        }
    }

    #[test]
    fn app_config_accepts_minimize_to_tray_close_behavior() {
        let config: AppConfig = serde_json::from_value(serde_json::json!({
            "windowCloseBehavior": "minimize_to_tray"
        }))
        .expect("deserialize tray close behavior");

        assert_eq!(
            config.window_close_behavior,
            WindowCloseBehavior::MinimizeToTray
        );
        let json = serde_json::to_value(config).expect("serialize app config");
        assert_eq!(json["windowCloseBehavior"], "minimize_to_tray");
    }

    #[test]
    fn app_config_roundtrips_custom_local_model_root() {
        let config: AppConfig = serde_json::from_value(serde_json::json!({
            "localModelRoot": "D:\\NexaModels"
        }))
        .expect("deserialize local model root");

        assert_eq!(config.local_model_root, "D:\\NexaModels");
        let json = serde_json::to_value(config).expect("serialize app config");
        assert_eq!(json["localModelRoot"], "D:\\NexaModels");
    }

    #[test]
    fn qwen_microphone_upgrade_preserves_region_and_refuses_custom_routes() {
        for host in [
            "dashscope.aliyuncs.com",
            "dashscope-intl.aliyuncs.com",
            "dashscope-us.aliyuncs.com",
        ] {
            let mut config = SpeechToTextConfig {
                provider: "alibaba_model_studio".into(),
                api_style: "dashscope_asr".into(),
                model: "qwen3-asr-flash".into(),
                api_key: "test-account".into(),
                base_url: Some(format!("https://{host}/compatible-mode/v1")),
                ..Default::default()
            };
            assert!(config.normalize_dictation());
            assert_eq!(config.base_url, Some(format!("https://{host}/api-ws/v1")));
            assert_eq!(config.api_key, "test-account");
            assert_eq!(config.model, "qwen3-asr-flash-realtime");
            assert!(!config.normalize_dictation());
        }
        let mut custom = SpeechToTextConfig {
            provider: "alibaba_model_studio".into(),
            api_style: "dashscope_asr".into(),
            model: "qwen3-asr-flash".into(),
            base_url: Some("https://relay.example/compatible-mode/v1".into()),
            ..Default::default()
        };
        assert!(!custom.normalize_dictation());
        assert_eq!(custom.model, "qwen3-asr-flash");
    }

    #[test]
    fn legacy_qwen_migrates_once_and_explicit_batch_choice_survives_saves() {
        let db = Database::open_memory().unwrap();
        let mut config = AppConfig::default();
        config.speech_to_text = SpeechToTextConfig {
            provider: "alibaba_model_studio".into(),
            api_style: "dashscope_asr".into(),
            model: "qwen3-asr-flash".into(),
            base_url: Some("https://dashscope-intl.aliyuncs.com/compatible-mode/v1".into()),
            ..Default::default()
        };
        db.save_app_config(&config).unwrap();
        assert_eq!(
            db.load_app_config().unwrap().speech_to_text.api_style,
            "dashscope_asr"
        );
        // Simulate the persisted pre-upgrade configuration, not a new choice.
        db.conn().execute("UPDATE app_config SET value = json_remove(value, '$.dictationDefaultsVersion') WHERE key = ?1", [APP_CONFIG_KEY]).unwrap();
        let upgraded = db.load_app_config().unwrap();
        assert_eq!(upgraded.speech_to_text.api_style, "dashscope_realtime_asr");
        assert_eq!(
            upgraded.dictation_defaults_version,
            CURRENT_DICTATION_DEFAULTS_VERSION
        );
        config.default_search_limit = 37;
        db.save_app_config(&config).unwrap();
        let mut selected = db.load_app_config().unwrap();
        assert_eq!(selected.speech_to_text.model, "qwen3-asr-flash");
        selected.default_search_limit = 38;
        db.save_app_config(&selected).unwrap();
        let reloaded = db.load_app_config().unwrap();
        assert_eq!(reloaded.speech_to_text.api_style, "dashscope_asr");
        assert_eq!(
            reloaded.speech_to_text.base_url,
            config.speech_to_text.base_url
        );
    }

    #[test]
    fn speech_to_text_configuration_covers_local_cloud_realtime_and_sherpa() {
        let local = SpeechToTextConfig::default();
        assert_eq!(local.api_style, "local_whisper");
        assert_eq!(local.model, "whisper-local");
        assert!(local.is_configured());

        let mut cloud = SpeechToTextConfig {
            api_style: "openai_transcription".to_string(),
            ..SpeechToTextConfig::default()
        };
        assert!(!cloud.is_configured());
        cloud.api_key = "secret".to_string();
        cloud.base_url = Some("https://api.openai.com/v1".to_string());
        assert!(cloud.is_configured());

        let realtime = SpeechToTextConfig {
            api_style: "openai_realtime_transcription".to_string(),
            api_key: "secret".to_string(),
            base_url: Some("https://api.openai.com/v1".to_string()),
            model: "gpt-live-transcribe".to_string(),
            ..SpeechToTextConfig::default()
        };
        assert!(realtime.is_configured());
        assert!(!realtime.native_diarization());
        assert!(SpeechToTextConfig {
            model: "gpt-transcribe".into(),
            ..realtime.clone()
        }
        .is_configured());

        let mut nova = SpeechToTextConfig {
            provider: "deepgram".into(),
            api_style: "deepgram_realtime_asr".into(),
            base_url: Some("wss://api.deepgram.com/v1/listen".into()),
            model: "nova-2-meeting".into(),
            ..realtime.clone()
        };
        assert_eq!(nova.deepgram_language(), Some("en"));
        nova.language = Some("multi".into());
        assert!(!nova.is_configured());
        nova.model = "nova-3-medical".into();
        assert!(nova.is_configured());
        nova.model = "nova-3-general".into();
        assert!(nova.is_configured() && nova.native_diarization());
        nova.model = "unknown".into();
        assert!(!nova.is_configured());
        nova.model = "nova-3".into();
        nova.base_url = Some("wss://example.org/v1/listen".into());
        assert!(!nova.is_configured());

        let mut mistral = SpeechToTextConfig {
            provider: "mistral".into(),
            api_style: "mistral_realtime_asr".into(),
            base_url: Some("https://api.mistral.ai/v1/audio/transcriptions/realtime".into()),
            ..realtime.clone()
        };
        for alias in [
            "voxtral-mini-realtime-latest",
            "voxtral-mini-transcribe-realtime-3-1",
            "voxtral-mini-transcribe-realtime-latest",
        ] {
            mistral.model = alias.into();
            assert!(mistral.is_configured());
            assert_eq!(mistral.native_diarization(), alias.contains("transcribe"));
        }
        mistral.model = "voxtral-mini-transcribe-latest".into();
        assert!(!mistral.is_configured());

        let dashscope_realtime = SpeechToTextConfig {
            provider: "alibaba_model_studio".to_string(),
            api_style: "dashscope_realtime_asr".to_string(),
            api_key: "secret".to_string(),
            base_url: Some("https://dashscope.aliyuncs.com/api-ws/v1".to_string()),
            model: "qwen3-asr-flash-realtime".to_string(),
            ..SpeechToTextConfig::default()
        };
        assert!(dashscope_realtime.is_configured());
        assert!(!SpeechToTextConfig {
            model: "qwen3-asr-flash-realtime-2026-02-10".into(),
            ..dashscope_realtime.clone()
        }
        .is_configured());
        assert!(!SpeechToTextConfig {
            model: "qwen3-asr-flash-2026-02-10".into(),
            api_style: "dashscope_asr".into(),
            base_url: Some(
                "https://workspace.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1".into()
            ),
            ..dashscope_realtime.clone()
        }
        .is_configured());
        assert!(!SpeechToTextConfig {
            model: "qwen3-asr-flash".to_string(),
            ..dashscope_realtime
        }
        .is_configured());

        let mut sherpa = SpeechToTextConfig {
            api_style: "sherpa_onnx".to_string(),
            executable_path: Some("sherpa-onnx-offline".to_string()),
            model_path: Some("model.onnx".to_string()),
            tokens_path: Some("tokens.txt".to_string()),
            ..SpeechToTextConfig::default()
        };
        assert!(sherpa.is_configured());

        sherpa.sherpa_model_family = "zipformer".to_string();
        assert!(!sherpa.is_configured());
        sherpa.encoder_path = Some("encoder.onnx".to_string());
        sherpa.decoder_path = Some("decoder.onnx".to_string());
        sherpa.joiner_path = Some("joiner.onnx".to_string());
        assert!(sherpa.is_configured());
    }

    #[test]
    fn web_search_provider_wire_names_match_frontend() {
        let config: WebSearchConfig = serde_json::from_value(serde_json::json!({
            "providerNativeEngine": "exa",
            "providerProfile": "default",
            "reranker": "auto",
            "providerMode": "built_in_first",
            "customProviders": [
                {
                    "id": "tavily",
                    "preset": "tavily",
                    "name": "Tavily Search",
                    "enabled": true,
                    "apiKey": "tvly-dev-example",
                    "baseUrl": "https://api.tavily.com/search",
                    "priority": 20
                },
                {
                    "id": "anysearch",
                    "preset": "anysearch",
                    "name": "AnySearch",
                    "enabled": true,
                    "apiKey": "",
                    "baseUrl": "https://api.anysearch.com/v1/search",
                    "priority": 25
                },
                {
                    "id": "serpapi_google",
                    "preset": "serpapi_google",
                    "name": "SerpAPI Google",
                    "enabled": false,
                    "apiKey": "",
                    "baseUrl": "https://serpapi.com/search.json",
                    "priority": 30
                }
            ]
        }))
        .expect("frontend web search config should deserialize");

        assert_eq!(
            config.custom_providers[1].preset,
            WebSearchCustomProviderPreset::AnySearch
        );
        assert_eq!(
            config.provider_native_engine,
            crate::llm::native_search::ProviderNativeSearchEngine::Exa
        );
        assert_eq!(
            config.custom_providers[2].preset,
            WebSearchCustomProviderPreset::SerpApiGoogle
        );

        let json = serde_json::to_string(&config).expect("serialize web search config");
        assert!(json.contains("\"preset\":\"anysearch\""));
        assert!(json.contains("\"preset\":\"serpapi_google\""));
    }

    #[test]
    fn local_sherpa_tts_uses_files_instead_of_an_api_key() {
        let mut config = TextToSpeechConfig {
            api_style: "sherpa_onnx".to_string(),
            model: "vits".to_string(),
            executable_path: Some("sherpa-onnx-offline-tts".to_string()),
            model_path: Some("model.onnx".to_string()),
            tokens_path: Some("tokens.txt".to_string()),
            ..TextToSpeechConfig::default()
        };
        assert!(config.is_configured());

        config.model = "kokoro".to_string();
        assert!(!config.is_configured());
        config.voices_path = Some("voices.bin".to_string());
        assert!(config.is_configured());
    }

    #[test]
    fn app_config_encrypts_web_search_provider_keys() {
        let db = Database::open_memory().expect("open_memory");
        let mut config = AppConfig::default();
        config.context_management_mode = crate::context_history::ContextManagementMode::History;
        config.web_search.provider_mode = WebSearchProviderMode::CustomFirst;
        // The settings UI persists drag order through the existing priority field.
        config.web_search.custom_providers.reverse();
        for (index, provider) in config.web_search.custom_providers.iter_mut().enumerate() {
            provider.priority = (index + 1) as u32;
        }
        let tavily = config
            .web_search
            .custom_providers
            .iter_mut()
            .find(|provider| provider.preset == WebSearchCustomProviderPreset::Tavily)
            .expect("tavily provider");
        tavily.enabled = true;
        tavily.api_key = "tvly-dev-example".to_string();

        db.save_app_config(&config).expect("save app config");
        let loaded = db.load_app_config().expect("load app config");
        assert_eq!(
            loaded.context_management_mode,
            config.context_management_mode
        );
        assert_eq!(
            loaded.web_search.provider_mode,
            WebSearchProviderMode::CustomFirst
        );
        let expected_order: Vec<_> = config
            .web_search
            .custom_providers
            .iter()
            .map(|provider| (&provider.id, provider.priority))
            .collect();
        assert_eq!(
            loaded
                .web_search
                .custom_providers
                .iter()
                .map(|provider| (&provider.id, provider.priority))
                .collect::<Vec<_>>(),
            expected_order
        );

        let loaded_tavily = loaded
            .web_search
            .custom_providers
            .iter()
            .find(|provider| provider.preset == WebSearchCustomProviderPreset::Tavily)
            .expect("loaded tavily provider");
        assert_eq!(loaded_tavily.api_key, "tvly-dev-example");

        let mut later_settings = loaded;
        later_settings.confirm_destructive = !later_settings.confirm_destructive;
        db.save_app_config(&later_settings)
            .expect("save another setting");
        let reloaded = db.load_app_config().expect("reload settings");
        assert_eq!(
            reloaded.context_management_mode,
            config.context_management_mode
        );
        assert_eq!(
            reloaded
                .web_search
                .custom_providers
                .iter()
                .map(|provider| (&provider.id, provider.priority))
                .collect::<Vec<_>>(),
            expected_order
        );
        assert_eq!(
            reloaded.confirm_destructive,
            later_settings.confirm_destructive
        );

        let raw: String = db
            .conn()
            .query_row(
                "SELECT value FROM app_config WHERE key = ?1",
                params![APP_CONFIG_KEY],
                |row| row.get(0),
            )
            .expect("raw app_config");
        assert!(!raw.contains("tvly-dev-example"));
    }

    #[test]
    fn system_one_config_keeps_credentials_encrypted_and_disabled_legacy_defaults() {
        let db = Database::open_memory().unwrap();
        assert!(!db.load_app_config().unwrap().system_one.enabled);
        let mut config = AppConfig::default();
        config.system_one.enabled = true;
        config.system_one.api_key = "system-one-fixture-secret".into();
        db.save_app_config(&config).unwrap();
        assert_eq!(
            db.load_app_config().unwrap().system_one.api_key,
            "system-one-fixture-secret"
        );
        let raw: String = db
            .conn()
            .query_row(
                "SELECT value FROM app_config WHERE key=?1",
                [APP_CONFIG_KEY],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!raw.contains("system-one-fixture-secret"));
        assert!(!format!("{:?}", config.system_one).contains("system-one-fixture-secret"));
    }
}
