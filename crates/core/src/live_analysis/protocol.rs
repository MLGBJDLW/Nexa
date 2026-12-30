use super::{Frame, LiveMode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, http::Request};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NativeLiveProtocol {
    OpenAiRealtime,
    OpenRouterRealtime,
    GrokVoice,
    StepRealtime,
    GeminiLive,
    QwenRealtime,
    QwenAudioLive,
}

// Credentials deliberately implement neither Debug nor Serialize.
pub struct NativeLiveConfig {
    pub protocol: NativeLiveProtocol,
    pub api_key: String,
    pub model: String,
    pub base_url: Option<String>,
}

impl NativeLiveProtocol {
    pub fn duplex_catalog(
        provider: crate::llm::ProviderType,
        base_url: Option<&str>,
        has_api_key: bool,
    ) -> std::collections::BTreeMap<Self, Vec<&'static str>> {
        if !has_api_key {
            return Default::default();
        }
        let workspace = is_qwen_workspace(base_url);
        Self::for_connection(provider, base_url)
            .into_iter()
            .map(|protocol| {
                let mut models: Vec<_> = protocol
                    .route()
                    .models
                    .iter()
                    .filter(|m| {
                        protocol
                            .profile(&m.id)
                            .is_some_and(|p| !p.workspace_only || workspace)
                    })
                    .map(|m| m.id.as_str())
                    .collect();
                // Paired clients use the first advertised model for a new call.
                let preferred = protocol.default_model_for_connection(base_url);
                if models.first().copied() != Some(preferred) {
                    models.sort_by_key(|&id| id != preferred);
                }
                (protocol, models)
            })
            .collect()
    }
    pub fn is_translation(self, model: &str) -> bool {
        let model = model.trim();
        let model = if self == Self::GeminiLive {
            model.strip_prefix("models/").unwrap_or(model)
        } else {
            model
        };
        self.route().translator.as_deref() == Some(model)
    }
    pub fn supports_function_tools(self, model: &str) -> bool {
        self.profile(model).is_some_and(|p| p.function_tools)
    }
    pub fn supports_session_delegation(self, model: &str) -> bool {
        self.profile(model).is_some_and(|p| p.delegation)
    }
    pub fn is_voice_only(self, model: &str) -> bool {
        self.is_translation(model) || self.profile(model).is_some_and(|p| !p.frames)
    }
    pub fn supports_frame_input(self, model: &str) -> bool {
        self.profile(model).is_some_and(|p| p.frames)
    }

    pub fn for_connection(provider: crate::llm::ProviderType, base_url: Option<&str>) -> Vec<Self> {
        use crate::llm::provider_boundary::*;
        let mut result = Vec::new();
        if is_openrouter_public_endpoint(provider, base_url) {
            result.push(Self::OpenRouterRealtime);
        }
        if is_openai_public_endpoint(provider, base_url) {
            result.push(Self::OpenAiRealtime);
        }
        if is_xai_public_endpoint(provider, base_url) {
            result.push(Self::GrokVoice);
        }
        if is_step_voice_endpoint(provider, base_url) {
            result.push(Self::StepRealtime);
        }
        if is_gemini_live_endpoint(provider, base_url) {
            result.push(Self::GeminiLive);
        }
        let qwen_account = matches!(
            provider,
            crate::llm::ProviderType::Qwen | crate::llm::ProviderType::AlibabaModelStudio
        );
        let compatible_account = matches!(
            provider,
            crate::llm::ProviderType::OpenAi | crate::llm::ProviderType::Custom
        ) && base_url.is_some_and(|url| !url.trim().is_empty());
        if (qwen_account || compatible_account) && qwen_connection_socket(base_url).is_some() {
            result.push(Self::QwenRealtime);
            if is_qwen_workspace(base_url) {
                result.push(Self::QwenAudioLive);
            }
        }
        result
    }
    pub fn requires_microphone(self) -> bool {
        matches!(self, Self::QwenAudioLive | Self::QwenRealtime)
    }
    pub fn connection_endpoint(
        self,
        base_url: Option<&str>,
        requested: Option<&str>,
    ) -> Result<Option<String>, String> {
        if self == Self::OpenRouterRealtime {
            if requested.is_some_and(|v| !v.trim().is_empty())
                || !crate::llm::provider_boundary::is_openrouter_public_endpoint(
                    crate::llm::ProviderType::OpenRouter,
                    base_url,
                )
            {
                return Err(
                    "Choose the official OpenRouter connection without an endpoint override".into(),
                );
            }
            return Ok(Some("https://openrouter.ai/api/v1".into()));
        }
        if matches!(self, Self::GrokVoice | Self::StepRealtime) {
            let valid = match self {
                Self::GrokVoice => crate::llm::provider_boundary::is_xai_public_endpoint(
                    crate::llm::ProviderType::OpenAi,
                    base_url,
                ),
                Self::StepRealtime => crate::llm::provider_boundary::is_step_voice_endpoint(
                    crate::llm::ProviderType::OpenAi,
                    base_url,
                ),
                _ => false,
            };
            if requested.is_some_and(|v| !v.trim().is_empty()) || !valid {
                return Err(
                    "Choose an official voice connection without an endpoint override".into(),
                );
            }
            return Ok(base_url.map(str::to_owned));
        }
        if !self.requires_microphone() {
            return Ok(base_url.map(str::to_owned));
        }
        let expected = qwen_socket_for(self, base_url)
            .ok_or("Select a compatible Beijing or Singapore Model Studio workspace")?;
        if let Some(requested) = requested.map(str::trim).filter(|v| !v.is_empty()) {
            if url::Url::parse(requested).ok().as_ref() != Some(&expected) {
                return Err(
                    "Qwen Live must use the workspace and region of the selected connection".into(),
                );
            }
        }
        Ok(Some(expected.into()))
    }
    pub fn mode(self) -> LiveMode {
        match self {
            Self::OpenAiRealtime => LiveMode::OpenAiRealtime,
            Self::OpenRouterRealtime => LiveMode::OpenRouterRealtime,
            Self::GrokVoice => LiveMode::GrokVoice,
            Self::StepRealtime => LiveMode::StepRealtime,
            Self::GeminiLive => LiveMode::GeminiLive,
            Self::QwenRealtime => LiveMode::QwenRealtime,
            Self::QwenAudioLive => LiveMode::QwenAudioLive,
        }
    }
    pub fn sample_rate(self) -> u32 {
        match self {
            Self::OpenAiRealtime
            | Self::OpenRouterRealtime
            | Self::GrokVoice
            | Self::StepRealtime => 24_000,
            Self::GeminiLive | Self::QwenRealtime | Self::QwenAudioLive => 16_000,
        }
    }
    pub fn default_model(self) -> &'static str {
        self.route().default_model.as_str()
    }

    /// Use the saved HTTPS connection, never a caller-supplied WebSocket override.
    pub fn default_model_for_connection(self, base_url: Option<&str>) -> &'static str {
        self.route()
            .workspace_default_model
            .as_deref()
            .filter(|_| is_qwen_workspace(base_url))
            .unwrap_or_else(|| self.default_model())
    }
}

impl NativeLiveConfig {
    pub(super) fn request(&self) -> Result<Request<()>, String> {
        self.request_with_transcription(false)
    }

    pub(super) fn request_with_transcription(
        &self,
        transcribe: bool,
    ) -> Result<Request<()>, String> {
        if self.api_key.trim().is_empty() || self.model.trim().is_empty() || self.model.len() > 160
        {
            return Err("Select a live model and a connection with an API key".into());
        }
        if !self.protocol.is_translation(&self.model)
            && (NativeLiveProtocol::OpenAiRealtime.is_translation(&self.model)
                || NativeLiveProtocol::GeminiLive.is_translation(&self.model))
        {
            return Err("The translation model requires its own provider connection".into());
        }
        let mut url = match self.protocol {
            NativeLiveProtocol::OpenRouterRealtime => {
                self.protocol
                    .connection_endpoint(self.base_url.as_deref(), None)?;
                if self.model != self.model.trim() || self.protocol.profile(&self.model).is_none() {
                    return Err("Choose a supported OpenRouter realtime model".into());
                }
                url::Url::parse("wss://openrouter.ai/api/alpha/realtime").unwrap()
            }
            NativeLiveProtocol::GrokVoice | NativeLiveProtocol::StepRealtime => {
                if self.protocol.profile(&self.model).is_none() || self.model.trim() != self.model {
                    return Err("Choose a supported realtime voice model".into());
                }
                // Keep bearer credentials on the exact host that owns the connection.
                let base = self
                    .protocol
                    .connection_endpoint(self.base_url.as_deref(), None)?
                    .ok_or("Missing voice endpoint")?;
                let mut url = url::Url::parse(&base).map_err(|_| "Invalid voice endpoint")?;
                url.set_scheme("wss").map_err(|_| "Invalid voice scheme")?;
                url.set_path("/v1/realtime");
                url
            }
            NativeLiveProtocol::QwenAudioLive => {
                if self.protocol.profile(&self.model).is_none() {
                    return Err("Choose a supported Qwen Audio Live session model".into());
                }
                verified_qwen_endpoint(self.protocol, self.base_url.as_deref().unwrap_or_default())?
            }
            NativeLiveProtocol::QwenRealtime => {
                let url = verified_qwen_endpoint(
                    self.protocol,
                    self.base_url.as_deref().unwrap_or_default(),
                )?;
                if self
                    .protocol
                    .profile(&self.model)
                    .is_some_and(|p| p.workspace_only)
                    && matches!(
                        url.host_str(),
                        Some("dashscope.aliyuncs.com" | "dashscope-intl.aliyuncs.com")
                    )
                {
                    return Err("Qwen3.8 Omni Realtime requires a workspace-specific Model Studio connection".into());
                }
                url
            }
            NativeLiveProtocol::OpenAiRealtime => {
                if !crate::llm::provider_boundary::is_openai_public_endpoint(
                    crate::llm::ProviderType::OpenAi,
                    self.base_url.as_deref(),
                ) {
                    return Err("Native OpenAI Live requires a verified OpenAI endpoint; use incremental mode for other endpoints".into());
                }
                url::Url::parse(if self.protocol.is_translation(&self.model) {
                    "wss://api.openai.com/v1/realtime/translations"
                } else if self.protocol.is_voice_only(&self.model) {
                    "wss://api.openai.com/v1/live/sessions"
                } else {
                    "wss://api.openai.com/v1/realtime"
                })
                .unwrap()
            }
            NativeLiveProtocol::GeminiLive => {
                if !crate::llm::provider_boundary::is_gemini_live_endpoint(
                    crate::llm::ProviderType::Google,
                    self.base_url.as_deref(),
                ) {
                    return Err("Native Gemini Live requires a verified Google endpoint; use incremental mode for other endpoints".into());
                }
                url::Url::parse(if self.gemini_duplex() {
                    super::gemini_duplex::ENDPOINT
                } else {
                    "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent"
                }).unwrap()
            }
        };
        match self.protocol {
            NativeLiveProtocol::QwenAudioLive => {
                url.query_pairs_mut().append_pair(
                    "model",
                    self.protocol
                        .route()
                        .service_model
                        .as_deref()
                        .expect("Audio Live service model"),
                );
            }
            NativeLiveProtocol::OpenAiRealtime
                if self.protocol.supports_session_delegation(&self.model) => {}
            NativeLiveProtocol::OpenAiRealtime
            | NativeLiveProtocol::OpenRouterRealtime
            | NativeLiveProtocol::GrokVoice
            | NativeLiveProtocol::StepRealtime
            | NativeLiveProtocol::QwenRealtime => {
                url.query_pairs_mut()
                    .append_pair("model", self.model.trim());
            }
            NativeLiveProtocol::GeminiLive if self.gemini_duplex() => {}
            NativeLiveProtocol::GeminiLive => {
                url.query_pairs_mut()
                    .append_pair("key", self.api_key.trim());
            }
        }
        if transcribe
            && self.protocol == NativeLiveProtocol::OpenRouterRealtime
            && super::openrouter::correlated(&self.model)
        {
            // The same model can also route to Azure Voice Live, which
            // rejects the transcriber required to correlate caller turns.
            url.query_pairs_mut()
                .append_pair("provider", r#"{"only":["openai"]}"#);
        }
        let mut request = url
            .as_str()
            .into_client_request()
            .map_err(|_| "Invalid live endpoint")?;
        if self.gemini_duplex() {
            request.headers_mut().insert(
                "x-goog-api-key",
                self.api_key
                    .trim()
                    .parse()
                    .map_err(|_| "Invalid live credential format")?,
            );
        } else if self.protocol != NativeLiveProtocol::GeminiLive {
            request.headers_mut().insert(
                "Authorization",
                format!("Bearer {}", self.api_key.trim())
                    .parse()
                    .map_err(|_| "Invalid live credential format")?,
            );
        }
        Ok(request)
    }

    pub(super) fn setup(&self, instructions: &str, voice: bool, chat_tools: bool) -> Value {
        let profile = self.protocol.profile(&self.model);
        let transcriber = profile.and_then(|p| p.transcriber.as_deref());
        let default_voice = self.protocol.default_voice(&self.model);
        let mut setup = match self.protocol {
            NativeLiveProtocol::OpenRouterRealtime => {
                super::openrouter::setup(self, instructions, voice)
            }
            NativeLiveProtocol::StepRealtime => json!({
                "type":"session.update","event_id":uuid::Uuid::new_v4(),
                "session":{"instructions":instructions,"modalities":["text","audio"],
                    "input_audio_format":"pcm16","output_audio_format":"pcm16",
                    "turn_detection":{"type":"server_vad"}}
            }),
            NativeLiveProtocol::GrokVoice => json!({
                "type":"session.update","session":{
                    "voice":default_voice,"instructions":instructions,
                    "turn_detection":{"type":"server_vad"},
                    "audio":{
                        "input":{"format":{"type":"audio/pcm","rate":24000},"transcription":{"model":transcriber}},
                        "output":{"format":{"type":"audio/pcm","rate":24000}}
                    }
                }
            }),
            NativeLiveProtocol::QwenAudioLive => {
                super::qwen_audio_live::setup(&self.model, instructions)
            }
            NativeLiveProtocol::QwenRealtime => {
                let mut session = json!({
                    "modalities":["text"], "instructions":instructions, "turn_detection":null
                });
                if let Some(id) = transcriber {
                    session["input_audio_transcription"] = json!({"model":id});
                }
                let omni =
                    profile.is_some_and(|p| matches!(p.wire.as_str(), "omni" | "omniNested"));
                if omni {
                    session["audio"] = json!({
                        "input":{"format":{"type":"pcm","sample_rate":16000}},
                        "output":{"format":{"type":"pcm","sample_rate":24000}}
                    });
                } else {
                    session["input_audio_format"] = json!("pcm");
                    session["output_audio_format"] = json!("pcm");
                }
                if let Some(voice) = default_voice {
                    session["voice"] = json!(voice);
                }
                if voice {
                    session["modalities"] = json!(["text", "audio"]);
                    session["turn_detection"] =
                        json!({"type": if omni { "semantic_vad" } else { "server_vad" }});
                }
                json!({"type":"session.update","session":session})
            }
            NativeLiveProtocol::OpenAiRealtime => {
                let mut session = json!({
                    "type":"realtime", "model":self.model, "output_modalities":[if voice { "audio" } else { "text" }],
                    "instructions":instructions, "tools":[],
                    "audio":{"input":{
                        "format":{"type":"audio/pcm","rate":24000},
                        "transcription":{"model":transcriber},
                        "turn_detection":{"type":"server_vad","create_response":voice,"interrupt_response":voice}
                    }}
                });
                if transcriber.is_none() {
                    session["audio"]["input"]
                        .as_object_mut()
                        .unwrap()
                        .remove("transcription");
                }
                if voice {
                    session["audio"]["output"] =
                        json!({"format":{"type":"audio/pcm","rate":24000}});
                }
                json!({"type":"session.update","session":session})
            }
            NativeLiveProtocol::GeminiLive => json!({"setup":{
                "model":format!("models/{}", self.model.trim_start_matches("models/")),
                "generationConfig":{"responseModalities":["AUDIO"]},
                "systemInstruction":{"parts":[{"text":instructions}]},
                "contextWindowCompression":{"slidingWindow":{}},
                "inputAudioTranscription":{}, "outputAudioTranscription":{}
            }}),
        };
        if chat_tools
            && (self.protocol != NativeLiveProtocol::OpenRouterRealtime
                || self.protocol.supports_function_tools(&self.model))
        {
            let key = if self.protocol == NativeLiveProtocol::GeminiLive {
                "setup"
            } else {
                "session"
            };
            setup[key]["tools"] =
                super::delegation::tool_declaration(self.protocol, self.non_blocking_tools());
        }
        setup
    }
    pub(super) fn non_blocking_tools(&self) -> bool {
        self.protocol
            .profile(&self.model)
            .is_some_and(|p| p.non_blocking)
    }
    pub(super) fn schedules_tool_results(&self) -> bool {
        self.protocol
            .profile(&self.model)
            .is_some_and(|p| p.scheduled_results)
    }
    pub(super) fn safe_error(&self, message: &str) -> String {
        let key = self.api_key.trim();
        let message = if key.is_empty() {
            message.to_owned()
        } else {
            let encoded: String = url::form_urlencoded::byte_serialize(key.as_bytes()).collect();
            message.replace(&encoded, "[REDACTED]")
        };
        crate::sensitive_data::sanitize_diagnostic(&message, Some(key))
            .chars()
            .take(500)
            .collect()
    }
}

/// A workspace-scoped endpoint must be entered explicitly. Never send a saved
/// credential to a host inferred from a model's name or an arbitrary URL.
const QWEN_REALTIME_PATH: &str = "/api-ws/v1/realtime";

fn is_qwen_workspace(base_url: Option<&str>) -> bool {
    matches!(
        base_url.and_then(crate::provider_catalog::alibaba_workspace_region),
        Some("cn-beijing" | "ap-southeast-1")
    )
}

fn qwen_connection_socket(base_url: Option<&str>) -> Option<url::Url> {
    let base = base_url
        .map(str::trim)
        .filter(|base| !base.is_empty())
        .unwrap_or("https://dashscope.aliyuncs.com/compatible-mode/v1");
    let mut url = url::Url::parse(base).ok()?;
    let regional = matches!(
        url.host_str(),
        Some("dashscope.aliyuncs.com" | "dashscope-intl.aliyuncs.com")
    );
    if !(regional || is_qwen_workspace(Some(base)))
        || url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path().trim_end_matches('/') != "/compatible-mode/v1"
    {
        return None;
    }
    url.set_scheme("wss").ok()?;
    url.set_path(QWEN_REALTIME_PATH);
    Some(url)
}

/// Keep the live handshake on the authority that owns this saved credential.
pub fn qwen_live_destination(
    base_url: Option<&str>,
    requested: Option<&str>,
) -> Result<String, String> {
    NativeLiveProtocol::QwenRealtime
        .connection_endpoint(base_url, requested)?
        .ok_or_else(|| "Invalid Qwen connection".into())
}

fn qwen_socket_for(protocol: NativeLiveProtocol, base_url: Option<&str>) -> Option<url::Url> {
    let mut url = qwen_connection_socket(base_url)?;
    if protocol == NativeLiveProtocol::QwenAudioLive {
        base_url.and_then(crate::provider_catalog::alibaba_workspace_region)?;
        url.set_path("/api-ws/v1/live");
    }
    Some(url)
}

pub(super) fn verified_qwen_endpoint(
    protocol: NativeLiveProtocol,
    value: &str,
) -> Result<url::Url, String> {
    let url = url::Url::parse(value).map_err(|_| "Invalid Qwen Live WebSocket URL")?;
    let mut chat = url.clone();
    chat.set_scheme("https")
        .map_err(|_| "Invalid Qwen Live scheme")?;
    chat.set_path("/compatible-mode/v1");
    if qwen_socket_for(protocol, Some(chat.as_str())).as_ref() != Some(&url) {
        return Err("Use the exact Beijing or Singapore Model Studio WebSocket endpoint".into());
    }
    Ok(url)
}

/// Final wire projection for client events. The Step API uses event_id to
/// correlate asynchronous errors, including those for audio and tool results.
/// Preserve the ID carried by cancellation packets for the local error fence.
pub(super) fn client_event(protocol: NativeLiveProtocol, mut packet: Value) -> Value {
    if protocol == NativeLiveProtocol::StepRealtime && packet["type"].is_string() {
        if packet["event_id"].as_str().is_none_or(str::is_empty) {
            packet["event_id"] = json!(uuid::Uuid::new_v4());
        }
        // Step uses text for assistant history and input_text for user items.
        if packet["type"] == "conversation.item.create"
            && packet["item"]["type"] == "message"
            && packet["item"]["role"] == "assistant"
        {
            if let Some(parts) = packet["item"]["content"].as_array_mut() {
                for part in parts {
                    if part["type"] == "output_text" {
                        part["type"] = json!("text");
                    }
                }
            }
        }
    }
    packet
}

pub(super) fn audio(protocol: NativeLiveProtocol, data: &[u8]) -> Value {
    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.encode(data);
    match protocol {
        NativeLiveProtocol::QwenAudioLive => {
            json!({"type":"session.input_audio.append","audio":data})
        }
        NativeLiveProtocol::OpenAiRealtime
        | NativeLiveProtocol::OpenRouterRealtime
        | NativeLiveProtocol::GrokVoice
        | NativeLiveProtocol::StepRealtime
        | NativeLiveProtocol::QwenRealtime => {
            json!({"type":"input_audio_buffer.append","audio":data})
        }
        NativeLiveProtocol::GeminiLive => {
            json!({"realtimeInput":{"audio":{"data":data,"mimeType":"audio/pcm;rate=16000"}}})
        }
    }
}

pub(super) fn frame(protocol: NativeLiveProtocol, frame: &Frame, item_id: &str) -> Option<Value> {
    Some(match protocol {
        NativeLiveProtocol::QwenAudioLive
        | NativeLiveProtocol::GrokVoice
        | NativeLiveProtocol::StepRealtime => return None,
        NativeLiveProtocol::QwenRealtime => {
            json!({"type":"input_image_buffer.append","image":frame.data})
        }
        NativeLiveProtocol::OpenAiRealtime | NativeLiveProtocol::OpenRouterRealtime => {
            // Keep the frame id beside the pixels in one deletable item.
            // A small image label can be unreadable after provider resizing.
            // Never include a title, OCR, caller text or an id for ordinary Live.
            let mut content = vec![
                json!({"type":"input_image","image_url":format!("data:{};base64,{}",frame.mime_type,frame.data)}),
            ];
            if let Some(n) = frame.desktop_number {
                content.push(json!({"type":"input_text","text":format!("FRAME {n} — current view only, no new request. For a visible target use frame={n} and integer x,y (0 to 1000 across this image). No extra look needed.")}));
            }
            json!({"type":"conversation.item.create","item":{"id":item_id,"type":"message","role":"user","content":content}})
        }
        NativeLiveProtocol::GeminiLive => {
            json!({"realtimeInput":{"video":{"data":frame.data,"mimeType":frame.mime_type}}})
        }
    })
}

pub(super) fn text(protocol: NativeLiveProtocol, text: &str) -> Value {
    match protocol {
        NativeLiveProtocol::OpenAiRealtime
        | NativeLiveProtocol::OpenRouterRealtime
        | NativeLiveProtocol::GrokVoice
        | NativeLiveProtocol::StepRealtime
        | NativeLiveProtocol::QwenRealtime
        | NativeLiveProtocol::QwenAudioLive => {
            let event = if protocol == NativeLiveProtocol::QwenAudioLive {
                "session.item.create"
            } else {
                "conversation.item.create"
            };
            json!({"type":event,"item":{"type":"message","role":"user","content":[{"type":"input_text","text":text}]}})
        }
        NativeLiveProtocol::GeminiLive => json!({"realtimeInput":{"text":text}}),
    }
}

pub(super) fn respond(protocol: NativeLiveProtocol, meeting: bool) -> Option<Value> {
    Some(match protocol {
        NativeLiveProtocol::QwenAudioLive => return None,
        NativeLiveProtocol::QwenRealtime
        | NativeLiveProtocol::OpenRouterRealtime
        | NativeLiveProtocol::GrokVoice
        | NativeLiveProtocol::StepRealtime => {
            json!({"type":"response.create"})
        }
        NativeLiveProtocol::OpenAiRealtime => {
            json!({"type":"response.create","response":{"output_modalities":["text"]}})
        }
        NativeLiveProtocol::GeminiLive => {
            let prompt = if meeting {
                "Apply the configured meeting task and output language. For interpretation translate only new speech. For notes return the updated, complete document."
            } else {
                "Briefly summarize meaningful new observations and speech since your last update. Avoid repeating unchanged details."
            };
            json!({"clientContent":{"turns":[{"role":"user","parts":[{"text":prompt}]}],"turnComplete":true}})
        }
    })
}

pub(super) enum NativeEvent {
    ToolCall {
        id: String,
        name: String,
        args: Value,
    },
    ContinuousCaption {
        role: &'static str,
        text: String,
        end_ms: Option<u64>,
    },
    ClientTask {
        id: String,
        offset_ms: Option<u64>,
    },
    Closed(Option<&'static str>),
    CancelDelegation(String),
    Ready,
    Started,
    OutputAudio {
        item_id: String,
        content_index: u32,
        data: String,
    },
    Interrupted,
    Notice(&'static str),
    Entry {
        id: String,
        role: &'static str,
        text: String,
        append: bool,
        complete: bool,
    },
    TurnComplete,
    AudioCommitted,
    Error(String),
}

#[derive(Default)]
pub(super) struct Decoder {
    receive_audio: bool,
    router_google: bool,
    router_transcript: u64,
    recent_audio_events: std::collections::VecDeque<String>,
    completed_responses: std::collections::VecDeque<String>,
    qwen_audio_end_ms: Option<f64>,
    turn: u64,
    generating: bool,
    interrupted: bool,
    active_response: Option<String>,
    // Arguments-done is also sent on interruption. Execute only after the
    // response commits and all of its function call items are known.
    pending_calls: std::collections::BTreeMap<String, NativeEvent>,
}
impl Decoder {
    pub(super) fn configure_router(&mut self, config: &NativeLiveConfig) {
        self.router_google = config.router_google();
    }

    fn input_id(&self, protocol: NativeLiveProtocol, item: &str) -> String {
        if self.router_google
            && protocol == NativeLiveProtocol::OpenRouterRealtime
            && item.is_empty()
        {
            // Gemini's relay sends null item_id. Keep separate final
            // utterances without treating this ID as an ASR commit proof.
            format!("input:router:{}", self.router_transcript)
        } else {
            format!("input:{item}")
        }
    }

    pub(super) fn new(receive_audio: bool) -> Self {
        Self {
            receive_audio,
            ..Self::default()
        }
    }

    /// A VAD notification is advisory on a tool-bearing connection. In
    /// particular, do not poison a pending response, mute its later audio,
    /// or discard buffered calls because of an untranscribed sound. An
    /// explicit server cancellation still goes through the normal decoder.
    pub(super) fn parse_control(
        &mut self,
        protocol: NativeLiveProtocol,
        value: &Value,
    ) -> Vec<NativeEvent> {
        if value["type"] == "input_audio_buffer.speech_started" {
            return Vec::new();
        }
        self.parse(protocol, value)
    }

    pub(super) fn revoke_response(&mut self) {
        self.interrupted = true;
        self.pending_calls.clear();
    }

    fn buffer_call(&mut self, value: &Value) -> Result<(), &'static str> {
        let id = value["call_id"].as_str().unwrap_or_default();
        let name = value["name"].as_str().unwrap_or_default();
        if id.is_empty() || id.len() > 160 || name.is_empty() || name.len() > 128 {
            return Ok(());
        }
        if !self.pending_calls.contains_key(id) && self.pending_calls.len() >= 64 {
            return Err("The live provider exceeded the tool-call envelope for one response");
        }
        let args = value["arguments"]
            .as_str()
            .filter(|a| a.len() <= 32 * 1024)
            .and_then(|a| serde_json::from_str(a).ok())
            .unwrap_or(Value::Null);
        self.pending_calls.insert(
            id.into(),
            NativeEvent::ToolCall {
                id: id.into(),
                name: name.into(),
                args,
            },
        );
        Ok(())
    }

    pub(super) fn parse(
        &mut self,
        protocol: NativeLiveProtocol,
        value: &Value,
    ) -> Vec<NativeEvent> {
        let mut events = Vec::new();
        let field = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default();
        if self.receive_audio
            && matches!(
                field("type"),
                "response.audio.delta"
                    | "response.output_audio.delta"
                    | "session.output_audio.delta"
            )
        {
            // The local sequence is assigned after decoding. A redelivered
            // provider event otherwise gets a fresh sequence and plays twice.
            let id = field("event_id");
            if !id.is_empty() && id.len() <= 256 {
                if self.recent_audio_events.iter().any(|seen| seen == id) {
                    return events;
                }
                if self.recent_audio_events.len() == 256 {
                    self.recent_audio_events.pop_front();
                }
                self.recent_audio_events.push_back(id.to_owned());
            }
        }
        match protocol {
            NativeLiveProtocol::QwenAudioLive => {
                return super::qwen_audio_live::decode(
                    value,
                    self.receive_audio,
                    &mut self.qwen_audio_end_ms,
                )
            }
            NativeLiveProtocol::OpenAiRealtime
            | NativeLiveProtocol::OpenRouterRealtime
            | NativeLiveProtocol::GrokVoice
            | NativeLiveProtocol::StepRealtime
            | NativeLiveProtocol::QwenRealtime => {
                // A delayed duplicate of the cancelled turn must not finish
                // its successor or issue calls under the new user's request.
                let response_id = value["response_id"]
                    .as_str()
                    .or_else(|| value.pointer("/response/id").and_then(Value::as_str));
                if field("type").starts_with("response.")
                    && response_id
                        .is_some_and(|id| self.completed_responses.iter().any(|seen| seen == id))
                {
                    return events;
                }
                match field("type") {
                    "response.function_call_arguments.done" => {
                        if value["response_id"]
                            .as_str()
                            .zip(self.active_response.as_deref())
                            .is_none_or(|(a, b)| a == b)
                        {
                            if let Err(error) = self.buffer_call(value) {
                                events.push(NativeEvent::Error(error.into()));
                            } else if self.router_google {
                                // Both Google relays issue independent calls.
                                // Their results resume automatically.
                                events
                                    .extend(std::mem::take(&mut self.pending_calls).into_values());
                            }
                        }
                    }
                    "session.updated" => events.push(NativeEvent::Ready),
                    "response.created" => {
                        self.pending_calls.clear();
                        self.active_response = value
                            .pointer("/response/id")
                            .and_then(Value::as_str)
                            .map(str::to_owned);
                        self.interrupted = false;
                        events.push(NativeEvent::Started);
                    }
                    "input_audio_buffer.speech_started" => {
                        self.interrupted = true;
                        events.push(NativeEvent::Interrupted);
                    }
                    "response.audio.delta" | "response.output_audio.delta"
                        if self.receive_audio && !self.interrupted =>
                    {
                        let item_id = if self.router_google && field("item_id").is_empty() {
                            response_id
                                .or(self.active_response.as_deref())
                                .unwrap_or("router-video")
                        } else {
                            field("item_id")
                        };
                        let data = field("delta");
                        if !item_id.is_empty() && !data.is_empty() {
                            events.push(NativeEvent::OutputAudio {
                                item_id: item_id.into(),
                                content_index: value
                                    .get("content_index")
                                    .and_then(Value::as_u64)
                                    .and_then(|n| u32::try_from(n).ok())
                                    .unwrap_or(0),
                                data: data.into(),
                            });
                        }
                    }
                    "response.text.delta"
                    | "response.audio_transcript.delta"
                    | "response.output_text.delta"
                    | "response.output_audio_transcript.delta" => events.push(NativeEvent::Entry {
                        id: format!(
                            "output:{}",
                            response_id
                                .or(self.active_response.as_deref())
                                .unwrap_or_else(|| field("item_id"))
                        ),
                        role: "assistant",
                        text: field("delta").into(),
                        append: true,
                        complete: false,
                    }),
                    "response.text.done"
                    | "response.audio_transcript.done"
                    | "response.output_text.done"
                    | "response.output_audio_transcript.done" => events.push(NativeEvent::Entry {
                        id: format!(
                            "output:{}",
                            response_id
                                .or(self.active_response.as_deref())
                                .unwrap_or_else(|| field("item_id"))
                        ),
                        role: "assistant",
                        text: value
                            .get("text")
                            .or_else(|| value.get("transcript"))
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .into(),
                        append: false,
                        complete: true,
                    }),
                    "conversation.item.input_audio_transcription.updated"
                        if matches!(
                            protocol,
                            NativeLiveProtocol::GrokVoice | NativeLiveProtocol::OpenRouterRealtime
                        ) =>
                    {
                        // Grok sends the entire revised hypothesis, including
                        // corrections. Appending it duplicates every prefix.
                        let text = value["transcript"]
                            .as_str()
                            .or_else(|| value["text"].as_str())
                            .unwrap_or_default();
                        if !text.is_empty() && !field("item_id").is_empty() {
                            events.push(NativeEvent::Entry {
                                id: format!("input:{}", field("item_id")),
                                role: "user",
                                text: text.into(),
                                append: false,
                                complete: false,
                            });
                        }
                    }
                    "conversation.item.input_audio_transcription.delta" => {
                        let qwen = protocol == NativeLiveProtocol::QwenRealtime;
                        events.push(NativeEvent::Entry {
                            id: self.input_id(protocol, field("item_id")),
                            role: "user",
                            text: if qwen {
                                format!("{}{}", field("text"), field("stash"))
                            } else {
                                field("delta").into()
                            },
                            append: !qwen,
                            complete: false,
                        })
                    }
                    "conversation.item.input_audio_transcription.completed" => {
                        events.push(NativeEvent::Entry {
                            id: self.input_id(protocol, field("item_id")),
                            role: "user",
                            text: field("transcript").into(),
                            append: false,
                            complete: true,
                        });
                        self.router_transcript = self.router_transcript.wrapping_add(1);
                    }
                    "input_audio_buffer.committed" => events.push(NativeEvent::AudioCommitted),
                    "response.cancelled" if protocol == NativeLiveProtocol::StepRealtime => {
                        // Step may acknowledge response.cancel separately.
                        // Never release buffered calls or end a successor turn.
                        if self
                            .active_response
                            .as_deref()
                            .is_some_and(|active| response_id.is_some_and(|id| id != active))
                            || (self.active_response.is_none() && !self.interrupted)
                        {
                            return events;
                        }
                        let active = self.active_response.take();
                        if let Some(id) = response_id
                            .or(active.as_deref())
                            .filter(|s| !s.is_empty() && s.len() <= 256)
                        {
                            if self.completed_responses.len() == 32 {
                                self.completed_responses.pop_front();
                            }
                            self.completed_responses.push_back(id.to_owned());
                        }
                        self.interrupted = true;
                        self.pending_calls.clear();
                        events.push(NativeEvent::TurnComplete);
                    }
                    "response.done" => {
                        let status = value.pointer("/response/status").and_then(Value::as_str);
                        if self
                            .active_response
                            .as_deref()
                            .zip(value.pointer("/response/id").and_then(Value::as_str))
                            .is_some_and(|(a, b)| a != b)
                        {
                            return events;
                        }
                        if let Some(id) = response_id.filter(|id| !id.is_empty() && id.len() <= 256)
                        {
                            if self.completed_responses.len() == 32 {
                                self.completed_responses.pop_front();
                            }
                            self.completed_responses.push_back(id.to_owned());
                        }
                        self.active_response = None;
                        if status == Some("completed") && !self.interrupted && !self.router_google {
                            if let Some(items) =
                                value.pointer("/response/output").and_then(Value::as_array)
                            {
                                self.pending_calls.clear();
                                for call in items.iter().filter(|i| {
                                    i["type"] == "function_call"
                                        && i["status"].as_str().is_none_or(|s| s == "completed")
                                }) {
                                    if let Err(error) = self.buffer_call(call) {
                                        return vec![NativeEvent::Error(error.into())];
                                    }
                                }
                            }
                            events.extend(std::mem::take(&mut self.pending_calls).into_values());
                        } else {
                            self.pending_calls.clear();
                        }
                        if matches!(
                            value.pointer("/response/status").and_then(Value::as_str),
                            Some("cancelled" | "incomplete")
                        ) {
                            if let Some(id) = value.pointer("/response/id").and_then(Value::as_str)
                            {
                                events.push(NativeEvent::Entry {
                                    id: format!("output:{id}"),
                                    role: "assistant",
                                    text: String::new(),
                                    append: true,
                                    complete: false,
                                });
                            }
                        }
                        if value.pointer("/response/status").and_then(Value::as_str)
                            == Some("failed")
                        {
                            events.push(NativeEvent::Error(
                                "The live provider could not complete this response".into(),
                            ));
                        } else {
                            events.push(NativeEvent::TurnComplete);
                        }
                    }
                    "error"
                        if protocol == NativeLiveProtocol::OpenRouterRealtime
                            && value["error"]["code"] == "session_option_ignored" => {}
                    "error" => events.push(NativeEvent::Error(
                        value
                            .pointer("/error/message")
                            .and_then(Value::as_str)
                            .unwrap_or("Live provider error")
                            .into(),
                    )),
                    _ => {}
                }
            }
            NativeLiveProtocol::GeminiLive => {
                if let Some(calls) = value
                    .pointer("/toolCall/functionCalls")
                    .and_then(Value::as_array)
                {
                    for call in calls {
                        events.push(NativeEvent::ToolCall {
                            id: call["id"].as_str().unwrap_or_default().into(),
                            name: call["name"].as_str().unwrap_or_default().into(),
                            args: call.get("args").cloned().unwrap_or_else(|| json!({})),
                        });
                    }
                }
                if let Some(ids) = value
                    .pointer("/toolCallCancellation/ids")
                    .and_then(Value::as_array)
                {
                    events.extend(
                        ids.iter()
                            .filter_map(Value::as_str)
                            .map(|id| NativeEvent::CancelDelegation(id.into())),
                    );
                }
                if value.get("setupComplete").is_some() {
                    events.push(NativeEvent::Ready);
                }
                if value.get("goAway").is_some() {
                    events.push(NativeEvent::Notice(
                        "The provider will close this Live connection soon. Finish this turn or start another session.",
                    ));
                }
                if let Some(error) = value.get("error") {
                    events.push(NativeEvent::Error(
                        error
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("Live provider error")
                            .into(),
                    ));
                }
                if let Some(content) = value.get("serverContent") {
                    if content.get("interrupted").and_then(Value::as_bool) == Some(true) {
                        self.interrupted = true;
                        events.push(NativeEvent::Interrupted);
                    }
                    if !self.generating
                        && (content.get("modelTurn").is_some()
                            || content.get("outputTranscription").is_some())
                    {
                        self.generating = true;
                        events.push(NativeEvent::Started);
                    }
                    for (key, role) in [
                        ("inputTranscription", "user"),
                        ("outputTranscription", "assistant"),
                    ] {
                        // Some Gemini transports mark an input chunk as
                        // unfinished or seal it without repeating its text.
                        // Do not merge interimInputTranscription into words.
                        let finished = (role == "user")
                            .then(|| content[key]["finished"].as_bool())
                            .flatten();
                        if let Some(text) = content
                            .get(key)
                            .and_then(|v| v.get("text"))
                            .and_then(Value::as_str)
                            .or_else(|| finished.map(|_| ""))
                        {
                            events.push(NativeEvent::Entry {
                                id: format!("{role}:{}", self.turn),
                                role,
                                text: text.into(),
                                append: true,
                                complete: finished == Some(true),
                            });
                        }
                    }
                    if !self.interrupted {
                        if let Some(parts) = content
                            .pointer("/modelTurn/parts")
                            .and_then(Value::as_array)
                        {
                            for part in parts {
                                if part.get("thought").and_then(Value::as_bool) == Some(true) {
                                    continue;
                                }
                                if let Some(audio) =
                                    part.get("inlineData").filter(|_| self.receive_audio)
                                {
                                    if matches!(
                                        audio.get("mimeType").and_then(Value::as_str),
                                        Some("audio/pcm;rate=24000" | "audio/pcm")
                                    ) {
                                        if let Some(data) =
                                            audio.get("data").and_then(Value::as_str)
                                        {
                                            events.push(NativeEvent::OutputAudio {
                                                item_id: format!("assistant:{}", self.turn),
                                                content_index: 0,
                                                data: data.into(),
                                            });
                                        }
                                    }
                                }
                                if let Some(text) = part
                                    .get("text")
                                    .and_then(Value::as_str)
                                    .filter(|_| content.get("outputTranscription").is_none())
                                {
                                    events.push(NativeEvent::Entry {
                                        id: format!("assistant:{}", self.turn),
                                        role: "assistant",
                                        text: text.into(),
                                        append: true,
                                        complete: false,
                                    });
                                }
                            }
                        }
                    }
                    if content.get("turnComplete").and_then(Value::as_bool) == Some(true) {
                        for role in ["user", "assistant"] {
                            events.push(NativeEvent::Entry {
                                id: format!("{role}:{}", self.turn),
                                role,
                                text: String::new(),
                                append: true,
                                complete: role == "user" || !self.interrupted,
                            });
                        }
                        self.turn += 1;
                        self.generating = false;
                        // A superseded turn can end while the provider is
                        // already processing its replacement. Do not suppress
                        // that new answer waiting for the whole session to idle.
                        if self.interrupted
                            || content.get("interactionStatus").and_then(Value::as_str)
                                != Some("IN_PROGRESS")
                        {
                            events.push(NativeEvent::TurnComplete);
                        }
                        self.interrupted = false;
                    }
                }
            }
        }
        events
    }
}
