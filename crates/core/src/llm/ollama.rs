//! Ollama LLM provider (local).
//!
//! Communicates with a local Ollama server using its native `/api/chat` endpoint.
//! Streaming uses NDJSON (newline-delimited JSON), not SSE.
//! Message format is similar to OpenAI but with Ollama-specific response fields.

use async_trait::async_trait;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

use super::catalog_response::{self, CatalogBudget};
use super::provider_turn::{ProviderReplayPayload, RouteSnapshot};
use super::reasoning_profile::ReasoningReplayPolicy;
use super::streaming::{merge_thinking_delta, OLLAMA_THINK_TAGS};
use super::transport::{shared_http_transport, HttpTransport};
use super::{
    configured_request_timeout, next_stream_item_with_idle_timeout, send_stream_start_request,
    serialized_json_body, with_request_timeout, CompletionRequest, CompletionResponse, ContentPart,
    FinishReason, LlmProvider, Message, ProviderConfig, ProviderStreamEvent, Role, StreamChunk,
    ToolCallDelta, ToolCallRequest, ToolDefinition, Usage,
};
use crate::error::CoreError;
use std::sync::Arc;

const DEFAULT_BASE_URL: &str = "http://localhost:11434";
const DEFAULT_TIMEOUT_SECS: u64 = 300; // Local models can be slow on first load.
const METADATA_TIMEOUT: Duration = Duration::from_secs(3);

// ---------------------------------------------------------------------------
// Ollama API wire types — request
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct OllamaRequest {
    model: String,
    messages: Vec<OllamaMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<OllamaTool>>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    think: Option<OllamaThink>,
    #[serde(skip_serializing_if = "Option::is_none")]
    options: Option<OllamaOptions>,
}

#[derive(Serialize)]
struct OllamaOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    num_predict: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop: Option<Vec<String>>,
}

#[derive(Serialize)]
struct OllamaMessage {
    role: String,
    content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    images: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<OllamaToolCallOut>>,
}

#[derive(Serialize)]
struct OllamaToolCallOut {
    #[serde(skip_serializing_if = "String::is_empty")]
    id: String,
    function: OllamaFunctionOut,
}

#[derive(Serialize)]
struct OllamaFunctionOut {
    index: usize,
    name: String,
    arguments: serde_json::Value,
}

#[derive(Serialize)]
struct OllamaTool {
    #[serde(rename = "type")]
    tool_type: String,
    function: OllamaToolFunction,
}

#[derive(Serialize)]
struct OllamaToolFunction {
    name: String,
    description: String,
    parameters: serde_json::Value,
}

// ---------------------------------------------------------------------------
// Ollama API wire types — response
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct OllamaResponse {
    message: Option<OllamaResponseMessage>,
    done: bool,
    #[serde(default)]
    done_reason: Option<String>,
    // Duration fields (available when done=true).
    #[serde(default)]
    prompt_eval_count: Option<u32>,
    #[serde(default)]
    eval_count: Option<u32>,
    prompt_eval_cached_count: Option<u32>,
}

#[derive(Deserialize)]
struct OllamaResponseMessage {
    #[serde(rename = "role")]
    _role: Option<String>,
    content: Option<String>,
    thinking: Option<String>,
    tool_calls: Option<Vec<OllamaToolCallIn>>,
}

impl OllamaResponse {
    fn take_tool_calls(
        &mut self,
        offered: bool,
    ) -> Result<Option<Vec<OllamaToolCallIn>>, CoreError> {
        let calls = self
            .message
            .as_mut()
            .and_then(|m| m.tool_calls.take())
            .filter(|v| !v.is_empty());
        if !offered && calls.is_some() {
            return Err(CoreError::Llm(
                "Ollama returned tool calls when no tools were offered to this model.".into(),
            ));
        }
        Ok(calls)
    }

    fn usage(&self) -> Option<Usage> {
        if self.prompt_eval_count.is_none() && self.eval_count.is_none() {
            return None;
        }
        let prompt_tokens = self.prompt_eval_count.unwrap_or_default();
        let completion_tokens = self.eval_count.unwrap_or_default();
        Some(Usage {
            prompt_tokens,
            completion_tokens,
            total_tokens: prompt_tokens.saturating_add(completion_tokens),
            cache_read_tokens: self.prompt_eval_cached_count,
            ..Default::default()
        })
    }
}

#[derive(Deserialize)]
struct OllamaToolCallIn {
    id: Option<String>,
    function: OllamaFunctionIn,
}

#[derive(Deserialize)]
struct OllamaFunctionIn {
    name: String,
    arguments: serde_json::Value,
}

impl OllamaToolCallIn {
    fn into_request(
        self,
        ids: &mut std::collections::HashSet<String>,
    ) -> Result<ToolCallRequest, CoreError> {
        let id = self
            .id
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| format!("call_{}", uuid::Uuid::new_v4().simple()));
        if !ids.insert(id.clone()) {
            return Err(CoreError::StreamIncomplete(
                "Ollama emitted duplicate tool call IDs".into(),
            ));
        }
        Ok(ToolCallRequest {
            id,
            name: self.function.name,
            arguments: match self.function.arguments {
                serde_json::Value::String(encoded) => encoded,
                value => value.to_string(),
            },
            thought_signature: None,
        })
    }
}

#[derive(Deserialize)]
struct OllamaTagsResponse {
    // Some proxies return an error envelope with a successful HTTP status.
    #[serde(default, rename = "error")]
    _error: (),
    #[serde(deserialize_with = "catalog_response::model_rows")]
    models: Vec<OllamaModelEntry>,
}

#[derive(Deserialize)]
struct OllamaModelEntry {
    name: String,
    digest: Option<String>,
    capabilities: Option<OllamaCapabilities>,
    remote_host: Option<String>,
    remote_model: Option<String>,
}

impl OllamaModelEntry {
    fn forwarded(&self) -> bool {
        remote_metadata(self.remote_host.as_deref(), self.remote_model.as_deref())
    }
}

fn remote_metadata(host: Option<&str>, model: Option<&str>) -> bool {
    [host, model]
        .into_iter()
        .flatten()
        .any(|s| !s.trim().is_empty())
}

/// Current cloud selectors and older pulled cloud tags route through the
/// local API even when /show returns no remote_host.
fn is_cloud_model(model: &str) -> bool {
    let model = model.trim().to_ascii_lowercase();
    let model = model.strip_suffix(":latest").unwrap_or(&model);
    model.ends_with(":cloud") || model.ends_with("-cloud")
}

#[derive(Clone, Deserialize)]
#[serde(transparent)]
struct OllamaCapabilities(Vec<String>);

impl OllamaCapabilities {
    fn is_known(&self) -> bool {
        !self.0.is_empty()
    }

    fn has(&self, name: &str) -> bool {
        self.0.iter().any(|value| value == name)
    }

    fn accepts_images(&self) -> bool {
        self.has("completion") && self.has("vision")
    }

    fn allows_chat(&self) -> bool {
        self.has("completion")
            || !self.0.iter().any(|value| {
                matches!(
                    value.as_str(),
                    "decision" | "embedding" | "speech" | "image"
                )
            })
    }
}

#[derive(Deserialize)]
pub(in crate::llm) struct RunningModel {
    name: Option<String>,
    model: Option<String>,
    context_length: Option<serde_json::Value>,
}

impl RunningModel {
    pub(in crate::llm) fn matches(&self, model: &str) -> bool {
        self.name
            .iter()
            .chain(&self.model)
            .any(|id| same_ollama_model(id, model))
    }

    pub(in crate::llm) fn capacity(&self) -> Option<u32> {
        u32::try_from(self.context_length.as_ref()?.as_u64()?)
            .ok()
            .filter(|n| *n > 0)
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(untagged)]
enum OllamaThink {
    Enabled(bool),
    Level(String),
}

impl OllamaThink {
    fn key(&self) -> &str {
        match self {
            Self::Enabled(false) => "none",
            Self::Enabled(true) => "on",
            Self::Level(value) => value,
        }
    }
}

#[derive(Clone, Deserialize)]
struct OllamaThinkingControls {
    values: Vec<OllamaThink>,
    default: Option<OllamaThink>,
}

/// Model capabilities and the destination of inference are independent.
/// A loopback /show only establishes locality together with its installed tag.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum InferenceLocation {
    #[default]
    Unverified,
    LoopbackShow,
    Local,
    Forwarded,
}

#[derive(Clone, Default)]
struct OllamaModelInfo {
    thinking: Option<OllamaThinkingControls>,
    capabilities: Option<OllamaCapabilities>,
    serving_context: Option<u32>,
    configured_context: Option<u32>,
    location: InferenceLocation,
}

impl OllamaModelInfo {
    fn requires_remote_policy(&self, model: &str) -> bool {
        self.location != InferenceLocation::Local
            || is_cloud_model(model)
            || self.capabilities.is_none()
    }

    fn needs_tags(&self, model: &str) -> bool {
        self.capabilities.as_ref().is_none_or(|caps| {
            self.location == InferenceLocation::LoopbackShow
                && caps.accepts_images()
                && !is_cloud_model(model)
        })
    }

    fn supports_thinking(&self) -> Option<bool> {
        self.capabilities.as_ref().map(|caps| caps.has("thinking"))
    }

    fn reasoning_capability(&self) -> Option<crate::model_catalog::ReasoningCapability> {
        self.thinking
            .as_ref()
            .and_then(OllamaThinkingControls::capability)
            .or_else(|| (self.supports_thinking() == Some(true)).then(Default::default))
    }
}

struct CachedModelInfo {
    model: String,
    digest: Option<String>,
    checked_at: Instant,
    tags_checked: bool,
    info: OllamaModelInfo,
}

impl CachedModelInfo {
    fn apply_tag(&mut self, tag: &OllamaModelEntry) {
        self.digest.clone_from(&tag.digest);
        self.tags_checked = true;
        if tag.forwarded() {
            self.info.location = InferenceLocation::Forwarded;
        } else if self.info.location == InferenceLocation::LoopbackShow {
            self.info.location = InferenceLocation::Local;
        }
        if self.info.capabilities.is_none() {
            self.info.capabilities = tag
                .capabilities
                .clone()
                .filter(OllamaCapabilities::is_known);
        }
    }

    fn matches(&self, model: &str) -> bool {
        let ttl = if self.info.capabilities.is_some()
            && !(self.tags_checked && self.info.needs_tags(model))
        {
            120
        } else {
            10
        };
        same_ollama_model(&self.model, model)
            && self.checked_at.elapsed() < Duration::from_secs(ttl)
    }
}

enum ModelLookup<'a> {
    Context,
    Picker(&'a OllamaModelEntry),
    Chat,
}

#[derive(Clone, Copy)]
enum Allocation {
    Unknown,
    Cold,
    Loaded(Option<u32>),
}

struct CachedAllocation {
    model: String,
    checked_at: Instant,
    allocation: Allocation,
}

fn same_ollama_model(left: &str, right: &str) -> bool {
    left.strip_suffix(":latest").unwrap_or(left) == right.strip_suffix(":latest").unwrap_or(right)
}

fn selected_tag(tags: &[OllamaModelEntry], model: &str) -> Option<usize> {
    let mut selected = None;
    for (index, tag) in tags.iter().enumerate() {
        if !same_ollama_model(&tag.name, model) {
            continue;
        }
        // A second spelling of :latest must not hide a forwarding declaration.
        if tag.forwarded() {
            return Some(index);
        }
        if selected.is_none() || tag.name == model {
            selected = Some(index);
        }
    }
    selected
}

fn permits_tools(model: &str, caps: Option<&OllamaCapabilities>) -> bool {
    if let Some(caps) = caps {
        return caps.has("tools");
    }
    // Legacy installations may have no capability API. Only an explicit
    // negative on this exact built-in tag changes their existing behavior.
    crate::provider_catalog::find_provider_preset("ollama", None)
        .and_then(|preset| {
            preset
                .models
                .iter()
                .find(|row| same_ollama_model(&row.id, model))
        })
        .and_then(|row| row.supports_tools)
        != Some(false)
}

impl OllamaThinkingControls {
    fn capability(&self) -> Option<crate::model_catalog::ReasoningCapability> {
        let levels: Vec<_> = self
            .values
            .iter()
            .map(OllamaThink::key)
            .filter(|value| {
                !value.is_empty() && value.len() <= 512 && !value.chars().any(char::is_control)
            })
            .map(str::to_owned)
            .collect();
        if !levels.iter().any(|value| value != "none") {
            return None;
        }
        let off = levels.iter().any(|value| value == "none");
        Some(crate::model_catalog::ReasoningCapability {
            mode: Some(if off { "optional" } else { "always" }.into()),
            disabled_mode: off.then(|| "effort".into()),
            default_effort: self
                .default
                .as_ref()
                .map(OllamaThink::key)
                .filter(|value| levels.iter().any(|level| level == value))
                .map(str::to_owned),
            effort_levels: levels,
            ..Default::default()
        })
    }
}

// ---------------------------------------------------------------------------
// Conversion helpers
// ---------------------------------------------------------------------------

fn role_str(role: &Role) -> &'static str {
    match role {
        Role::System => "system",
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::Tool => "tool",
    }
}

fn convert_message(
    msg: &Message,
    route: &RouteSnapshot,
    tool_names: &std::collections::HashMap<&str, &str>,
) -> OllamaMessage {
    // Extract base64 image data into the `images` array.
    let images: Vec<String> = msg
        .parts
        .iter()
        .filter_map(|p| match p {
            ContentPart::Image { data, .. } => Some(data.clone()),
            _ => None,
        })
        .collect();

    let mut ollama_msg = OllamaMessage {
        role: role_str(&msg.role).to_string(),
        content: msg.text_content(),
        thinking: msg
            .provider_turn()
            .filter(|turn| msg.role == Role::Assistant && turn.is_compatible_with(route))
            .and_then(|turn| match &turn.replay_payload {
                ProviderReplayPayload::OllamaThinking(value) => Some(value.clone()),
                _ => None,
            }),
        tool_name: msg
            .name
            .as_deref()
            .filter(|_| msg.role == Role::Tool)
            .and_then(|id| tool_names.get(id))
            .map(|name| (*name).to_owned()),
        tool_call_id: msg
            .name
            .as_ref()
            .filter(|id| msg.role == Role::Tool && tool_names.contains_key(id.as_str()))
            .cloned(),
        images: if images.is_empty() {
            None
        } else {
            Some(images)
        },
        tool_calls: None,
    };

    if let Some(ref calls) = msg.tool_calls {
        ollama_msg.tool_calls = Some(
            calls
                .iter()
                .enumerate()
                .map(|(index, tc)| {
                    let args: serde_json::Value =
                        serde_json::from_str(&tc.arguments).unwrap_or(serde_json::Value::Null);
                    OllamaToolCallOut {
                        id: tc.id.clone(),
                        function: OllamaFunctionOut {
                            index,
                            name: tc.name.clone(),
                            arguments: args,
                        },
                    }
                })
                .collect(),
        );
    }

    ollama_msg
}

fn convert_tools(tools: &[ToolDefinition]) -> Vec<OllamaTool> {
    tools
        .iter()
        .map(|t| OllamaTool {
            tool_type: "function".to_string(),
            function: OllamaToolFunction {
                name: t.name.clone(),
                description: t.description.clone(),
                parameters: super::tool_schema::object_parameters(&t.parameters),
            },
        })
        .collect()
}

fn build_request_body(
    request: &CompletionRequest,
    stream: bool,
    route: &RouteSnapshot,
    tools_allowed: bool,
) -> OllamaRequest {
    let options = if request.temperature.is_some()
        || request.max_tokens.is_some()
        || request.stop.is_some()
    {
        Some(OllamaOptions {
            temperature: request.temperature,
            num_predict: request.max_tokens,
            stop: request.stop.clone(),
        })
    } else {
        None
    };

    let mut tool_names = HashMap::new();
    let messages = request
        .messages
        .iter()
        .map(|msg| {
            if msg.role == Role::Assistant {
                tool_names.clear();
                for call in msg.tool_calls.iter().flatten() {
                    tool_names.insert(call.id.as_str(), call.name.as_str());
                }
            }
            convert_message(msg, route, &tool_names)
        })
        .collect();
    OllamaRequest {
        model: request.model.clone(),
        messages,
        tools: request
            .tools
            .as_deref()
            .filter(|tools| tools_allowed && !tools.is_empty())
            .map(convert_tools),
        stream,
        think: None,
        options,
    }
}

fn parse_finish_reason(resp: &OllamaResponse, has_calls: bool) -> FinishReason {
    if !resp.done {
        return FinishReason::ProtocolIncomplete;
    }
    match resp.done_reason.as_deref() {
        Some("stop" | "tool_calls") | None if has_calls => FinishReason::ToolCalls,
        Some("tool_calls") => FinishReason::MalformedToolCall,
        Some("stop") | None => FinishReason::Stop,
        Some("length") => FinishReason::Length,
        Some(other) => FinishReason::Unknown(other.to_string()),
    }
}

// ---------------------------------------------------------------------------
// NDJSON stream parser
// ---------------------------------------------------------------------------

// Like Ollama's native client, bound individual records rather than the stream.
const MAX_NDJSON_RECORD_BYTES: usize = 8 * 1024 * 1024;

fn decode_fragment(
    partial: &mut Vec<u8>,
    fragment: &[u8],
) -> Result<Option<OllamaResponse>, CoreError> {
    let complete = fragment.strip_suffix(b"\n");
    let bytes = complete.unwrap_or(fragment);
    if bytes.len() > MAX_NDJSON_RECORD_BYTES - partial.len() {
        return Err(CoreError::Llm(format!(
            "Ollama NDJSON record exceeds {MAX_NDJSON_RECORD_BYTES} bytes"
        )));
    }
    if complete.is_none() {
        partial.extend_from_slice(bytes);
        return Ok(None);
    }
    // Most records arrive intact. Decode them directly from the HTTP chunk.
    let line = if partial.is_empty() {
        bytes
    } else {
        partial.extend_from_slice(bytes);
        partial.as_slice()
    };
    let response = if line.iter().all(u8::is_ascii_whitespace) {
        None
    } else {
        Some(serde_json::from_slice(line).map_err(|error| {
            CoreError::Llm(format!(
                "Invalid Ollama NDJSON record at column {}",
                error.column()
            ))
        })?)
    };
    partial.clear();
    Ok(response)
}

/// Parse Ollama's NDJSON streaming response.
///
/// Each line is a complete JSON object. The stream ends when `done: true` is received.
async fn parse_ollama_ndjson_stream(
    response: reqwest::Response,
    tx: mpsc::Sender<Result<StreamChunk, CoreError>>,
    stream_idle_timeout: Duration,
    tools_offered: bool,
) -> Result<(), CoreError> {
    let mut byte_stream = response.bytes_stream();
    let mut buffer = Vec::new();
    let mut in_think_block = false;
    // Buffer for detecting `<think>` / `</think>` tags that may be split across chunks.
    let mut tag_buffer = String::new();
    // Native NDJSON emits whole calls, including across separate records.
    // Older servers can omit IDs and repeat index=0 in each record.
    let mut call_ids = std::collections::HashSet::new();

    loop {
        let bytes = match next_stream_item_with_idle_timeout(
            &mut byte_stream,
            stream_idle_timeout,
            "Ollama NDJSON stream",
        )
        .await?
        {
            Some(Ok(bytes)) => bytes,
            Some(Err(error)) => {
                return Err(CoreError::TransientLlm(format!(
                    "Stream read error: {}",
                    super::transport::describe_http_error(&error)
                )))
            }
            None if buffer.is_empty() => break,
            None => bytes::Bytes::from_static(b"\n"),
        };
        // A proxy can split a UTF-8 codepoint across HTTP chunks. Decode
        // complete NDJSON records, including the final record without a LF.
        for fragment in bytes.split_inclusive(|byte| *byte == b'\n') {
            let Some(mut resp) = decode_fragment(&mut buffer, fragment)? else {
                continue;
            };

            let tool_calls = resp.take_tool_calls(tools_offered)?;
            let raw_delta = resp
                .message
                .as_ref()
                .and_then(|m| m.content.as_deref())
                .unwrap_or_default();
            let (delta, tagged) =
                OLLAMA_THINK_TAGS.split(raw_delta, &mut in_think_block, &mut tag_buffer, resp.done);
            let thinking_delta = merge_thinking_delta(
                resp.message.as_mut().and_then(|m| m.thinking.take()),
                tagged,
            );

            if !delta.is_empty() || thinking_delta.is_some() {
                let chunk = StreamChunk {
                    delta,
                    thinking_delta,
                    tool_call_delta: None,
                    finish_reason: None,
                    usage: None,
                };
                if tx.send(Ok(chunk)).await.is_err() {
                    return Ok(());
                }
            }
            if let Some(tool_calls) = tool_calls {
                for tc in tool_calls {
                    let index = call_ids.len() as u32;
                    let call = tc.into_request(&mut call_ids)?;
                    let tc_chunk = StreamChunk {
                        delta: String::new(),
                        tool_call_delta: Some(ToolCallDelta {
                            id: call.id,
                            name: Some(call.name),
                            arguments_delta: super::ToolCallArgumentsDelta::snapshot(
                                call.arguments,
                            ),
                            index: Some(index),
                            thought_signature: None,
                        }),
                        finish_reason: None,
                        usage: None,
                        thinking_delta: None,
                    };
                    if tx.send(Ok(tc_chunk)).await.is_err() {
                        return Ok(());
                    }
                }
            }

            if resp.done {
                let terminal = StreamChunk {
                    delta: String::new(),
                    thinking_delta: None,
                    tool_call_delta: None,
                    finish_reason: Some(parse_finish_reason(&resp, !call_ids.is_empty())),
                    usage: resp.usage(),
                };
                let _ = tx.send(Ok(terminal)).await;
                return Ok(());
            }
        }
    }

    // Stream ended without a `done: true` message — server likely crashed or disconnected.
    Err(CoreError::StreamIncomplete(
        "stream ended without done marker".to_string(),
    ))
}

// ---------------------------------------------------------------------------
// Provider
// ---------------------------------------------------------------------------

/// Ollama local LLM provider.
pub struct OllamaProvider {
    transport: Arc<HttpTransport>,
    config: ProviderConfig,
    request_timeout: Option<Duration>,
    model_info: tokio::sync::Mutex<Option<CachedModelInfo>>,
    allocation: tokio::sync::Mutex<Option<CachedAllocation>>,
    local_image_model: std::sync::OnceLock<String>,
}

impl OllamaProvider {
    pub fn new(config: ProviderConfig) -> Result<Self, CoreError> {
        let timeout = config.timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS);
        let request_timeout = configured_request_timeout(timeout);
        let transport = shared_http_transport(&config)?;

        Ok(Self {
            transport,
            config,
            request_timeout,
            model_info: Default::default(),
            allocation: Default::default(),
            local_image_model: Default::default(),
        })
    }

    fn base_url(&self) -> &str {
        let url = self
            .config
            .base_url
            .as_deref()
            .unwrap_or(DEFAULT_BASE_URL)
            .trim_end_matches('/');
        // Native /api and OpenAI-compatible /v1 share an Ollama server root.
        if url
            .split_once("://")
            .is_some_and(|(_, authority_and_path)| authority_and_path.contains('/'))
        {
            url.strip_suffix("/api")
                .or_else(|| url.strip_suffix("/v1"))
                .unwrap_or(url)
        } else {
            url
        }
    }

    fn authenticated(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match self
            .config
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|key| !key.is_empty())
        {
            Some(key) => request.bearer_auth(key),
            None => request,
        }
    }

    async fn metadata<T: serde::de::DeserializeOwned>(
        &self,
        resource: &str,
        model: Option<&str>,
    ) -> Result<T, CoreError> {
        let client = self.transport.for_request()?.client();
        let url = format!("{}/api/{resource}", self.base_url());
        let request = match model {
            Some(model) => client.post(&url).json(&serde_json::json!({"model": model})),
            None => client.get(&url),
        };
        let response = self
            .authenticated(request)
            .timeout(
                self.request_timeout
                    .unwrap_or(METADATA_TIMEOUT)
                    .min(METADATA_TIMEOUT),
            )
            .send()
            .await
            .map_err(|e| super::transport::classify_http_error(&e, "Ollama discovery failed"))?;
        CatalogBudget::default()
            .json(self.check_response(response).await?)
            .await
    }

    async fn chat_tags(&self) -> Result<Vec<OllamaModelEntry>, CoreError> {
        let mut tags = self
            .metadata::<OllamaTagsResponse>("tags", None)
            .await?
            .models;
        // Older servers omit capabilities. Keep their chat models discoverable.
        tags.retain(|tag| {
            !tag.name.trim().is_empty()
                && !crate::provider_catalog::is_dedicated_model_id(&tag.name)
                && tag
                    .capabilities
                    .as_ref()
                    .is_none_or(OllamaCapabilities::allows_chat)
        });
        Ok(tags)
    }

    async fn show_model(&self, model: &str) -> Option<OllamaModelInfo> {
        #[derive(Deserialize)]
        struct Show {
            #[serde(default, rename = "error")]
            _error: (),
            thinking: Option<serde_json::Value>,
            parameters: Option<String>,
            capabilities: Option<OllamaCapabilities>,
            serving_context_length: Option<u32>,
            remote_host: Option<String>,
            remote_model: Option<String>,
        }
        let show = self.metadata::<Show>("show", Some(model)).await.ok()?;
        Some(OllamaModelInfo {
            location: if remote_metadata(show.remote_host.as_deref(), show.remote_model.as_deref())
            {
                InferenceLocation::Forwarded
            } else if super::transport::is_loopback_endpoint(self.base_url()) {
                InferenceLocation::LoopbackShow
            } else {
                InferenceLocation::Unverified
            },
            capabilities: show.capabilities.filter(OllamaCapabilities::is_known),
            serving_context: show.serving_context_length.filter(|n| *n > 0),
            thinking: show
                .thinking
                .and_then(|value| serde_json::from_value(value).ok()),
            configured_context: show.parameters.as_deref().and_then(|parameters| {
                parameters.lines().find_map(|line| {
                    let mut words = line.split_whitespace();
                    if words.next()? != "num_ctx" {
                        return None;
                    }
                    words.next()?.parse::<u32>().ok().filter(|n| *n > 0)
                })
            }),
        })
    }

    async fn model_info(&self, model: &str, lookup: ModelLookup<'_>) -> OllamaModelInfo {
        let mut cached = self.model_info.lock().await;
        let deadline = tokio::time::Instant::now() + METADATA_TIMEOUT;
        let digest = match lookup {
            ModelLookup::Picker(tag) => tag.digest.as_deref(),
            _ => None,
        };
        if !cached.as_ref().is_some_and(|entry| {
            entry.matches(model)
                && (!matches!(lookup, ModelLookup::Picker(_))
                    || digest.is_some_and(|d| entry.digest.as_deref() == Some(d)))
        }) {
            // Never resurrect a replaced tag's capabilities after a failed lookup.
            let was_remote = cached.take().is_some_and(|entry| {
                same_ollama_model(&entry.model, model)
                    && entry.info.location == InferenceLocation::Forwarded
                    && digest.is_none_or(|d| entry.digest.as_deref() == Some(d))
            });
            let mut info = self.show_model(model).await.unwrap_or_default();
            if was_remote {
                info.location = InferenceLocation::Forwarded;
            }
            *cached = Some(CachedModelInfo {
                model: model.into(),
                digest: digest.map(str::to_owned),
                checked_at: Instant::now(),
                tags_checked: false,
                info,
            });
        }
        let entry = cached
            .as_mut()
            .expect("model metadata was just initialized");
        // /show may declare vision while only /tags identifies a remote
        // manifest. Never infer local processing from capability flags alone.
        match lookup {
            ModelLookup::Picker(tag) => entry.apply_tag(tag),
            ModelLookup::Chat if !entry.tags_checked && entry.info.needs_tags(model) => {
                // A slow /show must not start another full timeout window.
                if let Ok(Ok(tags)) = tokio::time::timeout_at(
                    deadline,
                    self.metadata::<OllamaTagsResponse>("tags", None),
                )
                .await
                {
                    if let Some(index) = selected_tag(&tags.models, model) {
                        entry.apply_tag(&tags.models[index]);
                    }
                }
                entry.tags_checked = true;
            }
            _ => {}
        }
        entry.info.clone()
    }

    fn accepts_images(&self, model: &str, info: &OllamaModelInfo) -> bool {
        if crate::provider_catalog::is_dedicated_model_id(model) {
            return false;
        }
        if let Some(caps) = &info.capabilities {
            return caps.accepts_images();
        }
        // A familiar tag at a user-edited URL does not authorize sending pixels.
        crate::provider_catalog::find_provider_preset("ollama", Some(self.base_url()))
            .and_then(|preset| {
                preset
                    .models
                    .iter()
                    .find(|row| same_ollama_model(&row.id, model))
            })
            .and_then(|row| row.capabilities.as_ref()?.vision)
            .unwrap_or(false)
    }

    async fn running_models(&self) -> Option<Vec<RunningModel>> {
        #[derive(Deserialize)]
        struct Running {
            #[serde(deserialize_with = "catalog_response::model_rows")]
            models: Vec<RunningModel>,
        }
        self.metadata::<Running>("ps", None)
            .await
            .ok()
            .map(|list| list.models)
    }

    // Keep only the selected allocation long enough to bridge desktop
    // preflight and the executor's context check. A model load always refreshes.
    async fn allocation(&self, model: &str, refresh: bool) -> Allocation {
        let mut cached = self.allocation.lock().await;
        if let Some(entry) = cached.as_ref().filter(|entry| {
            !refresh
                && same_ollama_model(&entry.model, model)
                && entry.checked_at.elapsed() < METADATA_TIMEOUT
        }) {
            return entry.allocation;
        }
        let allocation = match self.running_models().await {
            None => Allocation::Unknown,
            Some(rows) => rows
                .iter()
                .find(|row| row.matches(model))
                .map_or(Allocation::Cold, |row| Allocation::Loaded(row.capacity())),
        };
        *cached = Some(CachedAllocation {
            model: model.to_owned(),
            checked_at: Instant::now(),
            allocation,
        });
        allocation
    }

    async fn context_capacity(
        &self,
        model: &str,
        load_if_needed: bool,
    ) -> Result<Option<u32>, CoreError> {
        let allocation = self.allocation(model, false).await;
        if let Allocation::Loaded(Some(capacity)) = allocation {
            return Ok(Some(capacity));
        }
        let info = self.model_info(model, ModelLookup::Context).await;
        // The server knows an explicitly configured slot before loading weights.
        // model_info.*.context_length only describes the training window.
        if let Some(capacity) = info.serving_context {
            return Ok(Some(capacity));
        }
        let configured = info.configured_context;
        if !load_if_needed
            || !matches!(allocation, Allocation::Cold)
            || info.location == InferenceLocation::Forwarded
            || is_cloud_model(model)
        {
            return Ok(configured);
        }
        // The actual allocation can depend on the server at load time.
        // An empty chat loads the model without sending history.
        let client = self.transport.for_request()?.client();
        let response = with_request_timeout(
            self.authenticated(client.post(format!("{}/api/chat", self.base_url())))
                .json(&serde_json::json!({"model":model,"stream":false})),
            self.request_timeout,
        )
        .send()
        .await
        .map_err(|e| super::transport::classify_http_error(&e, "Model load failed"))?;
        if matches!(response.status().as_u16(), 400 | 404 | 405 | 422 | 501) {
            return Ok(configured);
        }
        self.check_response(response).await?;
        Ok(match self.allocation(model, true).await {
            Allocation::Loaded(Some(capacity)) => Some(capacity),
            _ => configured,
        })
    }

    async fn chat_body(
        &self,
        request: &CompletionRequest,
        stream: bool,
    ) -> Result<OllamaRequest, CoreError> {
        let images = request.messages.iter().any(Message::has_images);
        let tools = request
            .tools
            .as_ref()
            .is_some_and(|tools| !tools.is_empty());
        let info = if images || tools {
            Some(self.model_info(&request.model, ModelLookup::Chat).await)
        } else {
            None
        };
        if images
            && info
                .as_ref()
                .is_none_or(|info| !self.accepts_images(&request.model, info))
        {
            return Err(CoreError::InvalidInput(format!(
                "The selected Ollama endpoint does not declare image input for '{}'.",
                request.model
            )));
        }
        if images
            && self
                .local_image_model
                .get()
                .is_some_and(|m| same_ollama_model(m, &request.model))
            && info
                .as_ref()
                .is_some_and(|i| i.requires_remote_policy(&request.model))
        {
            return Err(CoreError::InvalidInput(
                "The Ollama model no longer confirms local image processing. Start a new turn to review the route.".into(),
            ));
        }
        let tools_allowed = tools
            && permits_tools(
                &request.model,
                info.as_ref().and_then(|i| i.capabilities.as_ref()),
            );
        let mut body = build_request_body(
            request,
            stream,
            &self.route_snapshot(request),
            tools_allowed,
        );
        if let Some(effort) = &request.reasoning_effort {
            let manual =
                effort
                    .manual_value(&self.config, &request.model)
                    .map(|value| match value {
                        "on" | "true" => OllamaThink::Enabled(true),
                        "none" | "false" => OllamaThink::Enabled(false),
                        level => OllamaThink::Level(level.to_owned()),
                    });
            if matches!(effort, super::ReasoningEffort::Manual { .. }) && manual.is_none() {
                return Ok(body);
            }
            let key = manual
                .as_ref()
                .map_or_else(|| effort.to_string(), |v| v.key().to_owned());
            let info = match info {
                Some(info) => info,
                None => self.model_info(&request.model, ModelLookup::Context).await,
            };
            body.think = Some(
                match info.thinking {
                    Some(controls) => controls.values.into_iter().find(|value| value.key() == key),
                    None if info.supports_thinking() == Some(false) => None,
                    None => manual,
                }
                .ok_or_else(|| effort.unavailable(&request.model))?,
            );
        }
        Ok(body)
    }

    async fn check_response(
        &self,
        response: reqwest::Response,
    ) -> Result<reqwest::Response, CoreError> {
        if response.status().is_redirection() {
            return Err(CoreError::Llm(
                "Ollama redirected the request. Configure the final server URL directly.".into(),
            ));
        }
        super::transport::check_chat_response(response, self.config.api_key.as_deref()).await
    }
}

#[async_trait]
impl LlmProvider for OllamaProvider {
    async fn model_catalog_snapshot(
        &self,
    ) -> Result<Option<crate::provider_catalog::ProviderModelCatalogSnapshot>, CoreError> {
        self.discover_picker_catalog(None).await
    }

    async fn model_preflight(
        &self,
        model: &str,
        include_limits: bool,
    ) -> Result<super::ModelPreflight, CoreError> {
        if model.trim().is_empty() {
            return Ok(super::ModelPreflight {
                requires_remote_policy: true,
                ..Default::default()
            });
        }
        let info = self.model_info(model, ModelLookup::Chat);
        let (info, limits) = if include_limits {
            tokio::join!(info, self.model_limits(model, false))
        } else {
            (info.await, Ok(None))
        };
        let requires_remote_policy = info.requires_remote_policy(model);
        if !requires_remote_policy {
            // A long-running turn may refresh metadata. Do not silently move
            // from a local authorization to a cloud model under the same tag.
            self.local_image_model.get_or_init(|| model.to_owned());
        }
        Ok(super::ModelPreflight {
            limits: limits?,
            native_images: Some(self.accepts_images(model, &info)),
            requires_remote_policy,
        })
    }

    fn permits_client_tools(&self, model: &str) -> bool {
        let cached = self.model_info.try_lock().ok();
        let caps = cached
            .as_deref()
            .and_then(Option::as_ref)
            .filter(|entry| entry.matches(model))
            .and_then(|entry| entry.info.capabilities.as_ref());
        permits_tools(model, caps)
    }

    async fn model_limits(
        &self,
        model: &str,
        load_if_needed: bool,
    ) -> Result<Option<super::model_contract::ResolvedCatalogLimits>, CoreError> {
        // Core-only turns can enter here without desktop preflight. Resolve
        // tool support before the executor reserves prompt space for schemas.
        let capacity = if load_if_needed {
            let (_, capacity) = tokio::join!(
                self.model_info(model, ModelLookup::Chat),
                self.context_capacity(model, true),
            );
            capacity?
        } else {
            self.context_capacity(model, false).await?
        };
        let Some(context) = capacity else {
            return Ok(None);
        };
        Ok(Some(super::model_contract::ResolvedCatalogLimits {
            model_id: model.into(),
            provider_type: super::ProviderType::Ollama,
            endpoint_id: crate::model_catalog::resolve_or_derive_endpoint_id(
                "text",
                "ollama",
                self.config.base_url.as_deref(),
            ),
            limits: crate::model_catalog::ModelLimits {
                context_tokens: Some(context.into()),
                ..Default::default()
            },
        }))
    }
    fn reasoning_replay_policy(&self, _model: &str) -> ReasoningReplayPolicy {
        ReasoningReplayPolicy::NotRequired
    }

    fn route_snapshot(&self, request: &CompletionRequest) -> RouteSnapshot {
        let mut route =
            RouteSnapshot::unknown("ollama", &request.model, ReasoningReplayPolicy::NotRequired);
        route.provider_endpoint_id = format!(
            "ollama-{}",
            &blake3::hash(self.base_url().as_bytes()).to_hex()[..16]
        );
        route.reasoning_profile_id = "ollama-chat-v1".into();
        route
    }
    fn manages_request_timeout(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        "ollama"
    }

    fn stream_max_retries(&self) -> Option<u32> {
        self.config.streaming.stream_max_retries
    }

    async fn discover_picker_catalog(
        &self,
        selected: Option<&str>,
    ) -> Result<Option<crate::provider_catalog::ProviderModelCatalogSnapshot>, CoreError> {
        use crate::model_catalog::ModelModality;
        let mut tags = self.chat_tags().await?;
        // /api/show returns templates and model metadata as well. Query the
        // chosen model only, and never mark an unlisted model as verified.
        let listed = selected.and_then(|value| selected_tag(&tags, value));
        let mut selected_info = None;
        if let (Some(id), Some(index)) = (selected, listed) {
            let tag = &mut tags[index];
            let (info, running) = tokio::join!(
                self.model_info(&tag.name, ModelLookup::Picker(tag)),
                self.running_models()
            );
            if let Some(caps) = &info.capabilities {
                tag.capabilities = Some(caps.clone());
            }
            if tag
                .capabilities
                .as_ref()
                .is_some_and(|caps| !caps.allows_chat())
            {
                tags.remove(index);
            } else {
                // Preserve the user's spelling of an untagged :latest selection.
                if tag.name != id {
                    tag.name = id.into();
                }
                let context = running
                    .as_ref()
                    .and_then(|rows| rows.iter().find(|row| row.matches(id)))
                    .and_then(RunningModel::capacity)
                    .or(info.serving_context)
                    .or(info.configured_context)
                    .map(u64::from);
                let reasoning = info.reasoning_capability();
                selected_info = Some((id, context, reasoning));
            }
        }
        // Recent /api/tags responses already describe every installed model.
        // Reuse them for both picker projections without per-model /api/show calls.
        let capabilities: HashMap<_, _> = tags
            .iter()
            .filter_map(|tag| {
                tag.capabilities
                    .as_ref()
                    .filter(|caps| caps.is_known())
                    .map(|caps| (tag.name.as_str(), caps))
            })
            .collect();
        let mut catalog = crate::provider_catalog::build_effective_model_catalog(
            "ollama",
            self.config.base_url.as_deref(),
            Some(tags.iter().map(|tag| tag.name.clone()).collect()),
            None,
            chrono::Utc::now().to_rfc3339(),
        );
        for descriptor in &mut catalog.descriptors {
            if let Some(caps) = capabilities.get(descriptor.id.as_str()) {
                let vision = caps.accepts_images();
                descriptor.capabilities.vision = vision;
                descriptor.capabilities.tool_calling = caps.has("tools");
                descriptor.input_modalities = vec![ModelModality::Text];
                if vision {
                    descriptor.input_modalities.push(ModelModality::Image);
                }
            }
        }
        for entry in &mut catalog.models {
            if let Some(caps) = capabilities.get(entry.id.as_str()) {
                let vision = caps.accepts_images();
                entry
                    .capabilities
                    .get_or_insert_with(Default::default)
                    .vision = Some(vision);
                entry.supports_tools = Some(caps.has("tools"));
                entry.modalities = vec!["text".into()];
                if vision {
                    entry.modalities.push("image".into());
                }
            }
        }
        if let Some((id, context, capability)) = selected_info {
            if let Some(descriptor) = catalog.descriptors.iter_mut().find(|row| row.id == id) {
                descriptor.limits.context_tokens = context;
                descriptor.capabilities.reasoning = capability.clone();
            }
            if let Some(model) = catalog.models.iter_mut().find(|row| row.id == id) {
                model.reasoning_efforts = capability
                    .as_ref()
                    .map(|r| r.effort_levels.clone())
                    .unwrap_or_default();
                model
                    .capabilities
                    .get_or_insert_with(Default::default)
                    .reasoning = capability
                    .map(serde_json::to_value)
                    .transpose()?
                    .map(serde_json::from_value)
                    .transpose()?;
            }
        }
        Ok(Some(catalog))
    }

    async fn list_models(&self) -> Result<Vec<String>, CoreError> {
        Ok(self
            .chat_tags()
            .await?
            .into_iter()
            .map(|tag| tag.name)
            .collect())
    }

    async fn complete(&self, request: &CompletionRequest) -> Result<CompletionResponse, CoreError> {
        let transport = self.transport.for_request()?;
        let url = format!("{}/api/chat", self.base_url());
        let body = self.chat_body(request, false).await?;
        let tools_offered = body.tools.is_some();
        let body_bytes = serialized_json_body(&body, "Ollama completion request")?;
        drop(body);

        let response = with_request_timeout(
            self.authenticated(transport.client().post(&url))
                .header("Content-Type", "application/json")
                .body(body_bytes),
            super::request_timeout::for_model(&self.config, &request.model, DEFAULT_TIMEOUT_SECS),
        )
        .send()
        .await
        .map_err(|e| super::transport::classify_http_error(&e, "Request failed"))?;

        let response = self.check_response(response).await?;

        let mut resp: OllamaResponse = response
            .json()
            .await
            .map_err(|e| super::transport::classify_http_error(&e, "Failed to parse response"))?;

        let raw_content = resp
            .message
            .as_ref()
            .and_then(|m| m.content.as_deref())
            .unwrap_or_default();
        let (content, tagged_thinking) = OLLAMA_THINK_TAGS.complete(raw_content);
        let thinking = resp
            .message
            .as_mut()
            .and_then(|m| m.thinking.take())
            .filter(|s| !s.is_empty())
            .or(tagged_thinking);

        let tool_calls = resp
            .take_tool_calls(tools_offered)?
            .map(|calls| {
                let mut ids = std::collections::HashSet::with_capacity(calls.len());
                calls
                    .into_iter()
                    .map(|call| call.into_request(&mut ids))
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?;

        let finish_reason = parse_finish_reason(&resp, tool_calls.is_some());

        let usage = resp.usage().unwrap_or_default();

        Ok(CompletionResponse {
            content,
            tool_calls,
            finish_reason,
            usage,
            thinking,
            provider_replay: None,
        })
    }

    async fn stream_events(
        &self,
        request: &CompletionRequest,
    ) -> Result<BoxStream<'_, ProviderStreamEvent>, CoreError> {
        let transport = self.transport.for_request()?;
        let url = format!("{}/api/chat", self.base_url());
        let body = self.chat_body(request, true).await?;
        let tools_offered = body.tools.is_some();
        let body_bytes = serialized_json_body(&body, "Ollama stream request")?;
        drop(body);

        let response = send_stream_start_request(
            self.authenticated(transport.client().post(&url))
                .header("Content-Type", "application/json")
                .body(body_bytes),
            super::request_timeout::for_model(&self.config, &request.model, DEFAULT_TIMEOUT_SECS),
            "Ollama stream request",
        )
        .await
        .inspect_err(|error| {
            transport.record_transport_failure(error);
        })?;

        let response = self.check_response(response).await?;

        let (tx, rx) = mpsc::channel(64);

        let stream_idle_timeout = self.config.streaming.stream_idle_timeout();
        tokio::spawn(async move {
            let parser_tx = tx.clone();
            let result = tokio::select! {
                biased;
                _ = tx.closed() => return,
                result = parse_ollama_ndjson_stream(response, parser_tx, stream_idle_timeout, tools_offered) => result,
            };
            if let Err(e) = result {
                transport.record_transport_failure(&e);
                let _ = tx.send(Err(e)).await;
            } else {
                transport.record_transport_success();
            }
        });

        let stream = futures::stream::unfold(rx, |mut rx| async {
            rx.recv().await.map(|item| (item, rx))
        });

        Ok(super::stream_chunks_to_provider_events(Box::pin(stream)))
    }

    async fn health_check(&self) -> Result<(), CoreError> {
        // Just check if Ollama is running by listing models.
        self.list_models().await?;
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn ollama_ndjson_bounds_partial_records_without_limiting_turn_length() {
    let mut buffer = Vec::new();
    let chunk = vec![b'x'; 64 * 1024];
    for _ in 0..MAX_NDJSON_RECORD_BYTES / chunk.len() {
        assert!(decode_fragment(&mut buffer, &chunk).unwrap().is_none());
    }
    for excess in [b"x".as_slice(), b"x\n"] {
        assert!(
            matches!(decode_fragment(&mut buffer, excess), Err(CoreError::Llm(message)) if message.contains("exceeds"))
        );
        assert_eq!(buffer.len(), MAX_NDJSON_RECORD_BYTES);
    }
    buffer.clear();
    for _ in 0..2 {
        assert!(decode_fragment(&mut buffer, b"{\"done\":")
            .unwrap()
            .is_none());
        assert!(
            decode_fragment(&mut buffer, b"true}\r\n")
                .unwrap()
                .unwrap()
                .done
        );
        assert!(buffer.is_empty());
    }
    assert!(
        matches!(decode_fragment(&mut buffer, b"{\"done\":\"bad payload\"}\n"),
        Err(CoreError::Llm(message)) if !message.contains("bad payload"))
    );
}

#[cfg(test)]
#[tokio::test]
async fn ollama_preflight_reuses_selected_capabilities_and_allocation_on_the_wire() {
    use futures::StreamExt;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let mut paths = HashMap::new();
        for _ in 0..11 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut line = Vec::new();
            while line.last() != Some(&b'\n') {
                line.push(socket.read_u8().await.unwrap());
            }
            let line = String::from_utf8(line).unwrap();
            let path = line.split_whitespace().nth(1).unwrap();
            *paths.entry(path.to_string()).or_insert(0) += 1;
            let body = super::test_http::read_body(&mut socket).await.unwrap();
            let request = serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default();
            let result = match path {
                "/list/api/tags" | "/a/api/tags" => json!({"models":[
                    {"name":"team/atlas:4b","capabilities":["completion","tools"]},
                    {"name":"team/atlas:latest","capabilities":["completion","vision"]},
                    {"name":"private/unknown"}
                ]}),
                "/a/api/show" | "/b/api/show" => {
                    assert_eq!(request, json!({"model":"team/atlas"}));
                    if path.starts_with("/a/") {
                        json!({"parameters":"num_ctx 16384"})
                    } else {
                        json!({"capabilities":["completion","tools"]})
                    }
                }
                "/core/api/show" => json!({"capabilities":["completion"]}),
                "/a/api/ps" | "/b/api/ps" | "/core/api/ps" => json!({"models":[
                    {"name":"team/atlas:latest","context_length":4096}
                ]}),
                "/a/api/chat" => {
                    assert_eq!(request["messages"][0]["images"], json!(["YWJj"]));
                    assert!(request.get("tools").is_none());
                    json!({"done":true,"message":{"content":"seen"}})
                }
                "/b/api/chat" => {
                    assert!(request["messages"][0].get("images").is_none());
                    assert_eq!(request["tools"][0]["function"]["name"], "get_weather");
                    json!({"done":true,"message":{"content":"text"}})
                }
                _ => panic!("unexpected Ollama request {path}"),
            };
            let body = format!("{result}\n");
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
        }
        assert_eq!(paths.len(), 10);
        assert_eq!(paths["/a/api/chat"], 2);
    });
    let make_provider = |tenant| {
        super::create_provider(ProviderConfig {
            provider_type: super::ProviderType::Ollama,
            base_url: Some(format!("http://{address}/{tenant}/v1")),
            api_key: None,
            org_id: None,
            timeout_secs: Some(3),
            streaming: Default::default(),
        })
        .unwrap()
    };
    let catalog = make_provider("list")
        .model_catalog_snapshot()
        .await
        .unwrap()
        .unwrap();
    assert!(catalog
        .descriptors
        .iter()
        .any(|row| row.id == "team/atlas:latest" && row.capabilities.vision));
    let model = "team/atlas";
    let mut message = Message::text(Role::User, "describe");
    message.parts.push(ContentPart::Image {
        media_type: "image/png".into(),
        data: "YWJj".into(),
    });
    let mut request = CompletionRequest {
        model: model.into(),
        messages: vec![message],
        tools: Some(vec![ToolDefinition {
            name: "get_weather".into(),
            description: "weather".into(),
            parameters: json!({"type":"object"}),
        }]),
        ..Default::default()
    };
    let first = make_provider("a");
    let selected = first.model_preflight(model, true).await.unwrap();
    assert_eq!(selected.native_images, Some(true));
    assert!(!selected.requires_remote_policy);
    assert!(!first.permits_client_tools(model));
    assert_eq!(selected.limits.unwrap().limits.context_tokens, Some(4096));
    assert_eq!(
        first
            .model_limits(model, true)
            .await
            .unwrap()
            .unwrap()
            .limits
            .context_tokens,
        Some(4096)
    );
    assert_eq!(first.complete(&request).await.unwrap().content, "seen");
    let mut stream = first.stream_events(&request).await.unwrap();
    assert!(
        matches!(stream.next().await, Some(ProviderStreamEvent::Chunk { chunk }) if chunk.delta == "seen")
    );
    let second = make_provider("b");
    assert_eq!(
        second
            .model_preflight(model, true)
            .await
            .unwrap()
            .native_images,
        Some(false)
    );
    assert!(second.permits_client_tools(model));
    assert!(matches!(
        second.complete(&request).await,
        Err(CoreError::InvalidInput(_))
    ));
    request.messages[0].parts.pop();
    assert_eq!(second.complete(&request).await.unwrap().content, "text");
    let core = make_provider("core");
    assert!(core.model_limits(model, true).await.unwrap().is_some());
    assert!(!core.permits_client_tools(model));
    server.await.unwrap();
    assert!(!permits_tools("molmoweb2", None));
    assert!(!permits_tools("molmoweb2:latest", None));
    assert!(permits_tools("private/molmoweb2:latest", None));
}

#[cfg(test)]
#[tokio::test]
async fn ollama_cloud_evidence_survives_aliases_and_missing_show_without_per_frame_requests() {
    use serde_json::json;
    use tokio::io::AsyncWriteExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}/tenant", listener.local_addr().unwrap());
    let vision = json!(["completion", "vision"]);
    let show = |model: &'static str| (model, 200, json!({"capabilities":vision}));
    let tags = |models: serde_json::Value| ("", 200, json!({"models":models}));
    let responses = [
        (
            "relay",
            200,
            json!({"capabilities":vision,"remote_host":"https://ollama.com"}),
        ),
        show("relay"),
        show("split"),
        tags(json!([{"name":"split:latest","remote_host":"https://ollama.com"}])),
        ("inverse", 200, json!({"remote_model":"vlm"})),
        tags(json!([{"name":"inverse","capabilities":vision}])),
        show("duplicate"),
        tags(json!([{"name":"duplicate"},{"name":"duplicate:latest","remote_model":"vlm"}])),
        show("offline"),
        ("", 503, json!({"error":"tags unavailable"})),
        show("unlisted"),
        tags(json!([{"name":"other:latest"}])),
        show("local"),
        tags(json!([{"name":"local:latest"},{"name":"local:8b","remote_model":"other"}])),
        ("old-server", 404, json!({"error":"show unavailable"})),
        tags(json!([{"name":"old-server","capabilities":vision}])),
        ("alias", 404, json!({"error":"show unavailable"})),
        tags(json!([{"name":"alias:latest","remote_model":"cloud-vlm","capabilities":vision}])),
        show("vlm:cloud"),
        show("vlm:32b-cloud"),
        show("vlm-cloud:latest"),
        ("unknown", 503, json!({"error":"unavailable"})),
        ("", 503, json!({"error":"unavailable"})),
    ];
    let models: Vec<_> = responses
        .iter()
        .map(|&(name, _, _)| name)
        .filter(|name| !name.is_empty())
        .collect();
    let server = tokio::spawn(async move {
        for (model, status, result) in responses {
            let (mut socket, _) = listener.accept().await.unwrap();
            let bytes = super::test_http::read_body(&mut socket).await.unwrap();
            if model.is_empty() {
                assert!(bytes.is_empty());
            } else {
                assert_eq!(
                    serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
                    json!({"model":model})
                );
            }
            let body = result.to_string();
            socket.write_all(format!("HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        }
    });
    let provider = OllamaProvider::new(ProviderConfig {
        provider_type: super::ProviderType::Ollama,
        base_url: Some(base_url),
        api_key: None,
        org_id: None,
        timeout_secs: Some(3),
        streaming: Default::default(),
    })
    .unwrap();
    for (index, model) in models.into_iter().enumerate() {
        if index == 1 {
            provider
                .model_info
                .lock()
                .await
                .as_mut()
                .unwrap()
                .checked_at -= Duration::from_secs(121);
        }
        for _ in 0..3 {
            let info = provider.model_preflight(model, false).await.unwrap();
            assert_eq!(info.requires_remote_policy, model != "local", "{model}");
            assert_eq!(info.native_images, Some(model != "unknown"));
            assert!(info.limits.is_none());
        }
    }
    server.await.unwrap();
}

#[cfg(test)]
#[test]
fn ollama_tags_reject_error_envelopes_and_excess_rows() {
    let parse = serde_json::from_str::<OllamaTagsResponse>;
    assert!(parse(r#"{"error":"unavailable"}"#).is_err());
    assert!(parse(r#"{"error":"partial inventory","models":[]}"#).is_err());
    assert!(parse(r#"{"models":[]}"#).unwrap().models.is_empty());
    let listing = |count| {
        let rows = r#"{"name":"x"},"#.repeat(count);
        serde_json::from_str::<OllamaTagsResponse>(&format!(
            r#"{{"models":[{rows}{{"name":"last"}}]}}"#
        ))
    };
    assert_eq!(listing(5_000).unwrap().models.len(), 5_001);
    assert!(listing(catalog_response::MAX_MODELS).is_err());
}

#[cfg(test)]
#[tokio::test]
async fn repair_native_tool_calls_survive_separate_ndjson_records_and_round_trip_ids() {
    use futures::StreamExt;
    use serde_json::json;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = ProviderConfig {
        provider_type: super::ProviderType::Ollama,
        base_url: Some(format!("http://{}", listener.local_addr().unwrap())),
        api_key: None,
        org_id: None,
        timeout_secs: Some(5),
        streaming: Default::default(),
    };
    let first = json!({"function":{"index":0,"name":"read_file","arguments":{"path":"a"}}});
    let second = json!({"id":"provider-second","function":{"index":1,"name":"read_file","arguments":r#"{"path":"b"}"#}});
    let frame = |calls: serde_json::Value, done: bool| {
        json!({"done":done,"done_reason":done.then_some("stop"),"message":{"role":"assistant","content":"","tool_calls":calls}}).to_string()
    };
    let bodies = [
        json!({"capabilities":["completion","tools"]}).to_string(),
        [frame(json!([first]), false), frame(json!([second]), true)].join("\n"),
        frame(json!([first, second]), true),
        [frame(json!([second]), false), frame(json!([second]), true)].join("\n"),
        frame(json!([second, second]), true),
        frame(json!([second]), true),
    ];
    let server = tokio::spawn(async move {
        for body in bodies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut length = 0;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).await.unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(len) = line.to_lowercase().strip_prefix("content-length:") {
                    length = len.trim().parse().unwrap();
                }
            }
            reader.read_exact(&mut vec![0; length]).await.unwrap();
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
        }
    });
    let provider = OllamaProvider::new(config.clone()).unwrap();
    let mut request = crate::agent::AgentExecutor::normal_request_for_test(
        Box::new(OllamaProvider::new(config).unwrap()),
        super::ProviderType::Ollama,
        "fixture",
        None,
    );
    request.tools = Some(vec![ToolDefinition {
        name: "read_file".into(),
        description: "Read file".into(),
        parameters: json!({"type":"object"}),
    }]);
    let mut stream = provider.stream_events(&request).await.unwrap();
    let mut deltas = Vec::new();
    let mut finish = None;
    while let Some(event) = stream.next().await {
        let ProviderStreamEvent::Chunk { chunk } = event else {
            panic!("unexpected event {event:?}");
        };
        if let Some(delta) = chunk.tool_call_delta {
            assert!(
                finish.is_none(),
                "tool call arrived after the terminal event"
            );
            deltas.push(delta);
        }
        if chunk.finish_reason.is_some() {
            finish = chunk.finish_reason;
        }
    }
    let complete = provider.complete(&request).await.unwrap();
    let mut duplicate = provider.stream_events(&request).await.unwrap();
    let mut rejected = false;
    while let Some(event) = duplicate.next().await {
        match event {
            ProviderStreamEvent::Chunk { chunk } => assert!(chunk.finish_reason.is_none()),
            ProviderStreamEvent::RecoverableError { message, .. } => {
                rejected = message.contains("duplicate tool call IDs")
            }
            _ => panic!("unexpected duplicate-call event"),
        }
    }
    assert!(rejected);
    assert!(
        matches!(provider.complete(&request).await, Err(CoreError::StreamIncomplete(message)) if message.contains("duplicate tool call IDs"))
    );
    request.tools = None;
    assert!(
        matches!(provider.complete(&request).await, Err(CoreError::Llm(message)) if message.contains("no tools were offered"))
    );
    server.await.unwrap();
    assert_eq!(finish, Some(FinishReason::ToolCalls));
    assert_eq!(complete.finish_reason, FinishReason::ToolCalls);
    let calls = complete.tool_calls.unwrap();
    assert_eq!(deltas.len(), 2);
    assert_eq!(calls.len(), 2);
    assert_ne!(deltas[0].id, deltas[1].id);
    assert_ne!(
        deltas[0].id, calls[0].id,
        "legacy ids must also distinguish separate turns"
    );
    for (i, path) in ["a", "b"].iter().enumerate() {
        assert_eq!(deltas[i].index, Some(i as u32));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&deltas[i].arguments_delta).unwrap(),
            json!({"path":path})
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&calls[i].arguments).unwrap(),
            json!({"path":path})
        );
    }
    assert_eq!(calls[1].id, "provider-second");
    assert_eq!(deltas[1].id, calls[1].id);
    let mut follow_up = request;
    let mut assistant = Message::text(Role::Assistant, "");
    assistant.tool_calls = Some(calls.clone());
    follow_up.messages.push(assistant);
    for call in &calls {
        follow_up
            .messages
            .push(Message::text_with_name(Role::Tool, "ok", &call.id));
    }
    let history =
        serde_json::to_value(provider.chat_body(&follow_up, false).await.unwrap()).unwrap();
    let messages = history["messages"].as_array().unwrap();
    for (i, call) in calls.iter().enumerate() {
        assert_eq!(messages[messages.len() - 3]["tool_calls"][i]["id"], call.id);
        assert_eq!(messages[messages.len() - 2 + i]["tool_call_id"], call.id);
        assert_eq!(messages[messages.len() - 2 + i]["tool_name"], "read_file");
    }
}

#[cfg(test)]
#[test]
fn incomplete_ollama_turns_do_not_become_successful_tool_batches() {
    for (done, reason, calls, expected) in [
        (false, "stop", true, FinishReason::ProtocolIncomplete),
        (true, "stop", false, FinishReason::Stop),
        (true, "length", true, FinishReason::Length),
        (true, "tool_calls", false, FinishReason::MalformedToolCall),
        (true, "tool_calls", true, FinishReason::ToolCalls),
    ] {
        let response =
            serde_json::from_value(serde_json::json!({"done":done,"done_reason":reason})).unwrap();
        assert_eq!(parse_finish_reason(&response, calls), expected);
    }
}

#[cfg(test)]
#[tokio::test]
async fn cold_local_context_and_manual_thinking_are_scoped_to_the_http_endpoint() {
    use super::{ProviderType, ReasoningEffort};
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let mut loaded = false;
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            let path = line.split_whitespace().nth(1).unwrap().to_owned();
            let mut length = 0;
            loop {
                line.clear();
                reader.read_line(&mut line).await.unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).await.unwrap();
            let result = match path.as_str() {
                "/one/api/ps" if !loaded => serde_json::json!({"models":[]}),
                "/one/api/ps" => {
                    serde_json::json!({"models":[{"name":"tenant/vision:latest","context_length":4096}]})
                }
                "/two/api/ps" => {
                    serde_json::json!({"models":[{"name":"tenant/vision:latest","context_length":32768}]})
                }
                "/one/api/show" => {
                    let show: serde_json::Value = serde_json::from_slice(&body).unwrap();
                    if show["model"] == "configured" {
                        serde_json::json!({"serving_context_length":12288, "parameters":"num_ctx 16384",
                            "model_info":{"other.context_length":262144}})
                    } else {
                        serde_json::json!({"capabilities":["thinking"],"model_info":{"other.context_length":262144}})
                    }
                }
                "/one/api/chat" => {
                    let load: serde_json::Value = serde_json::from_slice(&body).unwrap();
                    assert_eq!(
                        load,
                        serde_json::json!({"model":"tenant/vision","stream":false})
                    );
                    loaded = true;
                    serde_json::json!({"done":true,"done_reason":"load"})
                }
                _ => panic!("unexpected path {path}"),
            };
            let body = result.to_string();
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
        }
    });
    let config = ProviderConfig {
        provider_type: ProviderType::Ollama,
        base_url: Some(format!("http://{address}/one/v1")),
        api_key: None,
        org_id: None,
        timeout_secs: Some(3),
        streaming: Default::default(),
    };
    let local = OllamaProvider::new(config.clone()).unwrap();
    assert_eq!(
        local.context_capacity("configured", true).await.unwrap(),
        Some(12288)
    );
    let model = "tenant/vision";
    assert!(local.model_limits(model, false).await.unwrap().is_none());
    let reasoning = local
        .model_info(model, ModelLookup::Context)
        .await
        .reasoning_capability()
        .unwrap();
    assert!(reasoning.effort_levels.is_empty());
    assert!(reasoning.default_enabled.is_none());
    let first = local.model_limits(model, true).await.unwrap().unwrap();
    let other = OllamaProvider::new(ProviderConfig {
        base_url: Some(format!("http://{address}/two/api")),
        ..config
    })
    .unwrap();
    let second = other.model_limits(model, false).await.unwrap().unwrap();
    assert_eq!(
        (first.limits.context_tokens, second.limits.context_tokens),
        (Some(4096), Some(32768))
    );
    assert_ne!(first.endpoint_id, second.endpoint_id);
    let mut request = CompletionRequest {
        model: model.into(),
        ..Default::default()
    };
    for (setting, expected) in [
        ("Deep", serde_json::json!("Deep")),
        ("false", serde_json::json!(false)),
    ] {
        request.reasoning_effort = Some(ReasoningEffort::Manual {
            provider: ProviderType::Ollama,
            endpoint_id: first.endpoint_id.clone(),
            model: model.into(),
            value: setting.into(),
        });
        assert_eq!(
            serde_json::to_value(local.chat_body(&request, false).await.unwrap()).unwrap()["think"],
            expected
        );
        assert!(other
            .chat_body(&request, false)
            .await
            .unwrap()
            .think
            .is_none());
    }
    server.abort();
}

#[cfg(test)]
#[tokio::test]
async fn ollama_selected_model_uses_declared_typed_thinking_on_the_wire() {
    use super::{ProviderType, ReasoningEffort};
    use futures::StreamExt;
    use serde_json::json;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = ProviderConfig {
        provider_type: ProviderType::Ollama,
        base_url: Some(format!(
            "http://{}/tenant/inference",
            listener.local_addr().unwrap()
        )),
        api_key: Some("fixture-ollama-key".into()),
        org_id: None,
        timeout_secs: None,
        streaming: Default::default(),
    };
    let server = tokio::spawn(async move {
        let mut efforts = [Some(json!(false)), Some(json!("Deep")), None].into_iter();
        for _ in 0..7 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            let path = line
                .split_whitespace()
                .nth(1)
                .unwrap()
                .strip_prefix("/tenant/inference")
                .unwrap()
                .to_owned();
            let mut length = 0;
            let mut authenticated = false;
            loop {
                line.clear();
                reader.read_line(&mut line).await.unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                authenticated |= line
                    .trim()
                    .eq_ignore_ascii_case("authorization: Bearer fixture-ollama-key");
            }
            assert!(authenticated);
            let mut body = vec![0; length];
            reader.read_exact(&mut body).await.unwrap();
            let request = serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default();
            let response = match path.as_str() {
                "/api/tags" => {
                    json!({"models":[
                        {"name":"my-local:latest","digest":"new"},
                        {"name":"other:latest","capabilities":["completion","tools"]},
                        {"name":"vision:4b","capabilities":["completion","vision","audio"]},
                        {"name":"unknown:latest"},
                        {"name":"decision-only","capabilities":["decision","vision"]},
                        {"name":"vectors","capabilities":["embedding"]},
                        {"name":"voice","capabilities":["speech"]},
                        {"name":"art","capabilities":["image"]}
                    ]})
                }
                "/api/show" => {
                    assert_eq!(request["model"], "my-local:latest");
                    json!({"thinking":{"values":[false,true,"Deep"],"default":true},"parameters":"num_ctx 8192",
                           "capabilities":["completion","vision","tools","thinking"],
                           "model_info":{"test.context_length":131072}})
                }
                "/api/ps" => json!({"models":[{"name":"other:latest","context_length":65536},
                                               {"name":"my-local:latest","context_length":4096}]}),
                "/api/chat" => {
                    let expected = efforts.next().unwrap();
                    assert_eq!(request.get("think"), expected.as_ref());
                    if request["stream"] == true {
                        let records = [
                            json!({"message":{"content":"<thi"},"done":false}),
                            json!({"message":{"content":"nk>思考</th"},"done":false}),
                            json!({"message":{"content":"ink>回答<thi"},"done":true,"prompt_eval_count":801,"eval_count":7}),
                        ];
                        let body = records
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join("\n");
                        let split = body.find('思').unwrap() + 1;
                        socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).await.unwrap();
                        socket.write_all(&body.as_bytes()[..split]).await.unwrap();
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        socket.write_all(&body.as_bytes()[split..]).await.unwrap();
                        continue;
                    }
                    if expected.is_none() {
                        assert_eq!(request["messages"][1]["thinking"], "thought");
                        assert_eq!(
                            request["messages"][1]["tool_calls"][0]["function"]["name"],
                            "get_weather"
                        );
                        assert_eq!(request["messages"][2]["tool_name"], "get_weather");
                        json!({"message":{"role":"assistant","content":"</think>前<think>秘密</think>后<"},"done":true})
                    } else {
                        json!({"message":{"role":"assistant","content":"answer","thinking":"thought"},"done":true,
                               "prompt_eval_count":800, "prompt_eval_cached_count":300, "eval_count":70})
                    }
                }
                _ => panic!("unexpected path {path}"),
            };
            let body = format!("{response}\n");
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        }
    });
    let provider = OllamaProvider::new(config.clone()).unwrap();
    *provider.model_info.lock().await = Some(CachedModelInfo {
        model: "my-local".into(),
        digest: Some("old".into()),
        checked_at: std::time::Instant::now(),
        tags_checked: false,
        info: OllamaModelInfo::default(),
    });
    let snapshot = provider
        .discover_picker_catalog(Some("my-local"))
        .await
        .unwrap()
        .unwrap();
    let descriptor = |id| {
        snapshot
            .descriptors
            .iter()
            .find(|row| row.id == id)
            .unwrap()
    };
    let selected = descriptor("my-local");
    let cap = selected.capabilities.reasoning.as_ref().unwrap();
    assert_eq!(selected.limits.context_tokens, Some(4096));
    for (id, vision, tools) in [
        ("my-local", true, true),
        ("other:latest", false, true),
        ("vision:4b", true, false),
    ] {
        let descriptor = descriptor(id);
        assert_eq!(descriptor.capabilities.vision, vision);
        assert_eq!(descriptor.capabilities.tool_calling, tools);
        assert!(!descriptor.capabilities.audio_input);
        let entry = snapshot.models.iter().find(|row| row.id == id).unwrap();
        assert_eq!(entry.capabilities.as_ref().unwrap().vision, Some(vision));
        assert_eq!(entry.supports_tools, Some(tools));
        assert_eq!(entry.modalities.iter().any(|m| m == "image"), vision);
    }
    assert!(snapshot.models.iter().any(|row| row.id == "unknown:latest"));
    for id in ["decision-only", "vectors", "voice", "art"] {
        assert!(!snapshot.models.iter().any(|row| row.id == id));
        assert!(!snapshot.descriptors.iter().any(|row| row.id == id));
    }
    let limits = provider
        .model_limits("my-local", true)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(limits.limits.context_tokens, Some(4096));
    assert_eq!(cap.effort_levels, ["none", "on", "Deep"]);
    assert_eq!(cap.default_effort.as_deref(), Some("on"));
    assert!(snapshot
        .descriptors
        .iter()
        .find(|row| row.id == "other:latest")
        .unwrap()
        .capabilities
        .reasoning
        .is_none());
    let request = |effort| {
        crate::agent::AgentExecutor::normal_request_for_test(
            Box::new(OllamaProvider::new(config.clone()).unwrap()),
            ProviderType::Ollama,
            "my-local",
            effort,
        )
    };
    assert!(provider
        .complete(&request(Some(ReasoningEffort::High)))
        .await
        .is_err());
    let off = provider
        .complete(&request(Some(ReasoningEffort::None)))
        .await
        .unwrap();
    assert_eq!(off.content, "answer");
    assert_eq!(off.usage.prompt_tokens, 800);
    assert_eq!(off.usage.total_tokens, 870);
    assert_eq!(off.usage.cache_read_tokens, Some(300));
    assert_eq!(off.thinking.as_deref(), Some("thought"));
    let custom = request(ReasoningEffort::from_provider_wire(
        ProviderType::Ollama,
        config.base_url.as_deref(),
        "Deep",
    ));
    let mut stream = provider.stream_events(&custom).await.unwrap();
    let (mut answer, mut thinking, mut usage) = (String::new(), String::new(), None);
    while let Some(event) = stream.next().await {
        match event {
            ProviderStreamEvent::Chunk { chunk } => {
                answer.push_str(&chunk.delta);
                thinking.push_str(chunk.thinking_delta.as_deref().unwrap_or_default());
                if chunk.finish_reason.is_some() {
                    usage = chunk.usage;
                } else {
                    assert!(chunk.usage.is_none());
                }
            }
            other => panic!("Unexpected stream event {other:?}"),
        }
    }
    assert_eq!((answer.as_str(), thinking.as_str()), ("回答<thi", "思考"));
    assert_eq!(usage.unwrap().total_tokens, 808);
    let mut follow_up = request(None);
    let route = provider.route_snapshot(&follow_up);
    let calls = vec![ToolCallRequest {
        id: "call_0".into(),
        name: "get_weather".into(),
        arguments: "{}".into(),
        thought_signature: None,
    }];
    let turn = super::provider_turn::ProviderTurnEnvelope::capture(
        "turn",
        "sample",
        route.clone(),
        "answer",
        Some("thought"),
        Some("thought"),
        calls.clone(),
        true,
    );
    assert!(turn.authorizes_tool_dispatch());
    let mut assistant = Message::text(Role::Assistant, "answer");
    assistant.tool_calls = Some(calls);
    assistant.reasoning_content = Some("thought".into());
    assistant.set_provider_turn(turn);
    follow_up.messages.extend([
        assistant,
        Message::text_with_name(Role::Tool, "sunny", "call_0"),
    ]);
    let mut foreign = config.clone();
    foreign.base_url = Some("http://another-instance:11434".into());
    let other = OllamaProvider::new(foreign).unwrap();
    let foreign_body = other.chat_body(&follow_up, false).await.unwrap();
    assert!(foreign_body.messages[1].thinking.is_none());
    let mut foreign_route = route;
    foreign_route.provider_family = "custom".into();
    foreign_route.replay_policy = ReasoningReplayPolicy::Unknown;
    let projected = super::reasoning_replay::prepare_provider_replay_history(
        &follow_up.messages,
        &foreign_route,
    );
    assert!(projected
        .messages
        .iter()
        .all(|message| message.reasoning_content.is_none()));
    let reply = provider.complete(&follow_up).await.unwrap();
    assert_eq!(reply.content, "</think>前后<");
    assert_eq!(reply.thinking.as_deref(), Some("秘密"));
    server.await.unwrap();
    let verified = crate::model_choices::catalog_after_connection_probe(
        &provider,
        "ollama",
        config.base_url.as_deref(),
        "my-local",
    )
    .await;
    assert!(verified.capability_probe_succeeded && !verified.live_discovery_succeeded);
    assert!(verified.models.iter().any(|row| row.id == "my-local"));
}
