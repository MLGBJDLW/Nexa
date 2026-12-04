//! Ollama LLM provider (local).
//!
//! Communicates with a local Ollama server using its native `/api/chat` endpoint.
//! Streaming uses NDJSON (newline-delimited JSON), not SSE.
//! Message format is similar to OpenAI but with Ollama-specific response fields.

use async_trait::async_trait;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::sync::mpsc;

use super::provider_turn::{ProviderReplayPayload, RouteSnapshot};
use super::reasoning_profile::ReasoningReplayPolicy;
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
    images: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<OllamaToolCallOut>>,
}

#[derive(Serialize)]
struct OllamaToolCallOut {
    function: OllamaFunctionOut,
}

#[derive(Serialize)]
struct OllamaFunctionOut {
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
}

#[derive(Deserialize)]
struct OllamaResponseMessage {
    #[serde(rename = "role")]
    _role: Option<String>,
    content: Option<String>,
    thinking: Option<String>,
    tool_calls: Option<Vec<OllamaToolCallIn>>,
}

#[derive(Deserialize)]
struct OllamaToolCallIn {
    function: OllamaFunctionIn,
}

#[derive(Deserialize)]
struct OllamaFunctionIn {
    name: String,
    arguments: serde_json::Value,
}

#[derive(Deserialize)]
struct OllamaTagsResponse {
    models: Option<Vec<OllamaModelEntry>>,
}

#[derive(Deserialize)]
struct OllamaModelEntry {
    name: String,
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

struct CachedThinkingControls {
    model: String,
    checked_at: std::time::Instant,
    controls: Option<OllamaThinkingControls>,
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

#[derive(Deserialize)]
struct OllamaErrorResponse {
    error: String,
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
                .map(|tc| {
                    let args: serde_json::Value =
                        serde_json::from_str(&tc.arguments).unwrap_or(serde_json::Value::Null);
                    OllamaToolCallOut {
                        function: OllamaFunctionOut {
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
                parameters: t.parameters.clone(),
            },
        })
        .collect()
}

fn build_request_body(
    request: &CompletionRequest,
    stream: bool,
    route: &RouteSnapshot,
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

    let mut tool_names = std::collections::HashMap::new();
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
        tools: request.tools.as_ref().map(|t| convert_tools(t)),
        stream,
        think: None,
        options,
    }
}

/// Extracts `<think>...</think>` blocks from content.
/// Returns `(thinking_text, remaining_content)`.
fn extract_think_blocks(content: &str) -> (Option<String>, String) {
    let mut thinking_parts = Vec::new();
    let mut remaining = content.to_string();

    while let Some(start) = remaining.find("<think>") {
        if let Some(end) = remaining.find("</think>") {
            let think_content = remaining[start + 7..end].trim().to_string();
            if !think_content.is_empty() {
                thinking_parts.push(think_content);
            }
            remaining = format!("{}{}", &remaining[..start], &remaining[end + 8..]);
        } else {
            break; // Unclosed tag — leave as-is
        }
    }

    let thinking = if thinking_parts.is_empty() {
        None
    } else {
        Some(thinking_parts.join("\n\n"))
    };

    (thinking, remaining.trim().to_string())
}

fn parse_finish_reason(resp: &OllamaResponse) -> FinishReason {
    if let Some(ref reason) = resp.done_reason {
        match reason.as_str() {
            "stop" => return FinishReason::Stop,
            "length" => return FinishReason::Length,
            other => return FinishReason::Unknown(other.to_string()),
        }
    }
    // If there are tool calls, the stop reason is tool_calls.
    if let Some(ref msg) = resp.message {
        if msg.tool_calls.is_some() {
            return FinishReason::ToolCalls;
        }
    }
    if resp.done {
        FinishReason::Stop
    } else {
        FinishReason::ProtocolIncomplete
    }
}

// ---------------------------------------------------------------------------
// NDJSON stream parser
// ---------------------------------------------------------------------------

/// Parse Ollama's NDJSON streaming response.
///
/// Each line is a complete JSON object. The stream ends when `done: true` is received.
async fn parse_ollama_ndjson_stream(
    response: reqwest::Response,
    tx: mpsc::Sender<Result<StreamChunk, CoreError>>,
    stream_idle_timeout: Duration,
) -> Result<(), CoreError> {
    let mut byte_stream = response.bytes_stream();
    let mut buffer = String::new();
    let mut in_think_block = false;
    // Buffer for detecting `<think>` / `</think>` tags that may be split across chunks.
    let mut tag_buffer = String::new();

    while let Some(chunk_result) = next_stream_item_with_idle_timeout(
        &mut byte_stream,
        stream_idle_timeout,
        "Ollama NDJSON stream",
    )
    .await?
    {
        let chunk = chunk_result.map_err(|e| {
            CoreError::TransientLlm(format!(
                "Stream read error: {}",
                super::transport::describe_http_error(&e)
            ))
        })?;
        let text = std::str::from_utf8(&chunk)
            .map_err(|e| CoreError::Llm(format!("Invalid UTF-8 in stream: {e}")))?;
        buffer.push_str(text);

        // Process complete lines.
        while let Some(newline_pos) = buffer.find('\n') {
            let line = buffer[..newline_pos].trim().to_string();
            buffer = buffer[newline_pos + 1..].to_string();

            if line.is_empty() {
                continue;
            }

            let resp: OllamaResponse = match serde_json::from_str(&line) {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx
                        .send(Err(CoreError::Llm(format!("NDJSON parse error: {e}"))))
                        .await;
                    continue;
                }
            };

            let raw_delta = resp
                .message
                .as_ref()
                .and_then(|m| m.content.clone())
                .unwrap_or_default();

            // ── Think-block state machine ──────────────────────────
            // Accumulate into tag_buffer so we can detect tags split
            // across NDJSON lines.
            let mut delta = String::new();
            let mut thinking_delta = resp
                .message
                .as_ref()
                .and_then(|m| m.thinking.clone())
                .filter(|s| !s.is_empty());

            tag_buffer.push_str(&raw_delta);

            loop {
                if in_think_block {
                    if let Some(end_pos) = tag_buffer.find("</think>") {
                        // Everything before the closing tag is thinking.
                        let think_part = &tag_buffer[..end_pos];
                        if !think_part.is_empty() {
                            thinking_delta
                                .get_or_insert_with(String::new)
                                .push_str(think_part);
                        }
                        tag_buffer = tag_buffer[end_pos + 8..].to_string();
                        in_think_block = false;
                        // Continue loop – remaining text may contain another <think>.
                    } else {
                        // Still inside think block; emit entire buffer as thinking.
                        if !tag_buffer.is_empty() {
                            thinking_delta
                                .get_or_insert_with(String::new)
                                .push_str(&tag_buffer);
                            tag_buffer.clear();
                        }
                        break;
                    }
                } else if let Some(start_pos) = tag_buffer.find("<think>") {
                    // Text before the tag is normal content.
                    let before = &tag_buffer[..start_pos];
                    if !before.is_empty() {
                        delta.push_str(before);
                    }
                    tag_buffer = tag_buffer[start_pos + 7..].to_string();
                    in_think_block = true;
                    // Continue loop – the rest may contain </think>.
                } else {
                    // No opening tag; emit as normal content.
                    delta.push_str(&tag_buffer);
                    tag_buffer.clear();
                    break;
                }
            }

            let (finish_reason, usage) = if resp.done {
                let reason = parse_finish_reason(&resp);
                let prompt_tokens = resp.prompt_eval_count.unwrap_or(0);
                let completion_tokens = resp.eval_count.unwrap_or(0);
                (
                    Some(reason),
                    Some(Usage {
                        prompt_tokens,
                        completion_tokens,
                        total_tokens: prompt_tokens + completion_tokens,
                        thinking_tokens: None,
                        tool_prompt_tokens: None,
                        cache_read_tokens: None,
                        cache_miss_tokens: None,
                        cache_creation_tokens: None,
                        provider_raw: None,
                    }),
                )
            } else {
                (None, None)
            };

            let chunk = StreamChunk {
                delta,
                tool_call_delta: None,
                finish_reason,
                usage,
                thinking_delta,
            };

            if tx.send(Ok(chunk)).await.is_err() {
                return Ok(());
            }

            if let Some(tool_calls) = resp.message.as_ref().and_then(|m| m.tool_calls.as_ref()) {
                for (index, tc) in tool_calls.iter().enumerate() {
                    let tc_chunk = StreamChunk {
                        delta: String::new(),
                        tool_call_delta: Some(ToolCallDelta {
                            id: format!("call_{index}"),
                            name: Some(tc.function.name.clone()),
                            arguments_delta: serde_json::to_string(&tc.function.arguments)
                                .unwrap_or_default()
                                .into(),
                            index: Some(index as u32),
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
    thinking: tokio::sync::Mutex<Option<CachedThinkingControls>>,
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
            thinking: Default::default(),
        })
    }

    fn base_url(&self) -> &str {
        self.config
            .base_url
            .as_deref()
            .unwrap_or(DEFAULT_BASE_URL)
            .trim_end_matches('/')
    }

    async fn thinking_controls(&self, model: &str) -> Option<OllamaThinkingControls> {
        let mut cached = self.thinking.lock().await;
        if let Some(entry) = &*cached {
            if entry.model.strip_suffix(":latest").unwrap_or(&entry.model)
                == model.strip_suffix(":latest").unwrap_or(model)
                && entry.checked_at.elapsed() < Duration::from_secs(120)
            {
                return entry.controls.clone();
            }
        }
        #[derive(Deserialize)]
        struct Show {
            thinking: Option<OllamaThinkingControls>,
        }
        let response = self
            .transport
            .for_request()
            .ok()?
            .client()
            .post(format!("{}/api/show", self.base_url()))
            .timeout(Duration::from_secs(3))
            .json(&serde_json::json!({"model": model}))
            .send()
            .await
            .ok()?;
        let controls = response
            .error_for_status()
            .ok()?
            .json::<Show>()
            .await
            .ok()?
            .thinking;
        *cached = Some(CachedThinkingControls {
            model: model.into(),
            checked_at: std::time::Instant::now(),
            controls: controls.clone(),
        });
        controls
    }

    async fn chat_body(
        &self,
        request: &CompletionRequest,
        stream: bool,
    ) -> Result<OllamaRequest, CoreError> {
        let mut body = build_request_body(request, stream, &self.route_snapshot(request));
        if let Some(effort) = &request.reasoning_effort {
            let key = effort.to_string();
            body.think = Some(
                self.thinking_controls(&request.model)
                    .await
                    .and_then(|controls| {
                        controls.values.into_iter().find(|value| value.key() == key)
                    })
                    .ok_or_else(|| effort.unavailable(&request.model))?,
            );
        }
        Ok(body)
    }

    async fn check_response(
        &self,
        response: reqwest::Response,
    ) -> Result<reqwest::Response, CoreError> {
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }

        if status.as_u16() == 429 {
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(60);
            return Err(CoreError::RateLimited {
                retry_after_secs: retry_after,
            });
        }

        let body = response.text().await.unwrap_or_default();
        let message = serde_json::from_str::<OllamaErrorResponse>(&body)
            .map(|e| e.error)
            .unwrap_or_else(|_| format!("HTTP {status}: {body}"));

        if status.is_server_error() {
            Err(CoreError::ProviderUnavailable {
                status: status.as_u16(),
                message,
            })
        } else {
            Err(CoreError::Llm(message))
        }
    }
}

#[async_trait]
impl LlmProvider for OllamaProvider {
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
        let mut ids = self.list_models().await?;
        // /api/show returns templates and model metadata as well. Query the
        // chosen model only, and never mark an unlisted model as verified.
        let listed = selected
            .and_then(|value| {
                ids.iter().find(|id| id.as_str() == value).or_else(|| {
                    ids.iter()
                        .find(|id| id.strip_suffix(":latest") == Some(value))
                })
            })
            .cloned();
        let controls = match listed.as_deref() {
            Some(id) => self.thinking_controls(id).await,
            None => None,
        };
        // Ollama resolves an untagged name to :latest. Preserve the saved
        // spelling as the selected row so both clients can restore its options.
        if let (Some(listed), Some(selected)) = (listed.as_deref(), selected) {
            if listed != selected {
                if let Some(id) = ids.iter_mut().find(|id| id.as_str() == listed) {
                    *id = selected.to_owned();
                }
            }
        }
        let mut catalog = crate::provider_catalog::build_effective_model_catalog(
            "ollama",
            self.config.base_url.as_deref(),
            Some(ids),
            None,
            chrono::Utc::now().to_rfc3339(),
        );
        if let (Some(id), Some(controls)) = (selected, controls) {
            let capability = controls.capability();
            if let Some(descriptor) = catalog.descriptors.iter_mut().find(|row| row.id == id) {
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
        let transport = self.transport.for_request()?;
        let url = format!("{}/api/tags", self.base_url());

        let response = with_request_timeout(transport.client().get(&url), self.request_timeout)
            .send()
            .await
            .map_err(|e| {
                CoreError::Llm(format!(
                    "Request failed: {}",
                    super::transport::describe_http_error(&e)
                ))
            })?;

        let response = self.check_response(response).await?;

        let resp: OllamaTagsResponse = response.json().await.map_err(|e| {
            CoreError::Llm(format!(
                "Failed to parse tags response: {}",
                super::transport::describe_http_error(&e)
            ))
        })?;

        Ok(resp
            .models
            .unwrap_or_default()
            .into_iter()
            .map(|m| m.name)
            .collect())
    }

    async fn complete(&self, request: &CompletionRequest) -> Result<CompletionResponse, CoreError> {
        let transport = self.transport.for_request()?;
        let url = format!("{}/api/chat", self.base_url());
        let body = self.chat_body(request, false).await?;
        let body_bytes = serialized_json_body(&body, "Ollama completion request")?;

        let response = with_request_timeout(
            transport
                .client()
                .post(&url)
                .header("Content-Type", "application/json")
                .body(body_bytes),
            super::request_timeout::for_model(&self.config, &request.model, DEFAULT_TIMEOUT_SECS),
        )
        .send()
        .await
        .map_err(|e| super::transport::classify_http_error(&e, "Request failed"))?;

        let response = self.check_response(response).await?;

        let resp: OllamaResponse = response
            .json()
            .await
            .map_err(|e| super::transport::classify_http_error(&e, "Failed to parse response"))?;

        let raw_content = resp
            .message
            .as_ref()
            .and_then(|m| m.content.clone())
            .unwrap_or_default();

        let (tagged_thinking, content) = extract_think_blocks(&raw_content);
        let thinking = resp
            .message
            .as_ref()
            .and_then(|m| m.thinking.clone())
            .filter(|s| !s.is_empty())
            .or(tagged_thinking);

        let tool_calls = resp
            .message
            .as_ref()
            .and_then(|m| m.tool_calls.as_ref())
            .map(|tcs| {
                tcs.iter()
                    .enumerate()
                    .map(|(i, tc)| ToolCallRequest {
                        id: format!("call_{i}"),
                        name: tc.function.name.clone(),
                        arguments: serde_json::to_string(&tc.function.arguments)
                            .unwrap_or_default(),
                        thought_signature: None,
                    })
                    .collect()
            });

        let finish_reason = parse_finish_reason(&resp);

        let prompt_tokens = resp.prompt_eval_count.unwrap_or(0);
        let completion_tokens = resp.eval_count.unwrap_or(0);
        let usage = Usage {
            prompt_tokens,
            completion_tokens,
            total_tokens: prompt_tokens + completion_tokens,
            thinking_tokens: None,
            tool_prompt_tokens: None,
            cache_read_tokens: None,
            cache_miss_tokens: None,
            cache_creation_tokens: None,
            provider_raw: None,
        };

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
        let body_bytes = serialized_json_body(&body, "Ollama stream request")?;

        let response = send_stream_start_request(
            transport
                .client()
                .post(&url)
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
                result = parse_ollama_ndjson_stream(response, parser_tx, stream_idle_timeout) => result,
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
#[tokio::test]
async fn ollama_selected_model_uses_declared_typed_thinking_on_the_wire() {
    use super::{ProviderType, ReasoningEffort};
    use futures::StreamExt;
    use serde_json::json;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = ProviderConfig {
        provider_type: ProviderType::Ollama,
        base_url: Some(format!("http://{}", listener.local_addr().unwrap())),
        api_key: None,
        org_id: None,
        timeout_secs: None,
        streaming: Default::default(),
    };
    let server = tokio::spawn(async move {
        for (path, expected) in [
            ("/api/tags", None),
            ("/api/show", None),
            ("/api/chat", Some(json!(false))),
            ("/api/chat", Some(json!("Deep"))),
            ("/api/chat", None),
        ] {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            assert_eq!(line.split_whitespace().nth(1), Some(path));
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
            let request = serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default();
            let response = match path {
                "/api/tags" => {
                    json!({"models":[{"name":"my-local:latest"},{"name":"other:latest"}]})
                }
                "/api/show" => {
                    assert_eq!(request["model"], "my-local:latest");
                    json!({"thinking":{"values":[false,true,"Deep"],"default":true}})
                }
                _ => {
                    assert_eq!(request.get("think"), expected.as_ref());
                    if expected.is_none() {
                        assert_eq!(request["messages"][1]["thinking"], "thought");
                        assert_eq!(
                            request["messages"][1]["tool_calls"][0]["function"]["name"],
                            "get_weather"
                        );
                        assert_eq!(request["messages"][2]["tool_name"], "get_weather");
                    }
                    json!({"message":{"role":"assistant","content":"answer","thinking":"thought"},"done":true})
                }
            };
            let body = format!("{response}\n");
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        }
    });
    let provider = OllamaProvider::new(config.clone()).unwrap();
    let snapshot = provider
        .discover_picker_catalog(Some("my-local"))
        .await
        .unwrap()
        .unwrap();
    let cap = snapshot
        .descriptors
        .iter()
        .find(|row| row.id == "my-local")
        .unwrap()
        .capabilities
        .reasoning
        .as_ref()
        .unwrap();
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
    assert_eq!(off.thinking.as_deref(), Some("thought"));
    let custom = request(ReasoningEffort::from_provider_wire(
        ProviderType::Ollama,
        config.base_url.as_deref(),
        "Deep",
    ));
    let mut stream = provider.stream_events(&custom).await.unwrap();
    assert!(
        matches!(stream.next().await, Some(ProviderStreamEvent::Chunk { chunk }) if chunk.delta == "answer" && chunk.thinking_delta.as_deref() == Some("thought"))
    );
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
    provider.complete(&follow_up).await.unwrap();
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
