//! LLM provider types and traits for the agent framework.

use async_trait::async_trait;
use bytes::Bytes;
use futures::{stream::BoxStream, Stream, StreamExt};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

use crate::error::CoreError;
use crate::provider_catalog::model_supports_vision_from_catalog;
use crate::provider_registry::{provider_adapter_for_type, ProviderAdapterKind};

pub mod anthropic;
pub mod bedrock;
mod catalog_response;
pub mod copilot;
pub mod document;
pub mod fallback;
pub mod google;
mod message;
pub mod message_validation;
pub mod model_contract;
mod moonshot_schema;
pub mod native_search;
pub mod ollama;
pub mod openai;
pub mod prompt_cache;
pub(crate) mod provider_boundary;
pub mod provider_turn;
pub mod reasoning_profile;
pub mod reasoning_replay;
pub(crate) mod request_timeout;
pub(crate) mod tool_schema;
mod vertex;
pub use message::{Message, MessageData};
#[cfg(test)]
mod message_snapshot_tests;
pub mod streaming;
pub(crate) mod transport;

// ---------------------------------------------------------------------------
// Core message types
// ---------------------------------------------------------------------------

/// Role of a message participant.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

/// Provider-neutral stability of a prompt segment. Wire adapters use this
/// metadata to place supported cache boundaries without inferring intent from
/// a message role.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PromptStability {
    Stable,
    Replayable,
    Volatile,
}

/// Lifetime of compiler-owned prompt material within one agent turn.
///
/// `PromptStability` controls provider caching; it does not say whether a
/// volatile instruction is enduring turn scaffolding or a replaceable
/// per-sample directive. Keeping that distinction typed prevents answer-only
/// projection from discarding route, orchestration, and workflow constraints.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PromptLifetime {
    #[default]
    Turn,
    Step,
}

impl PromptLifetime {
    fn is_turn(&self) -> bool {
        *self == Self::Turn
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum CacheBoundaryHint {
    PolicyEnd,
    StableEvidenceEnd,
    ReplayableTurnTail,
    LatestToolRound,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PromptCacheHint {
    pub stability: PromptStability,
    pub boundary: CacheBoundaryHint,
    #[serde(default, skip_serializing_if = "PromptLifetime::is_turn")]
    pub lifetime: PromptLifetime,
}

/// A single part of a multimodal message content.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ContentPart {
    /// Plain text content.
    #[serde(rename = "text")]
    Text { text: String },
    /// Base64-encoded image data.
    #[serde(rename = "image")]
    Image {
        /// MIME type (e.g., "image/jpeg", "image/png", "image/webp", "image/gif")
        media_type: String,
        /// Base64-encoded image data
        data: String,
    },
    /// Validated file evidence. Raw bytes live only in the active request;
    /// serialized histories retain the local extraction fallback.
    Document {
        document: Box<document::DocumentInput>,
    },
    /// Provider-native replay sidecar. It is never rendered as user-visible
    /// content; wire adapters consume it only when the route snapshot matches.
    #[serde(rename = "providerTurn")]
    ProviderTurn {
        envelope: Box<provider_turn::ProviderTurnEnvelope>,
    },
}

/// A tool invocation requested by the model.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallRequest {
    pub id: String,
    pub name: String,
    /// JSON-encoded arguments.
    pub arguments: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thought_signature: Option<String>,
}

/// Provider-specific reasoning effort level.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningEffort {
    None,
    Minimal,
    Low,
    Medium,
    High,
    Max,
    XHigh,
    Ultra,
    /// Explicit operator setting for one self-hosted route with incomplete metadata.
    Manual {
        provider: ProviderType,
        endpoint_id: String,
        model: String,
        value: String,
    },
    /// An exact setting published by a model's local or compatible runtime.
    #[serde(untagged)]
    Native(String),
}

impl std::fmt::Display for ReasoningEffort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::None => write!(f, "none"),
            Self::Minimal => write!(f, "minimal"),
            Self::Low => write!(f, "low"),
            Self::Medium => write!(f, "medium"),
            Self::High => write!(f, "high"),
            Self::Max => write!(f, "max"),
            Self::XHigh => write!(f, "xhigh"),
            Self::Ultra => write!(f, "ultra"),
            Self::Manual { value, .. } => f.write_str(value),
            Self::Native(value) => f.write_str(value),
        }
    }
}

impl ReasoningEffort {
    // Persistent is an opt-in time policy, never a fixed effort chosen by
    // automatic power, fallback, or subagent policies.
    pub(crate) fn is_persistent(&self) -> bool {
        matches!(self, Self::Native(value) if value == "persistent")
    }

    pub(crate) fn disables_thinking(&self) -> bool {
        matches!(self, Self::None)
            || matches!(self, Self::Manual { value, .. } if value == "none")
            || matches!(self, Self::Manual { provider: ProviderType::Ollama, value, .. } if value == "false")
    }

    fn deepseek_level(&self) -> Self {
        match self {
            Self::None => Self::None,
            Self::Minimal | Self::Low => Self::Low,
            Self::Medium | Self::High | Self::XHigh => Self::High,
            Self::Max | Self::Ultra => Self::Max,
            Self::Native(_) | Self::Manual { .. } => Self::High,
        }
    }

    pub fn from_wire(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "none" => Some(Self::None),
            "minimal" => Some(Self::Minimal),
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            "max" => Some(Self::Max),
            "xhigh" => Some(Self::XHigh),
            "ultra" => Some(Self::Ultra),
            _ => None,
        }
    }

    fn manual_value<'a>(
        &'a self,
        config: &ProviderConfig,
        requested_model: &str,
    ) -> Option<&'a str> {
        let Self::Manual {
            provider,
            endpoint_id,
            model,
            value,
        } = self
        else {
            return None;
        };
        let key = crate::provider_registry::canonical_provider_key(config.provider_type);
        (provider == &config.provider_type
            && model == requested_model
            && endpoint_id
                == &crate::model_catalog::resolve_or_derive_endpoint_id(
                    "text",
                    key,
                    config.base_url.as_deref(),
                ))
            .then_some(value)
    }

    pub fn from_provider_wire(
        provider: ProviderType,
        base_url: Option<&str>,
        value: &str,
    ) -> Option<Self> {
        if value == "persistent"
            && provider == ProviderType::OpenAi
            && provider_boundary::is_openai_public_endpoint(provider, base_url)
        {
            return Some(Self::Native(value.to_owned()));
        }
        let known = Self::from_wire(value);
        if provider.accepts_native_efforts() || provider.is_vercel_gateway(base_url) {
            if value.is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
                return None;
            }
            if !known
                .as_ref()
                .is_some_and(|effort| effort.to_string() == value)
            {
                return Some(Self::Native(value.to_owned()));
            }
        }
        known
    }

    pub(super) fn unavailable(&self, model: &str) -> CoreError {
        CoreError::InvalidInput(format!("The current model catalog does not advertise thinking level '{self}' for '{model}'. Refresh the model list or choose Default."))
    }
}

// ---------------------------------------------------------------------------
// Request / response types
// ---------------------------------------------------------------------------

/// Request sent to an LLM provider.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletionRequest {
    pub model: String,
    pub messages: Vec<Message>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<ToolDefinition>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop: Option<Vec<String>>,
    /// Anthropic extended thinking budget (token count).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_budget: Option<u32>,
    /// Explicit user intent for providers whose reasoning mode is controlled
    /// independently from effort or budget. `None` preserves the provider's
    /// documented default instead of inventing a cross-provider fallback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_tier: Option<crate::model_catalog::ServiceTier>,
    /// Provider-specific reasoning effort.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<ReasoningEffort>,
    /// Provider type hint — lets providers apply model-specific logic.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_type: Option<ProviderType>,
    /// Privacy-preserving provider routing key. It is transport metadata, not
    /// user-visible prompt content. OpenRouter uses a conversation key and
    /// OpenAI Persistent uses a turn key locally to authenticate clock replay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing_session_id: Option<String>,
    /// When true, hint to the provider that multiple tool_use blocks in one
    /// response are allowed. Default: true. Providers that natively support
    /// parallel function calling translate this into a wire-level flag
    /// (e.g. OpenAI `parallel_tool_calls`, Anthropic
    /// `tool_choice.disable_parallel_tool_use: false`).
    #[serde(default = "default_parallel_tool_calls")]
    pub parallel_tool_calls: bool,
}

pub(crate) const PERSISTENT_TURN_PREFIX: &str = "persistent-turn:";

impl CompletionRequest {
    fn is_astra_persistent(&self) -> bool {
        self.model == "gpt-6.3-astra"
            && self
                .reasoning_effort
                .as_ref()
                .is_some_and(ReasoningEffort::is_persistent)
    }

    pub(crate) fn bind_persistent_turn(&mut self, turn_id: Option<&str>) {
        if self.provider_type != Some(ProviderType::OpenAi) || !self.is_astra_persistent() {
            return;
        }
        if let Some(turn) = turn_id.filter(|id| !id.is_empty()) {
            let session = self.routing_session_id.as_deref().unwrap_or_default();
            let key = format!("{PERSISTENT_TURN_PREFIX}{session}:{turn}");
            self.routing_session_id = prompt_cache::privacy_preserving_routing_session_id(&key)
                .map(|id| format!("{PERSISTENT_TURN_PREFIX}{id}"));
        }
    }
}

fn default_parallel_tool_calls() -> bool {
    true
}

impl Default for CompletionRequest {
    fn default() -> Self {
        Self {
            model: String::new(),
            messages: Vec::new(),
            temperature: None,
            max_tokens: None,
            tools: None,
            stop: None,
            thinking_budget: None,
            reasoning_enabled: None,
            reasoning_effort: None,
            provider_type: None,
            service_tier: None,
            routing_session_id: None,
            parallel_tool_calls: true,
        }
    }
}

/// Definition of a tool the model may call.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    /// JSON Schema for the tool parameters.
    pub parameters: serde_json::Value,
}

/// Response from an LLM provider (non-streaming).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletionResponse {
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCallRequest>>,
    pub finish_reason: FinishReason,
    pub usage: Usage,
    /// Thinking / chain-of-thought text (if the model supports it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    /// Exact provider-native replay state for this assistant turn. This is an
    /// internal protocol sidecar and must never be rendered as visible text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_replay: Option<provider_turn::ProviderReplayPayload>,
}

/// Token usage statistics.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
    /// Tokens consumed by model thinking/reasoning (if supported).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_tokens: Option<u32>,
    /// Tokens attributed to function/tool declarations by the provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_prompt_tokens: Option<u32>,
    /// Provider-side prompt-cache tokens read for this request, when reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read_tokens: Option<u32>,
    /// Provider-side prompt-cache tokens missed for this request, when reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_miss_tokens: Option<u32>,
    /// Provider-side prompt-cache tokens written/created for this request, when reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_creation_tokens: Option<u32>,
    /// Scrubbed provider usage and routing fragment retained beside normalized
    /// counters. It must never contain prompt or completion content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_raw: Option<serde_json::Value>,
}

impl Usage {
    fn gemini_context_tokens(&self) -> Option<u32> {
        self.provider_raw
            .as_ref()?
            .get("geminiContextTokens")?
            .as_u64()?
            .try_into()
            .ok()
    }

    /// Generated tokens in addition to `context_input_tokens` for one sample.
    pub(crate) fn context_output_tokens(
        &self,
        api_style: reasoning_profile::ReasoningApiStyle,
    ) -> Option<u32> {
        if api_style == reasoning_profile::ReasoningApiStyle::GeminiGenerateContent {
            if self.gemini_context_tokens().is_some() {
                return Some(0); // The multi-hop occupancy already includes all output.
            }
            let output = self
                .completion_tokens
                .saturating_add(self.thinking_tokens.unwrap_or_default());
            return (output > 0).then_some(output);
        }
        (self.completion_tokens > 0).then_some(self.completion_tokens)
    }

    /// Current input occupancy, distinct from provider billing categories.
    /// Anthropic Messages reports uncached input, cache reads and cache writes
    /// separately; other adapters already include cached input in prompt_tokens.
    pub(crate) fn context_input_tokens(
        &self,
        api_style: reasoning_profile::ReasoningApiStyle,
    ) -> u32 {
        if api_style == reasoning_profile::ReasoningApiStyle::GeminiGenerateContent {
            if let Some(tokens) = self.gemini_context_tokens() {
                return tokens;
            }
        }
        if api_style == reasoning_profile::ReasoningApiStyle::AnthropicMessages {
            self.prompt_tokens
                .saturating_add(self.cache_read_tokens.unwrap_or_default())
                .saturating_add(self.cache_creation_tokens.unwrap_or_default())
        } else {
            self.prompt_tokens
        }
    }
}

/// Why the model stopped generating.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FinishReason {
    Stop,
    Length,
    ToolCalls,
    ContentFilter,
    /// Provider-owned server-tool turn must be resumed with provider-native
    /// assistant state (for example Anthropic `pause_turn`).
    ProviderPause,
    /// The provider exhausted the full model context rather than only the
    /// per-request output allowance.
    ContextLimit,
    /// The provider explicitly rejected or could not construct a tool call.
    MalformedToolCall,
    /// A response ended without the terminal/item lifecycle required by its
    /// declared wire dialect.
    ProtocolIncomplete,
    /// A raw terminal value unknown to this adapter. It is retained for
    /// diagnostics and must never be treated as a natural stop.
    Unknown(String),
    /// Legacy compatibility for persisted values that predate raw terminal
    /// preservation. New provider adapters should use `Unknown(raw)`.
    Other,
}

impl FinishReason {
    pub fn allows_completed_client_tools(&self) -> bool {
        matches!(self, Self::Stop | Self::ToolCalls)
    }

    pub fn raw_reason(&self) -> Option<&str> {
        match self {
            Self::Unknown(reason) => Some(reason.as_str()),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Streaming types
// ---------------------------------------------------------------------------

/// A single chunk from a streaming response.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamChunk {
    /// Incremental text content (may be empty when tool-call deltas arrive).
    pub delta: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_delta: Option<ToolCallDelta>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finish_reason: Option<FinishReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    /// Thinking text delta (streamed chain-of-thought).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_delta: Option<String>,
}

/// Lifecycle status for a tool that the provider executes inside its own
/// Responses request. These events are presentation and trace data only: the
/// agent must never dispatch them through Nexa's local tool registry.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProviderHostedToolStatus {
    Running,
    Completed,
    Failed,
}

/// Provider-owned Responses item family. Keep this separate from the remote
/// tool's display name (notably for named MCP calls) so presentation does not
/// depend on Nexa's local tool registry recognizing that name.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProviderHostedToolKind {
    WebSearch,
    FileSearch,
    CodeInterpreter,
    ComputerUse,
    ImageGeneration,
    Mcp,
    Shell,
}

/// Provider-neutral projection of a provider-executed Responses item.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderHostedToolEvent {
    pub call_id: String,
    pub tool_name: String,
    pub kind: ProviderHostedToolKind,
    pub provider_id: String,
    pub status: ProviderHostedToolStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arguments: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artifacts: Option<serde_json::Value>,
}

/// Terminal failure reported through the canonical provider-event stream.
///
/// Chunk-only wire protocols are normalized into provider events in one
/// direction. Provider-owned events, such as hosted tools, are never collapsed
/// back into chunks.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProviderStreamFailure {
    Provider { message: String },
    ProviderUnavailable { status: u16, message: String },
    RateLimited { retry_after_secs: u64 },
    ContextOverflow { prompt_tokens: u32, max_tokens: u32 },
    Internal { message: String },
}

impl ProviderStreamFailure {
    pub fn provider(message: impl Into<String>) -> Self {
        Self::Provider {
            message: message.into(),
        }
    }

    pub fn into_core_error(self) -> CoreError {
        match self {
            Self::Provider { message } => CoreError::Llm(message),
            Self::ProviderUnavailable { status, message } => {
                CoreError::ProviderUnavailable { status, message }
            }
            Self::RateLimited { retry_after_secs } => CoreError::RateLimited { retry_after_secs },
            Self::ContextOverflow {
                prompt_tokens,
                max_tokens,
            } => CoreError::ContextOverflow(prompt_tokens, max_tokens),
            Self::Internal { message } => CoreError::Internal(message),
        }
    }
}

impl From<CoreError> for ProviderStreamFailure {
    fn from(error: CoreError) -> Self {
        match error {
            CoreError::Llm(message) => Self::Provider { message },
            CoreError::ProviderUnavailable { status, message } => {
                Self::ProviderUnavailable { status, message }
            }
            CoreError::RateLimited { retry_after_secs } => Self::RateLimited { retry_after_secs },
            CoreError::ContextOverflow(prompt_tokens, max_tokens) => Self::ContextOverflow {
                prompt_tokens,
                max_tokens,
            },
            CoreError::Internal(message) => Self::Internal { message },
            error => Self::Internal {
                message: error.to_string(),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProviderRecoveryCategory {
    Network,
    Provider,
}

/// Canonical incremental event emitted by every LLM provider.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ProviderStreamEvent {
    Chunk {
        chunk: Box<StreamChunk>,
    },
    HostedTool {
        tool: Box<ProviderHostedToolEvent>,
    },
    /// Terminal provider-native replay state for the accepted sample. Unlike
    /// tool deltas, it authorizes no execution and is never user-visible.
    ReplayState {
        replay: Box<provider_turn::ProviderReplayPayload>,
    },
    RecoverableError {
        message: String,
        category: ProviderRecoveryCategory,
    },
    Cancelled {
        message: String,
    },
    TerminalError {
        failure: ProviderStreamFailure,
    },
}

/// Normalize a chunk-only provider wire stream into canonical provider events.
pub fn stream_chunks_to_provider_events<'a>(
    stream: BoxStream<'a, Result<StreamChunk, CoreError>>,
) -> BoxStream<'a, ProviderStreamEvent> {
    Box::pin(stream.map(provider_stream_event_from_chunk_result))
}

#[cfg(test)]
pub(crate) fn provider_events_from_chunk_stream<'a>(
    stream: BoxStream<'a, Result<StreamChunk, CoreError>>,
) -> Result<BoxStream<'a, ProviderStreamEvent>, CoreError> {
    Ok(stream_chunks_to_provider_events(stream))
}

fn provider_stream_event_from_chunk_result(
    item: Result<StreamChunk, CoreError>,
) -> ProviderStreamEvent {
    match item {
        Ok(chunk) => ProviderStreamEvent::Chunk {
            chunk: Box::new(chunk),
        },
        Err(error) => provider_stream_event_from_error(error),
    }
}

pub(crate) fn provider_stream_event_from_error(error: CoreError) -> ProviderStreamEvent {
    match error {
        CoreError::StreamIncomplete(message) => ProviderStreamEvent::RecoverableError {
            message,
            category: ProviderRecoveryCategory::Provider,
        },
        CoreError::TransientLlm(message) => ProviderStreamEvent::RecoverableError {
            message,
            category: ProviderRecoveryCategory::Network,
        },
        CoreError::Cancelled(message) => ProviderStreamEvent::Cancelled { message },
        error => ProviderStreamEvent::TerminalError {
            failure: error.into(),
        },
    }
}

/// Incremental tool call data received during streaming.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ToolCallArgumentsDeltaKind {
    #[default]
    Fragment,
    Snapshot,
}

/// Provider-neutral tool argument payload with runtime-local assembly semantics.
///
/// Most providers send opaque string fragments. Some OpenAI-compatible SSE
/// endpoints instead send a complete JSON object on every update; retaining
/// that distinction prevents two valid root snapshots from being concatenated.
/// The kind is runtime-local because provider replay persists only the final
/// verified tool request, while the text keeps the existing serialized wire.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct ToolCallArgumentsDelta {
    text: String,
    #[serde(skip)]
    kind: ToolCallArgumentsDeltaKind,
}

impl ToolCallArgumentsDelta {
    pub fn snapshot(text: String) -> Self {
        Self {
            text,
            kind: ToolCallArgumentsDeltaKind::Snapshot,
        }
    }

    pub fn is_snapshot(&self) -> bool {
        self.kind == ToolCallArgumentsDeltaKind::Snapshot
    }
}

impl std::ops::Deref for ToolCallArgumentsDelta {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        &self.text
    }
}

impl AsRef<str> for ToolCallArgumentsDelta {
    fn as_ref(&self) -> &str {
        &self.text
    }
}

impl From<String> for ToolCallArgumentsDelta {
    fn from(text: String) -> Self {
        Self {
            text,
            kind: ToolCallArgumentsDeltaKind::Fragment,
        }
    }
}

impl From<&str> for ToolCallArgumentsDelta {
    fn from(text: &str) -> Self {
        text.to_string().into()
    }
}

impl PartialEq<&str> for ToolCallArgumentsDelta {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallDelta {
    pub id: String,
    pub name: Option<String>,
    /// Opaque JSON fragment or a typed complete-object snapshot.
    pub arguments_delta: ToolCallArgumentsDelta,
    /// Optional tool-call index from providers that stream multiple calls.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thought_signature: Option<String>,
}

// ---------------------------------------------------------------------------
// Provider configuration
// ---------------------------------------------------------------------------

/// Configuration for connecting to an LLM provider.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderStreamingConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_idle_timeout_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect_timeout_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_max_retries: Option<u32>,
}

impl ProviderStreamingConfig {
    pub fn stream_idle_timeout_for_model(self, model: &str) -> std::time::Duration {
        // Argon's complex requests may legitimately be quiet for fifteen
        // minutes. An explicit user timeout remains authoritative, including
        // on compatible endpoints routing the same model family.
        let name = model.to_ascii_lowercase();
        if self.stream_idle_timeout_ms.is_none()
            && (name.contains("gemini-4") || name.contains("gemini-helium"))
        {
            std::time::Duration::from_secs(900)
        } else {
            self.stream_idle_timeout()
        }
    }
    pub fn stream_idle_timeout(self) -> std::time::Duration {
        std::time::Duration::from_millis(
            self.stream_idle_timeout_ms
                .unwrap_or(DEFAULT_STREAM_IDLE_TIMEOUT.as_millis() as u64)
                .max(1_000),
        )
    }

    pub fn connect_timeout(self) -> std::time::Duration {
        std::time::Duration::from_millis(
            self.connect_timeout_ms
                .unwrap_or(10_000)
                .clamp(1_000, 300_000),
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderConfig {
    pub provider_type: ProviderType,
    /// Base URL override (required for Custom / self-hosted).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// API key (not serialized to prevent accidental leaking).
    #[serde(skip_serializing)]
    pub api_key: Option<String>,
    /// Organisation / project header (OpenAI, Azure).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub org_id: Option<String>,
    /// HTTP request timeout in seconds. Non-streaming requests use it for the
    /// full request. Streaming requests use it only until response headers are
    /// received. Active streams use a separate idle timeout so healthy long
    /// outputs are not capped by total duration. 0 disables the startup timeout.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    #[serde(default)]
    pub streaming: ProviderStreamingConfig,
}

impl ProviderConfig {
    fn service_tier(
        &self,
        request: &CompletionRequest,
    ) -> Option<crate::model_catalog::ServiceTier> {
        request.service_tier.filter(|tier| {
            crate::provider_catalog::model_service_tiers(
                crate::provider_registry::canonical_provider_key(self.provider_type),
                self.base_url.as_deref(),
                &request.model,
            )
            .contains(tier)
        })
    }
}

pub(crate) fn configured_request_timeout(timeout_secs: u64) -> Option<std::time::Duration> {
    (timeout_secs > 0).then(|| std::time::Duration::from_secs(timeout_secs))
}

pub(crate) const DEFAULT_STREAM_IDLE_TIMEOUT: std::time::Duration =
    std::time::Duration::from_secs(300);

pub(crate) const TERMINAL_STREAM_TAIL_GRACE: std::time::Duration =
    std::time::Duration::from_secs(2);

pub(crate) fn with_request_timeout(
    builder: reqwest::RequestBuilder,
    timeout: Option<std::time::Duration>,
) -> reqwest::RequestBuilder {
    match timeout {
        Some(timeout) => builder.timeout(timeout),
        None => builder,
    }
}

/// Serialize a provider request exactly once and retain it in a cheaply
/// cloneable byte buffer for retries and request-size telemetry.
pub(crate) fn serialized_json_body<T: Serialize>(
    value: &T,
    context: &str,
) -> Result<Bytes, CoreError> {
    serde_json::to_vec(value)
        .map(Bytes::from)
        .map_err(|error| CoreError::Llm(format!("Failed to serialize {context}: {error}")))
}

pub(crate) async fn send_stream_start_request(
    builder: reqwest::RequestBuilder,
    timeout: Option<std::time::Duration>,
    context: &str,
) -> Result<reqwest::Response, CoreError> {
    send_until_headers(builder, timeout, context, CoreError::TransientLlm).await
}

// Connection failures occur before submission. Once the POST may have reached
// the provider, the adapter controls whether another submission is safe.
async fn send_until_headers(
    builder: reqwest::RequestBuilder,
    timeout: Option<std::time::Duration>,
    context: &str,
    uncertain_delivery: fn(String) -> CoreError,
) -> Result<reqwest::Response, CoreError> {
    crate::privacy::runtime::ensure_invocation_current()?;
    let send = builder.send();
    let result = match timeout {
        Some(timeout) => match tokio::time::timeout(timeout, send).await {
            Ok(result) => result,
            Err(_) => {
                return Err(uncertain_delivery(format!(
                    "{context} timed out after {}s before the stream started",
                    timeout.as_secs()
                )));
            }
        },
        None => send.await,
    };

    result.map_err(|e| {
        let message = format!("{context} failed: {}", transport::describe_http_error(&e));
        if e.is_connect() {
            CoreError::TransientLlm(message)
        } else if transport::is_retriable_http_error(&e) {
            uncertain_delivery(message)
        } else {
            CoreError::Llm(message)
        }
    })
}

pub(crate) async fn next_stream_item_with_idle_timeout<S, T, E>(
    stream: &mut S,
    idle_timeout: std::time::Duration,
    context: &str,
) -> Result<Option<Result<T, E>>, CoreError>
where
    S: Stream<Item = Result<T, E>> + Unpin,
{
    if idle_timeout.is_zero() {
        return Ok(stream.next().await);
    }

    match tokio::time::timeout(idle_timeout, stream.next()).await {
        Ok(item) => Ok(item),
        Err(_) => Err(CoreError::TransientLlm(format!(
            "{context} was idle for {}s",
            idle_timeout.as_secs()
        ))),
    }
}

/// Supported LLM provider backends.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProviderType {
    OpenAi,
    OpenRouter,
    GithubCopilotApi,
    Anthropic,
    Google,
    Vertex,
    Bedrock,
    DeepSeek,
    Ollama,
    LmStudio,
    Strata,
    AzureOpenAi,
    Zhipu,
    Moonshot,
    Qwen,
    AlibabaModelStudio,
    SiliconFlow,
    Doubao,
    Yi,
    Baichuan,
    Custom,
}

impl ProviderType {
    pub(crate) fn is_vercel_gateway(self, base_url: Option<&str>) -> bool {
        matches!(self, Self::OpenAi | Self::Custom)
            && base_url.is_some()
            && provider_boundary::endpoint_id(self, base_url) == "vercel-ai-gateway"
    }
    pub fn accepts_native_efforts(self) -> bool {
        self.is_local_runtime() || self == Self::Custom
    }

    pub(crate) fn accepts_explicit_off(self, model: &str) -> bool {
        self.accepts_native_efforts()
            || (self == Self::OpenRouter
                && crate::provider_catalog::model_capabilities_from_catalog(self, model)
                    .and_then(|cap| cap.reasoning)
                    .is_none_or(|reasoning| reasoning.mode.as_deref() != Some("always")))
    }

    pub fn is_local_runtime(self) -> bool {
        matches!(self, Self::Ollama | Self::LmStudio | Self::Strata)
    }
}

// ---------------------------------------------------------------------------
// Provider trait
// ---------------------------------------------------------------------------

/// Ownership of replay-history projection for one provider invocation.
///
/// Most concrete providers expose a stable route before invocation and let
/// the caller project history for that route. Route-selecting adapters must
/// instead receive the original history and project only after they choose a
/// concrete route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayHistoryProjection {
    Caller(reasoning_profile::ReasoningReplayPolicy),
    ProviderSelectedRoute,
}

/// Live facts about the selected route, before history or attachments are sent.
/// A model can advertise vision even when its context has not been allocated.
#[derive(Default)]
pub struct ModelPreflight {
    pub limits: Option<model_contract::ResolvedCatalogLimits>,
    pub native_images: Option<bool>,
    /// A loopback API can forward inference to a cloud model. This can
    /// tighten the endpoint's image policy, never mark a remote URL local.
    pub requires_remote_policy: bool,
}

impl ModelPreflight {
    fn from_catalog(
        catalog: &crate::provider_catalog::ProviderModelCatalogSnapshot,
        model: &str,
        include_limits: bool,
    ) -> Self {
        Self {
            native_images: catalog
                .descriptors
                .iter()
                .find(|row| row.id == model)
                .map(|row| row.capabilities.vision),
            limits: if include_limits {
                model_contract::ResolvedCatalogLimits::from_snapshot(catalog, model)
            } else {
                None
            },
            requires_remote_policy: false,
        }
    }
}

/// Trait implemented by each LLM backend.
#[async_trait]
pub trait LlmProvider: Send + Sync {
    /// Human-readable provider name (e.g. "OpenAI").
    fn name(&self) -> &str;

    /// Model for callers that omit a selection. External adapters retain the
    /// historical fallback unless they declare their own default.
    fn default_model(&self) -> Result<&str, CoreError> {
        Ok("gpt-4o-mini")
    }

    /// Optional provider-scoped retry budget for both stream startup and
    /// replay-safe disconnect recovery. `None` keeps the runtime defaults.
    fn stream_max_retries(&self) -> Option<u32> {
        None
    }

    /// Whether this adapter already owns request/startup deadlines, including
    /// an explicitly disabled timeout. The model loop must not impose a
    /// second, shorter deadline over configured endpoints or route sequences.
    fn manages_request_timeout(&self) -> bool {
        false
    }

    /// Resolved cache capability for this concrete provider endpoint. Agent
    /// diagnostics consume the same profile as the wire adapter.
    fn prompt_cache_profile(&self, model: &str) -> prompt_cache::PromptCacheProfile {
        prompt_cache::resolve_prompt_cache_profile(
            ProviderType::Custom,
            None,
            prompt_cache::PromptCacheApiStyle::Local,
            model,
        )
    }

    /// Static capabilities for a pinned route. Providers that may select
    /// among multiple endpoints must not advertise the primary's limits for
    /// all candidates. Resolution never performs network discovery.
    fn configured_model_contract(
        &self,
        _model: &str,
    ) -> Option<std::sync::Arc<model_contract::ResolvedModelContract>> {
        None
    }

    /// Exact-route document capability used before context trimming. Unknown
    /// adapters keep local extraction; image support never implies file support.
    fn supports_document_input(
        &self,
        _request: &CompletionRequest,
        _document: &document::DocumentInput,
    ) -> bool {
        false
    }

    /// Endpoint-scoped contract for replaying provider reasoning. The agent
    /// uses this before dispatching tool calls; callers never infer it from a
    /// model name alone.
    fn reasoning_replay_policy(&self, _model: &str) -> reasoning_profile::ReasoningReplayPolicy {
        reasoning_profile::ReasoningReplayPolicy::Unknown
    }

    /// Policy used to project history before a provider request is opened.
    /// Providers that select among heterogeneous routes may defer projection
    /// until the concrete route is known.
    fn reasoning_replay_history_policy(
        &self,
        model: &str,
    ) -> reasoning_profile::ReasoningReplayPolicy {
        self.reasoning_replay_policy(model)
    }

    /// Declare which side owns replay-history projection for this invocation.
    /// The typed contract avoids overloading `NotRequired` as an adapter
    /// sentinel: ordinary no-replay routes still need compatibility filtering.
    fn replay_history_projection(&self, request: &CompletionRequest) -> ReplayHistoryProjection {
        if request.reasoning_enabled == Some(false)
            || request.reasoning_effort == Some(ReasoningEffort::None)
        {
            ReplayHistoryProjection::Caller(reasoning_profile::ReasoningReplayPolicy::NotRequired)
        } else {
            ReplayHistoryProjection::Caller(self.reasoning_replay_history_policy(&request.model))
        }
    }

    /// Immutable identity of the concrete route that will receive this
    /// request. Fallback adapters delegate this to their selected route.
    fn route_snapshot(&self, request: &CompletionRequest) -> provider_turn::RouteSnapshot {
        provider_turn::RouteSnapshot::unknown(
            self.name(),
            &request.model,
            if request.reasoning_enabled == Some(false)
                || request.reasoning_effort == Some(ReasoningEffort::None)
            {
                reasoning_profile::ReasoningReplayPolicy::NotRequired
            } else {
                self.reasoning_replay_policy(&request.model)
            },
        )
    }

    /// List available models from this provider.
    async fn list_models(&self) -> Result<Vec<String>, CoreError>;

    /// Account-scoped capability discovery when model IDs alone are insufficient.
    async fn model_catalog_snapshot(
        &self,
    ) -> Result<Option<crate::provider_catalog::ProviderModelCatalogSnapshot>, CoreError> {
        Ok(None)
    }

    /// Local providers may inspect just this model instead of the whole catalog.
    async fn model_preflight(
        &self,
        model: &str,
        include_limits: bool,
    ) -> Result<ModelPreflight, CoreError> {
        let Some(catalog) = self.model_catalog_snapshot().await? else {
            return Ok(ModelPreflight::default());
        };
        Ok(ModelPreflight::from_catalog(
            &catalog,
            model,
            include_limits,
        ))
    }

    /// A negative declaration excludes schemas before prompt accounting.
    /// Concrete adapters also enforce this when a fallback switches models.
    fn permits_client_tools(&self, _model: &str) -> bool {
        true
    }

    /// Explicit catalog refresh for settings and mobile pickers. A successful
    /// connection probe can retain its selected model even if the list omits it.
    async fn discover_picker_catalog(
        &self,
        _verified_model: Option<&str>,
    ) -> Result<Option<crate::provider_catalog::ProviderModelCatalogSnapshot>, CoreError> {
        self.model_catalog_snapshot().await
    }

    /// Limits of the selected model on this route. Settings only inspect
    /// metadata. Starting a chat may load a cold local model to inspect its allocation.
    async fn model_limits(
        &self,
        model: &str,
        _load_if_needed: bool,
    ) -> Result<Option<model_contract::ResolvedCatalogLimits>, CoreError> {
        Ok(self.model_catalog_snapshot().await?.and_then(|snapshot| {
            model_contract::ResolvedCatalogLimits::from_snapshot(&snapshot, model)
        }))
    }

    /// An automatic binding can budget its already-authorized alternatives
    /// when the primary cannot safely accept history without an explicit window.
    async fn context_fallback(&self) -> Result<Option<fallback::ContextFallback>, CoreError> {
        Ok(None)
    }

    /// Send a completion request and return the full response.
    async fn complete(&self, request: &CompletionRequest) -> Result<CompletionResponse, CoreError>;

    /// Return the response with the concrete route that produced it. Adapters
    /// that can switch routes must override this instead of sampling shared
    /// routing state after the response has arrived.
    async fn complete_with_route(
        &self,
        request: &CompletionRequest,
    ) -> Result<(CompletionResponse, provider_turn::RouteSnapshot), CoreError> {
        let route = self.route_snapshot(request);
        let response = self.complete(request).await?;
        if self.route_snapshot(request) != route {
            return Err(CoreError::Conflict(
                "Completion route changed without response provenance".into(),
            ));
        }
        Ok((response, route))
    }

    /// Open the canonical provider-event stream for this request.
    async fn stream_events(
        &self,
        request: &CompletionRequest,
    ) -> Result<BoxStream<'_, ProviderStreamEvent>, CoreError>;

    /// Quick connectivity / auth check.
    async fn health_check(&self) -> Result<(), CoreError>;

    /// Optional privacy-safe runtime metadata for durable agent traces.
    async fn runtime_metadata(&self) -> Option<serde_json::Value> {
        None
    }
}

struct MessageValidatingProvider {
    inner: Box<dyn LlmProvider>,
    retirements: crate::provider_catalog::ModelRetirementPolicy,
    preset: Option<&'static crate::provider_catalog::ProviderPreset>,
    provider_type: ProviderType,
    base_url: Option<String>,
}

impl MessageValidatingProvider {
    fn new(
        inner: Box<dyn LlmProvider>,
        provider_type: ProviderType,
        base_url: Option<String>,
    ) -> Self {
        let catalog_provider = crate::provider_registry::canonical_provider_key(provider_type);
        let retirements = crate::provider_catalog::ModelRetirementPolicy::for_endpoint(
            catalog_provider,
            base_url.as_deref(),
        );
        Self {
            inner,
            retirements,
            preset: crate::provider_catalog::find_provider_preset(
                catalog_provider,
                base_url.as_deref(),
            ),
            provider_type,
            base_url,
        }
    }

    // A fallback changes the physical model and endpoint. Only the user's mode
    // and engine carry over from a hosted search marker on the primary route.
    fn search_projection<'a>(
        &self,
        request: &'a CompletionRequest,
    ) -> (
        Cow<'a, CompletionRequest>,
        Option<native_search::NativeSearchPlan>,
    ) {
        let tools = request.tools.as_deref().unwrap_or_default();
        let Some(mode) = native_search::marker_mode(tools) else {
            return (Cow::Borrowed(request), None);
        };
        let plan = native_search::NativeSearchPlan::for_preset(
            mode,
            self.preset,
            &request.model,
            native_search::marker_engine(tools),
        );
        (plan.project_marker(request, true), Some(plan))
    }

    fn checked_request<'a>(
        &self,
        request: &'a CompletionRequest,
    ) -> Result<Cow<'a, CompletionRequest>, CoreError> {
        self.validate(request)?;
        let (projected, plan) = self.search_projection(request);
        if let Some(plan) = plan {
            plan.validate()?;
        }
        Ok(projected)
    }

    fn validate(&self, request: &CompletionRequest) -> Result<(), CoreError> {
        if let Some(retired) = self.retirements.get(&request.model) {
            let replacement = retired
                .replacement_model_id
                .as_ref()
                .map(|id| format!(" Choose '{id}' or another available model."))
                .unwrap_or_else(|| " Choose another available model.".into());
            return Err(CoreError::InvalidInput(format!(
                "Model '{}' has been retired by this provider.{replacement}",
                retired.id
            )));
        }
        message_validation::validate_provider_request_with_context(
            &request.messages,
            self.inner.name(),
            &request.model,
            request.routing_session_id.as_deref(),
            None,
        )
    }
}

#[async_trait]
impl LlmProvider for MessageValidatingProvider {
    fn default_model(&self) -> Result<&str, CoreError> {
        let missing =
            || CoreError::InvalidInput(format!("Select a model for the {} endpoint.", self.name()));
        let endpoint = format!("text:{}", self.preset.ok_or_else(missing)?.id);
        let catalog = crate::model_catalog::builtin_catalog()
            .map_err(|error| CoreError::Llm(error.clone()))?;
        crate::model_catalog::select_implicit_default(
            catalog
                .models
                .iter()
                .filter(|model| model.endpoint_ids.contains(&endpoint)),
        )
        .map(|model| model.id.as_str())
        .ok_or_else(missing)
    }

    fn manages_request_timeout(&self) -> bool {
        self.inner.manages_request_timeout()
    }

    fn name(&self) -> &str {
        self.inner.name()
    }

    fn stream_max_retries(&self) -> Option<u32> {
        self.inner.stream_max_retries()
    }

    fn prompt_cache_profile(&self, model: &str) -> prompt_cache::PromptCacheProfile {
        self.inner.prompt_cache_profile(model)
    }

    fn configured_model_contract(
        &self,
        model: &str,
    ) -> Option<std::sync::Arc<model_contract::ResolvedModelContract>> {
        Some(model_contract::resolve_configured_model_contract(
            self.provider_type,
            self.base_url.as_deref(),
            model,
        ))
    }

    fn supports_document_input(
        &self,
        request: &CompletionRequest,
        document: &document::DocumentInput,
    ) -> bool {
        self.inner
            .supports_document_input(&self.search_projection(request).0, document)
    }

    fn reasoning_replay_policy(&self, model: &str) -> reasoning_profile::ReasoningReplayPolicy {
        self.inner.reasoning_replay_policy(model)
    }

    fn reasoning_replay_history_policy(
        &self,
        model: &str,
    ) -> reasoning_profile::ReasoningReplayPolicy {
        self.inner.reasoning_replay_history_policy(model)
    }

    fn replay_history_projection(&self, request: &CompletionRequest) -> ReplayHistoryProjection {
        self.inner
            .replay_history_projection(&self.search_projection(request).0)
    }

    fn route_snapshot(&self, request: &CompletionRequest) -> provider_turn::RouteSnapshot {
        self.inner
            .route_snapshot(&self.search_projection(request).0)
    }

    async fn list_models(&self) -> Result<Vec<String>, CoreError> {
        let mut models = self.inner.list_models().await?;
        models.retain(|model| {
            self.retirements.get(model).is_none()
                && !crate::provider_catalog::is_dedicated_model_id(model)
        });
        Ok(models)
    }

    async fn model_catalog_snapshot(
        &self,
    ) -> Result<Option<crate::provider_catalog::ProviderModelCatalogSnapshot>, CoreError> {
        self.inner.model_catalog_snapshot().await
    }

    async fn model_preflight(
        &self,
        model: &str,
        include_limits: bool,
    ) -> Result<ModelPreflight, CoreError> {
        self.inner.model_preflight(model, include_limits).await
    }

    fn permits_client_tools(&self, model: &str) -> bool {
        self.inner.permits_client_tools(model)
    }

    async fn model_limits(
        &self,
        model: &str,
        load_if_needed: bool,
    ) -> Result<Option<model_contract::ResolvedCatalogLimits>, CoreError> {
        self.inner.model_limits(model, load_if_needed).await
    }

    async fn context_fallback(&self) -> Result<Option<fallback::ContextFallback>, CoreError> {
        self.inner.context_fallback().await
    }

    async fn discover_picker_catalog(
        &self,
        verified_model: Option<&str>,
    ) -> Result<Option<crate::provider_catalog::ProviderModelCatalogSnapshot>, CoreError> {
        self.inner.discover_picker_catalog(verified_model).await
    }

    async fn complete(&self, request: &CompletionRequest) -> Result<CompletionResponse, CoreError> {
        let projected = self.checked_request(request)?;
        crate::privacy::disclosure::review_request(self.name(), &projected).await?;
        self.inner.complete(&projected).await
    }

    async fn complete_with_route(
        &self,
        request: &CompletionRequest,
    ) -> Result<(CompletionResponse, provider_turn::RouteSnapshot), CoreError> {
        let projected = self.checked_request(request)?;
        crate::privacy::disclosure::review_request(self.name(), &projected).await?;
        self.inner.complete_with_route(&projected).await
    }

    async fn stream_events(
        &self,
        request: &CompletionRequest,
    ) -> Result<BoxStream<'_, ProviderStreamEvent>, CoreError> {
        let projected = self.checked_request(request)?;
        crate::privacy::disclosure::review_request(self.name(), &projected).await?;
        self.inner.stream_events(&projected).await
    }

    async fn health_check(&self) -> Result<(), CoreError> {
        self.inner.health_check().await
    }

    async fn runtime_metadata(&self) -> Option<serde_json::Value> {
        self.inner.runtime_metadata().await
    }
}

fn normalize_base_url(base_url: Option<String>) -> Option<String> {
    base_url.and_then(|url| {
        let trimmed = url.trim().trim_end_matches('/').to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    })
}

// ---------------------------------------------------------------------------
// Factory
// ---------------------------------------------------------------------------

fn provider_adapter_for_config(config: &ProviderConfig) -> ProviderAdapterKind {
    if vertex::is_anthropic(config)
        || provider_boundary::is_deepseek_anthropic_endpoint(
            config.provider_type,
            config.base_url.as_deref(),
        )
    {
        ProviderAdapterKind::Anthropic
    } else {
        provider_adapter_for_type(config.provider_type)
    }
}

/// Create a provider instance from configuration.
pub fn create_provider(mut config: ProviderConfig) -> Result<Box<dyn LlmProvider>, CoreError> {
    config.base_url = normalize_base_url(config.base_url);
    config.provider_type = crate::provider_registry::provider_type_for_parts(
        crate::provider_registry::canonical_provider_key(config.provider_type),
        config.base_url.as_deref(),
    );
    let catalog_provider = config.provider_type;
    let catalog_base_url = config.base_url.clone();

    let adapter = provider_adapter_for_config(&config);
    let provider: Box<dyn LlmProvider> = match adapter {
        ProviderAdapterKind::OpenAiCompatible => Box::new(openai::OpenAiProvider::new(config)?),
        ProviderAdapterKind::Anthropic => Box::new(anthropic::AnthropicProvider::new(config)?),
        ProviderAdapterKind::Google => Box::new(google::GeminiProvider::new(config)?),
        ProviderAdapterKind::Bedrock => Box::new(bedrock::BedrockProvider::new(config)?),
        ProviderAdapterKind::Ollama => Box::new(ollama::OllamaProvider::new(config)?),
        ProviderAdapterKind::Copilot => Box::new(copilot::CopilotProvider::new(config)?),
    };
    Ok(Box::new(MessageValidatingProvider::new(
        provider,
        catalog_provider,
        catalog_base_url,
    )))
}

/// Whether the adapter must obtain the complete response before it can expose
/// a synthetic stream. Streaming-only deadlines must not wrap this mode.
pub fn provider_uses_non_streaming_fallback(provider_type: ProviderType, model: &str) -> bool {
    matches!(
        provider_adapter_for_type(provider_type),
        ProviderAdapterKind::OpenAiCompatible
    ) && openai::requires_non_streaming_fallback(model)
}

pub(crate) fn endpoint_uses_non_streaming_fallback(
    provider_type: ProviderType,
    base_url: Option<&str>,
    model: &str,
) -> bool {
    provider_uses_non_streaming_fallback(provider_type, model)
        || (provider_type == ProviderType::OpenAi
            && openai::is_o3_pro(model)
            && provider_boundary::is_openai_public_endpoint(provider_type, base_url))
}

/// Determines whether a model is expected to support vision/image inputs.
/// Defaults to `true` for most modern models; only returns `false` for models
/// known to lack vision support (text-only, embedding-only, older generations).
pub fn model_supports_vision(provider_type: &ProviderType, model: &str) -> bool {
    if let Some(supports_vision) = model_supports_vision_from_catalog(*provider_type, model) {
        return supports_vision;
    }

    let m = model.to_lowercase();
    match provider_type {
        ProviderType::OpenAi | ProviderType::AzureOpenAi => {
            // Deny: older text-only models
            !(m.contains("gpt-3.5") || m.contains("text-davinci") || m.contains("text-embedding"))
        }
        ProviderType::OpenRouter => {
            // OpenRouter serves a mixed catalog; prefer the shared catalog when
            // known, otherwise allow modern multimodal families by default.
            !(m.contains("text-embedding") || m.contains("embedding"))
        }
        ProviderType::Anthropic => {
            // Deny: pre-Claude-3 models
            !(m.contains("claude-2") || m.contains("claude-instant"))
        }
        ProviderType::Google | ProviderType::Vertex => true,
        // Bedrock discovery filters output modality, not image input. Only
        // the verified catalog above may enable vision for this mixed fleet.
        ProviderType::Bedrock | ProviderType::GithubCopilotApi => false,
        ProviderType::DeepSeek => false,
        ProviderType::Zhipu => {
            // Most models support vision; deny embedding/cogview
            !(m.contains("embedding") || m.contains("cogview"))
        }
        ProviderType::Qwen => {
            // Most models support vision; deny embedding/text-only
            !(m.contains("embedding") || m.contains("text"))
        }
        ProviderType::AlibabaModelStudio => {
            m.contains("vl") || m.contains("vision") || m.starts_with("kimi-k2.6")
        }
        ProviderType::Moonshot => {
            // Deny old moonshot-v1-* text-only models
            !m.starts_with("moonshot-v1")
        }
        ProviderType::Doubao => {
            // Most models support vision; deny embedding
            !m.contains("embedding")
        }
        ProviderType::Yi => {
            // Most models support vision; deny embedding/text-only
            !(m.contains("embedding") || m.contains("text"))
        }
        ProviderType::Baichuan => {
            // Most models support vision; deny embedding/text-only
            !(m.contains("embedding") || m.contains("text"))
        }
        ProviderType::SiliconFlow => {
            m.contains("vl") || m.contains("vision") || m.contains("glm-4.5v")
        }
        ProviderType::Ollama | ProviderType::LmStudio | ProviderType::Strata => {
            // Local models: allow if name hints at vision capability
            m.contains("vision")
                || m.contains("llava")
                || m.contains("bakllava")
                || m.contains("moondream")
                || m.contains("cogvlm")
                || m.contains("minicpm")
                || m.contains("-vl")
                || m.contains("internvl")
        }
        ProviderType::Custom => {
            // Custom/OpenRouter: default to true unless clearly text-only
            !(m.contains("gpt-3.5") || m.contains("text-davinci") || m.contains("text-embedding"))
        }
    }
}

/// Strict image-input eligibility for privacy-sensitive routing. Unknown
/// models are deliberately ineligible: heuristics may improve legacy UX, but
/// they must never authorize sending raw image bytes to an undeclared model.
pub fn model_declares_vision_support(provider_type: &ProviderType, model: &str) -> bool {
    model_supports_vision_from_catalog(*provider_type, model).unwrap_or(false)
}

#[cfg(test)]
mod test_http {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

    // These loopback fixtures use either an empty request or a known length.
    // Drain all of it before sending a reply or simulating a disconnect.
    pub(super) async fn read_body(socket: &mut tokio::net::TcpStream) -> std::io::Result<Vec<u8>> {
        let mut reader = BufReader::new(socket);
        let mut line = String::new();
        let mut length = 0u64;
        loop {
            line.clear();
            if reader.read_line(&mut line).await? == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            if line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().map_err(std::io::Error::other)?;
                }
            }
        }
        let mut body = Vec::new();
        if reader.take(length).read_to_end(&mut body).await? as u64 != length {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        Ok(body)
    }

    pub(super) async fn read_json_request(
        socket: &mut tokio::net::TcpStream,
    ) -> std::io::Result<serde_json::Value> {
        serde_json::from_slice(&read_body(socket).await?).map_err(std::io::Error::other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::{stream, StreamExt};

    #[test]
    fn context_output_counts_reasoning_once_across_wire_protocols() {
        use reasoning_profile::ReasoningApiStyle::{GeminiGenerateContent, OpenAiChatCompletions};
        let mut usage = Usage {
            prompt_tokens: 10,
            completion_tokens: 8,
            thinking_tokens: Some(5),
            ..Default::default()
        };
        assert_eq!(usage.context_output_tokens(OpenAiChatCompletions), Some(8));
        assert_eq!(usage.context_output_tokens(GeminiGenerateContent), Some(13));
        usage.provider_raw = Some(serde_json::json!({ "geminiContextTokens": 23 }));
        assert_eq!(usage.context_input_tokens(GeminiGenerateContent), 23);
        assert_eq!(usage.context_output_tokens(GeminiGenerateContent), Some(0));
    }

    #[test]
    fn unspecified_models_follow_the_native_endpoint_and_keep_explicit_choices() {
        for (url, expected) in [
            ("https://api.openai.com/v1", Some("gpt-6.2-sol")),
            ("https://private.example/v1", None),
        ] {
            let provider = create_provider(ProviderConfig {
                provider_type: ProviderType::OpenAi,
                base_url: Some(url.into()),
                api_key: Some("fixture".into()),
                org_id: None,
                timeout_secs: None,
                streaming: Default::default(),
            })
            .unwrap();
            let mut config = crate::agent::AgentConfig::default();
            assert_eq!(config.effective_model(provider.as_ref()).ok(), expected);
            config.model = Some("existing-model".into());
            assert_eq!(
                config.effective_model(provider.as_ref()).unwrap(),
                "existing-model"
            );
        }
    }

    #[test]
    fn configured_http_deadlines_survive_the_message_validation_adapter() {
        for provider_type in [
            ProviderType::OpenAi,
            ProviderType::Anthropic,
            ProviderType::Google,
            ProviderType::Ollama,
            ProviderType::Custom,
        ] {
            for timeout_secs in [0, 1200] {
                let provider = create_provider(ProviderConfig {
                    provider_type,
                    base_url: Some("http://127.0.0.1:12345".into()),
                    api_key: Some("fixture".into()),
                    org_id: None,
                    timeout_secs: Some(timeout_secs),
                    streaming: Default::default(),
                })
                .unwrap();
                assert!(
                    provider.manages_request_timeout(),
                    "{provider_type:?}/{timeout_secs}"
                );
            }
        }
    }

    #[tokio::test]
    async fn native_completion_transport_failures_stay_recoverable_but_invalid_json_does_not() {
        use tokio::io::AsyncWriteExt;
        for provider_type in [
            ProviderType::OpenAi,
            ProviderType::Anthropic,
            ProviderType::Google,
            ProviderType::Ollama,
        ] {
            for failure in ["headers", "body", "timeout", "json"] {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let address = listener.local_addr().unwrap();
                let server = tokio::spawn(async move {
                    let (mut socket, _) = listener.accept().await.unwrap();
                    test_http::read_body(&mut socket).await.unwrap();
                    match failure {
                        "headers" => {}
                        "timeout" => std::future::pending::<()>().await,
                        "body" => socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 999\r\nConnection: close\r\n\r\n{\"id\":\"fixture\"}").await.unwrap(),
                        "json" => socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 1\r\nConnection: close\r\n\r\n{").await.unwrap(),
                        _ => unreachable!(),
                    }
                });
                let provider = create_provider(ProviderConfig {
                    provider_type,
                    base_url: Some(format!("http://{address}")),
                    api_key: Some("fixture".into()),
                    org_id: None,
                    timeout_secs: Some(1),
                    streaming: Default::default(),
                })
                .unwrap();
                let request = CompletionRequest {
                    model: "fixture-model".into(),
                    provider_type: Some(provider_type),
                    messages: vec![Message::text(Role::User, "Reply briefly")],
                    ..Default::default()
                };
                let error = tokio::time::timeout(
                    std::time::Duration::from_secs(5),
                    provider.complete(&request),
                )
                .await
                .unwrap()
                .unwrap_err();
                server.abort();
                if failure == "json" {
                    assert!(
                        matches!(error, CoreError::Llm(_)),
                        "{provider_type:?}/{failure}: {error}"
                    );
                } else {
                    assert!(
                        matches!(error, CoreError::TransientLlm(_)),
                        "{provider_type:?}/{failure}: {error}"
                    );
                }
            }
        }
    }

    struct NoRetiredRequests;

    #[tokio::test]
    async fn hosted_search_uses_the_physical_fallback_endpoint_and_model() {
        use native_search::{
            marker_dialect, NativeSearchDialect, NativeSearchPlan, SearchExecutionMode,
        };
        let private = MessageValidatingProvider::new(
            Box::new(NoRetiredRequests),
            ProviderType::OpenAi,
            Some("https://proxy.example/v1".into()),
        );
        let google =
            MessageValidatingProvider::new(Box::new(NoRetiredRequests), ProviderType::Google, None);
        for mode in [
            SearchExecutionMode::Auto,
            SearchExecutionMode::Hybrid,
            SearchExecutionMode::ProviderNative,
        ] {
            let marker =
                NativeSearchPlan::resolve(mode, ProviderType::DeepSeek, None, "deepseek-flash")
                    .marker()
                    .unwrap();
            let mut request = CompletionRequest {
                model: "models/gemini-3.8-flash".into(),
                messages: vec![Message::text(Role::User, "Look up the current release.")],
                tools: Some(vec![
                    ToolDefinition {
                        name: "web_search".into(),
                        description: "Search".into(),
                        parameters: serde_json::json!({"type":"object"}),
                    },
                    marker,
                ]),
                ..Default::default()
            };
            let projected = google.checked_request(&request).unwrap();
            assert_eq!(
                marker_dialect(projected.tools.as_deref().unwrap()),
                Some(NativeSearchDialect::GeminiGoogleSearch)
            );
            for (physical, model) in [(&private, "deepseek-flash"), (&google, "private-model")] {
                request.model = model.into();
                if mode == SearchExecutionMode::ProviderNative {
                    assert!(matches!(
                        physical.complete(&request).await,
                        Err(CoreError::Llm(_))
                    ));
                    assert!(matches!(
                        physical.stream_events(&request).await,
                        Err(CoreError::Llm(_))
                    ));
                } else {
                    let projected = physical.checked_request(&request).unwrap();
                    let tools = projected.tools.as_deref().unwrap();
                    assert_eq!(tools.len(), 1);
                    assert_eq!(tools[0].name, "web_search");
                }
            }
        }
    }
    #[async_trait]
    impl LlmProvider for NoRetiredRequests {
        fn name(&self) -> &str {
            "test"
        }
        async fn list_models(&self) -> Result<Vec<String>, CoreError> {
            Ok(vec![
                "kimi-k2.5".into(),
                "kimi-k3".into(),
                "account-custom".into(),
            ])
        }
        async fn complete(&self, _: &CompletionRequest) -> Result<CompletionResponse, CoreError> {
            panic!("retired request reached transport")
        }
        async fn stream_events(
            &self,
            _: &CompletionRequest,
        ) -> Result<BoxStream<'_, ProviderStreamEvent>, CoreError> {
            panic!("retired stream reached transport")
        }
        async fn health_check(&self) -> Result<(), CoreError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn retired_models_are_rejected_before_both_transport_paths_and_discovery() {
        for (kind, url, model) in [
            (
                ProviderType::Yi,
                "https://api.lingyiwanwu.com/v1",
                "yi-large",
            ),
            (
                ProviderType::Yi,
                "https://api.lingyiwanwu.com/v1",
                "yi-medium",
            ),
            (
                ProviderType::Yi,
                "https://api.lingyiwanwu.com/v1",
                "yi-spark",
            ),
            (
                ProviderType::Yi,
                "https://api.lingyiwanwu.com/v1",
                "yi-large-turbo",
            ),
            (
                ProviderType::Doubao,
                "https://ark.cn-beijing.volces.com/api/v3",
                "doubao-seed-code-preview-251028",
            ),
            (
                ProviderType::Doubao,
                "https://ark.cn-beijing.volces.com/api/v3",
                "doubao-seed-1-6-251015",
            ),
            (
                ProviderType::Doubao,
                "https://ark.cn-beijing.volces.com/api/v3",
                "doubao-seed-1-6-flash-250828",
            ),
            (
                ProviderType::Moonshot,
                "https://api.moonshot.ai/v1",
                " KIMI-K2.5 ",
            ),
            (
                ProviderType::Moonshot,
                "https://api.moonshot.cn/v1",
                "moonshot-v1-auto",
            ),
            (
                ProviderType::Anthropic,
                "https://api.anthropic.com/v1",
                "claude-opus-4-1",
            ),
            (
                ProviderType::Google,
                "https://generativelanguage.googleapis.com/v1beta",
                "models/gemini-2.0-flash-001",
            ),
            (
                ProviderType::OpenAi,
                "https://api.openai.com/v1",
                "gpt-5.1-codex",
            ),
            (ProviderType::OpenAi, "https://api.openai.com/v1", "o4-mini"),
            (
                ProviderType::OpenAi,
                "https://api.openai.com/v1",
                "gpt-4.1-nano-2025-04-14",
            ),
            (
                ProviderType::OpenAi,
                "https://api.mistral.ai/v1",
                "devstral-2512",
            ),
            (ProviderType::OpenAi, "https://api.x.ai/v1", "grok-3"),
            (
                ProviderType::OpenAi,
                "https://api.grok.com/v1",
                "grok-build-0.1",
            ),
            (
                ProviderType::SiliconFlow,
                "https://api.siliconflow.cn/v1",
                "Qwen/Qwen3.5-397B-A17B",
            ),
        ] {
            let provider =
                MessageValidatingProvider::new(Box::new(NoRetiredRequests), kind, Some(url.into()));
            let request = CompletionRequest {
                model: model.into(),
                messages: vec![Message::text(Role::User, "hello")],
                ..Default::default()
            };
            assert!(
                matches!(provider.complete(&request).await, Err(CoreError::InvalidInput(message)) if message.contains("retired")),
                "{url}/{model}"
            );
            assert!(
                matches!(provider.stream_events(&request).await, Err(CoreError::InvalidInput(message)) if message.contains("retired")),
                "{url}/{model}"
            );
        }
        let provider = MessageValidatingProvider::new(
            Box::new(NoRetiredRequests),
            ProviderType::Moonshot,
            None,
        );
        assert_eq!(
            provider.list_models().await.unwrap(),
            vec!["kimi-k3", "account-custom"]
        );
    }

    #[test]
    fn retirement_policy_preserves_other_hosts_router_variants_and_available_legacy_models() {
        for (kind, url, model) in [
            (
                ProviderType::Moonshot,
                "https://private.example/v1",
                "kimi-k2.5",
            ),
            (
                ProviderType::Moonshot,
                "https://api.moonshot.ai:8443/v1",
                "kimi-k2.5",
            ),
            (
                ProviderType::Moonshot,
                "https://api.moonshot.ai/tenant/v1",
                "kimi-k2.5",
            ),
            (
                ProviderType::OpenRouter,
                "https://openrouter.ai/api/v1",
                "moonshotai/kimi-k2.5:free",
            ),
            (
                ProviderType::AlibabaModelStudio,
                "https://dashscope.aliyuncs.com/compatible-mode/v1",
                "kimi-k2.5",
            ),
            (
                ProviderType::Google,
                "https://generativelanguage.googleapis.com/v1beta",
                "gemini-2.5-pro",
            ),
            (ProviderType::OpenAi, "https://api.openai.com/v1", "gpt-4.1"),
            (
                ProviderType::DeepSeek,
                "https://api.deepseek.com/v1",
                "deepseek-v4-pro",
            ),
            (
                ProviderType::OpenAi,
                "https://api.minimax.io/v1",
                "MiniMax-M2.5",
            ),
            (
                ProviderType::DeepSeek,
                "https://api.deepseek.com/v1",
                "deepseek-v4-flash",
            ),
            (
                ProviderType::DeepSeek,
                "https://api.deepseek.com/v1",
                "deepseek-v4-flash-vision-exp",
            ),
        ] {
            let provider =
                MessageValidatingProvider::new(Box::new(NoRetiredRequests), kind, Some(url.into()));
            let request = CompletionRequest {
                model: model.into(),
                messages: vec![Message::text(Role::User, "hello")],
                ..Default::default()
            };
            assert!(provider.validate(&request).is_ok(), "{url}/{model}");
        }
    }

    fn text_chunk(delta: &str) -> StreamChunk {
        StreamChunk {
            delta: delta.to_string(),
            tool_call_delta: None,
            finish_reason: None,
            usage: None,
            thinking_delta: None,
        }
    }

    #[test]
    fn vision_support_prefers_provider_catalog_then_fallback() {
        assert!(!model_supports_vision(
            &ProviderType::Bedrock,
            "amazon.titan-text-express-v1"
        ));
        assert!(!model_supports_vision(
            &ProviderType::Bedrock,
            "private-text-profile"
        ));
        assert!(model_supports_vision(
            &ProviderType::Bedrock,
            "global.anthropic.claude-opus-5-5"
        ));
        assert!(model_supports_vision(&ProviderType::OpenAi, "gpt-5.5"));
        assert!(model_supports_vision(
            &ProviderType::OpenAi,
            "muse-spark-1.3"
        ));
        assert!(model_supports_vision(
            &ProviderType::Google,
            "gemini-3.8-flash"
        ));
        assert!(!model_supports_vision(
            &ProviderType::DeepSeek,
            "deepseek-v4-pro"
        ));
        assert!(model_supports_vision(&ProviderType::Qwen, "qwen3-vl-plus"));
        assert!(model_supports_vision(&ProviderType::Qwen, "qwen3.6-plus"));
        assert!(!model_supports_vision(
            &ProviderType::AlibabaModelStudio,
            "deepseek-v4-pro"
        ));
        assert!(model_supports_vision(
            &ProviderType::AlibabaModelStudio,
            "kimi-k2.6"
        ));
        assert!(model_supports_vision(
            &ProviderType::SiliconFlow,
            "zai-org/GLM-4.5V"
        ));
        assert!(model_supports_vision(
            &ProviderType::LmStudio,
            "local-vision-model"
        ));
    }

    #[test]
    fn strict_vision_eligibility_fails_closed_for_unknown_models() {
        assert!(!model_declares_vision_support(
            &ProviderType::OpenAi,
            "unknown-private-text-model"
        ));
        assert!(model_declares_vision_support(
            &ProviderType::OpenAi,
            "gpt-5.5"
        ));
    }

    #[test]
    fn serialized_request_bytes_are_reused_without_copying_the_payload() {
        let body = serde_json::json!({"model": "gpt-test", "messages": ["hello"]});
        let bytes = serialized_json_body(&body, "test request").expect("serialize request");
        let retry = bytes.clone();

        assert_eq!(bytes, serde_json::to_vec(&body).unwrap());
        assert_eq!(bytes.as_ptr(), retry.as_ptr());
    }

    #[test]
    fn openai_compatible_completion_only_models_report_non_streaming_fallback() {
        assert!(provider_uses_non_streaming_fallback(
            ProviderType::OpenAi,
            "gpt-5.5-pro"
        ));
        assert!(provider_uses_non_streaming_fallback(
            ProviderType::OpenRouter,
            "gpt-5.5-pro-preview"
        ));
        for model in [
            "mistralai/mistral-large-4",
            "moonshotai/kimi-k3",
            "x-ai/grok-4.6",
        ] {
            assert!(!provider_uses_non_streaming_fallback(
                ProviderType::OpenRouter,
                model
            ));
        }
        assert!(!provider_uses_non_streaming_fallback(
            ProviderType::OpenAi,
            "gpt-5.5"
        ));
        assert!(!provider_uses_non_streaming_fallback(
            ProviderType::Anthropic,
            "gpt-5.5-pro"
        ));
    }

    #[test]
    fn deepseek_anthropic_route_selects_the_block_adapter_only_at_exact_endpoint() {
        let config = ProviderConfig {
            provider_type: ProviderType::DeepSeek,
            api_key: Some("test".to_string()),
            base_url: Some("https://api.deepseek.com/anthropic".to_string()),
            org_id: None,
            timeout_secs: None,
            streaming: Default::default(),
        };
        assert_eq!(
            provider_adapter_for_config(&config),
            ProviderAdapterKind::Anthropic
        );
        assert_eq!(
            provider_adapter_for_config(&ProviderConfig {
                base_url: Some("https://proxy.example.com/anthropic".to_string()),
                ..config
            }),
            ProviderAdapterKind::OpenAiCompatible
        );
    }

    #[test]
    fn provider_streaming_defaults_keep_deepseek_idle_at_five_minutes() {
        let config = ProviderStreamingConfig::default();
        assert_eq!(
            config.stream_idle_timeout(),
            std::time::Duration::from_secs(300)
        );
        assert_eq!(config.connect_timeout(), std::time::Duration::from_secs(10));

        let overridden = ProviderStreamingConfig {
            stream_idle_timeout_ms: Some(7_200_000),
            connect_timeout_ms: Some(25_000),
            stream_max_retries: Some(3),
        };
        assert_eq!(
            overridden.stream_idle_timeout(),
            std::time::Duration::from_secs(7_200)
        );
        assert_eq!(
            overridden.connect_timeout(),
            std::time::Duration::from_secs(25)
        );
    }

    #[tokio::test]
    async fn next_stream_item_with_idle_timeout_reports_recoverable_idle_stream() {
        let mut stream = futures::stream::pending::<Result<&'static str, ()>>();

        let result = next_stream_item_with_idle_timeout(
            &mut stream,
            std::time::Duration::from_millis(10),
            "test stream",
        )
        .await;

        assert!(matches!(
            result,
            Err(CoreError::TransientLlm(message))
                if message.contains("test stream") && message.contains("idle")
        ));
    }

    #[test]
    fn argon_silence_budget_preserves_explicit_provider_overrides() {
        let default = ProviderStreamingConfig::default();
        assert_eq!(
            default.stream_idle_timeout_for_model("google/gemini-4-argon"),
            std::time::Duration::from_secs(900)
        );
        assert_eq!(
            default.stream_idle_timeout_for_model("deepseek-v4-pro"),
            std::time::Duration::from_secs(300)
        );
        let explicit = ProviderStreamingConfig {
            stream_idle_timeout_ms: Some(60_000),
            ..Default::default()
        };
        assert_eq!(
            explicit.stream_idle_timeout_for_model("gemini-4-argon"),
            std::time::Duration::from_secs(60)
        );
    }

    #[tokio::test]
    async fn response_header_disconnects_are_retried_by_every_native_adapter() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            test_http::read_body(&mut socket).await.unwrap();
        });
        let error = send_stream_start_request(
            reqwest::Client::builder()
                .no_proxy()
                .build()
                .unwrap()
                .post(format!("http://{address}")),
            Some(std::time::Duration::from_secs(2)),
            "fixture",
        )
        .await
        .unwrap_err();
        server.await.unwrap();
        assert!(matches!(error, CoreError::TransientLlm(_)));
    }

    #[tokio::test]
    async fn stream_chunk_adapter_classifies_stream_incomplete_as_recoverable() {
        let source = Box::pin(stream::iter(vec![
            Ok(text_chunk("hello")),
            Err(CoreError::StreamIncomplete("connection closed".to_string())),
        ]));

        let events = stream_chunks_to_provider_events(source)
            .collect::<Vec<_>>()
            .await;

        assert!(matches!(
            &events[0],
            ProviderStreamEvent::Chunk { chunk } if chunk.delta == "hello"
        ));
        assert!(matches!(
            &events[1],
            ProviderStreamEvent::RecoverableError { message, .. } if message == "connection closed"
        ));
    }

    #[tokio::test]
    async fn stream_chunk_adapter_classifies_transient_llm_as_recoverable() {
        let source = Box::pin(stream::iter(vec![Err(CoreError::TransientLlm(
            "temporary network failure".to_string(),
        ))]));

        let events = stream_chunks_to_provider_events(source)
            .collect::<Vec<_>>()
            .await;

        assert!(matches!(
            &events[0],
            ProviderStreamEvent::RecoverableError { message, .. }
                if message == "temporary network failure"
        ));
    }

    #[test]
    fn protocol_failures_and_transport_failures_keep_distinct_recovery_categories() {
        assert!(matches!(
            provider_stream_event_from_error(CoreError::StreamIncomplete(
                "invalid tool arguments".into()
            )),
            ProviderStreamEvent::RecoverableError {
                category: ProviderRecoveryCategory::Provider,
                ..
            }
        ));
        assert!(matches!(
            provider_stream_event_from_error(CoreError::TransientLlm("connection reset".into())),
            ProviderStreamEvent::RecoverableError {
                category: ProviderRecoveryCategory::Network,
                ..
            }
        ));
        let error = ProviderStreamFailure::from(CoreError::ProviderUnavailable {
            status: 503,
            message: "service unavailable".into(),
        })
        .into_core_error();
        assert!(matches!(
            error,
            CoreError::ProviderUnavailable { status: 503, .. }
        ));
    }

    #[tokio::test]
    async fn stream_chunk_adapter_classifies_cancelled_separately() {
        let source = Box::pin(stream::iter(vec![Err(CoreError::Cancelled(
            "user stopped request".to_string(),
        ))]));

        let events = stream_chunks_to_provider_events(source)
            .collect::<Vec<_>>()
            .await;

        assert!(matches!(
            &events[0],
            ProviderStreamEvent::Cancelled { message } if message == "user stopped request"
        ));
    }

    #[tokio::test]
    async fn stream_chunk_adapter_classifies_other_errors_as_terminal() {
        let source = Box::pin(stream::iter(vec![Err(CoreError::Llm(
            "provider refused request".to_string(),
        ))]));

        let events = stream_chunks_to_provider_events(source)
            .collect::<Vec<_>>()
            .await;

        assert!(matches!(
            &events[0],
            ProviderStreamEvent::TerminalError {
                failure: ProviderStreamFailure::Provider { message }
            } if message == "provider refused request"
        ));
    }

    #[test]
    fn terminal_stream_failure_round_trips_without_duplicating_llm_prefix() {
        let failure = ProviderStreamFailure::from(CoreError::Llm(
            "Responses function_call contained incomplete arguments".to_string(),
        ));

        let error = failure.into_core_error();

        assert_eq!(
            error.to_string(),
            "LLM error: Responses function_call contained incomplete arguments"
        );
    }
}
