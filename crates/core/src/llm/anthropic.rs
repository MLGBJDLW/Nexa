//! Anthropic Claude LLM provider.
//!
//! Implements the Anthropic Messages API which has a different format from
//! OpenAI: system prompts are top-level, tool schemas use `input_schema`,
//! and streaming uses named SSE events.

use async_trait::async_trait;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;
use tokio::sync::mpsc;
use tracing::{error, info};

use super::model_contract::resolve_model_contract;
#[cfg(test)]
use super::reasoning_profile::resolve_reasoning_profile;
use super::reasoning_profile::ReasoningApiStyle;
use super::transport::{shared_http_transport, HttpTransport};
use super::{
    configured_request_timeout, next_stream_item_with_idle_timeout, send_stream_start_request,
    serialized_json_body, with_request_timeout, CompletionRequest, CompletionResponse, ContentPart,
    FinishReason, LlmProvider, Message, ProviderConfig, ProviderStreamEvent, ReasoningEffort, Role,
    StreamChunk, ToolCallDelta, ToolCallRequest, ToolDefinition, Usage,
};
use crate::conversation::memory::estimate_tokens;
use crate::error::CoreError;
use std::sync::Arc;

#[path = "anthropic_sonnet55.rs"]
mod sonnet55;

const DEFAULT_BASE_URL: &str = "https://api.anthropic.com/v1";
const ANTHROPIC_VERSION: &str = "2023-06-01";
const DEFAULT_TIMEOUT_SECS: u64 = 300;
const MAX_CACHE_BREAKPOINTS: usize = 4;

// ---------------------------------------------------------------------------
// Anthropic API wire types — request
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
struct AnthropicThinking {
    r#type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    budget_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    block_binding: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    display: Option<&'static str>,
}

#[derive(Debug, Serialize)]
struct AnthropicOutputConfig {
    effort: String,
}

/// Anthropic `tool_choice`. We only emit `{"type":"auto", ...}` with an
/// explicit parallel-tool-use toggle; other variants (`any`/`tool`/`none`)
/// are not needed by any caller yet.
#[derive(Serialize)]
struct AnthropicToolChoice {
    r#type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    disable_parallel_tool_use: Option<bool>,
}

#[derive(Clone, Serialize)]
struct CacheControl {
    r#type: String,
}

#[derive(Serialize)]
struct AnthropicSystemBlock {
    r#type: String,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    cache_control: Option<CacheControl>,
}

#[derive(Serialize)]
struct AnthropicRequest {
    model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    speed: Option<crate::model_catalog::ServiceTier>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    system: Option<Vec<AnthropicSystemBlock>>,
    messages: Vec<AnthropicMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_choice: Option<AnthropicToolChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop_sequences: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking: Option<AnthropicThinking>,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_config: Option<AnthropicOutputConfig>,
}

#[derive(Serialize)]
struct AnthropicMessage {
    role: String,
    content: AnthropicContent,
    #[serde(skip)]
    replay_prefix: Option<String>,
}

/// Anthropic content can be a plain string or an array of content blocks.
#[derive(Serialize)]
#[serde(untagged)]
enum AnthropicContent {
    Text(String),
    Blocks(Vec<AnthropicContentBlock>),
    RawBlocks(Vec<serde_json::Value>),
}

#[derive(Serialize)]
#[serde(tag = "type")]
#[serde(rename_all = "snake_case")]
enum AnthropicContentBlock {
    Thinking {
        thinking: String,
        signature: String,
    },
    RedactedThinking {
        data: String,
    },
    Text {
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        cache_control: Option<CacheControl>,
    },
    Image {
        source: AnthropicImageSource,
    },
    Document {
        source: AnthropicImageSource,
        title: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: serde_json::Value,
    },
    ToolResult {
        tool_use_id: String,
        content: AnthropicContent,
        #[serde(skip_serializing_if = "Option::is_none")]
        cache_control: Option<CacheControl>,
    },
}

#[derive(Serialize)]
struct AnthropicImageSource {
    r#type: String,
    media_type: String,
    data: String,
}

// ---------------------------------------------------------------------------
// Anthropic API wire types — response
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct AnthropicResponse {
    content: Vec<AnthropicResponseBlock>,
    stop_reason: Option<String>,
    usage: Option<AnthropicUsage>,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
#[serde(rename_all = "snake_case")]
enum AnthropicResponseBlock {
    Text {
        text: String,
        #[serde(default)]
        citations: Vec<AnthropicCitation>,
    },
    ToolUse {
        id: String,
        name: String,
        input: serde_json::Value,
    },
    Thinking {
        thinking: String,
        #[serde(default)]
        signature: Option<String>,
    },
    RedactedThinking {
        data: String,
    },
    ServerToolUse {
        id: String,
        name: String,
        input: serde_json::Value,
    },
    WebSearchToolResult {
        tool_use_id: String,
        content: serde_json::Value,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum AnthropicCitation {
    WebSearchResultLocation {
        url: String,
        #[serde(default)]
        title: Option<String>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize)]
struct AnthropicUsage {
    input_tokens: u32,
    output_tokens: u32,
    #[serde(default)]
    cache_read_input_tokens: Option<u32>,
    #[serde(default)]
    cache_creation_input_tokens: Option<u32>,
}

#[derive(Deserialize)]
struct AnthropicErrorResponse {
    error: AnthropicErrorBody,
}

#[derive(Deserialize)]
struct AnthropicErrorBody {
    message: String,
}

// ---------------------------------------------------------------------------
// Streaming wire types
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(tag = "type")]
#[serde(rename_all = "snake_case")]
enum AnthropicStreamEvent {
    MessageStart {
        message: AnthropicStreamMessage,
    },
    ContentBlockStart {
        #[allow(dead_code)]
        index: usize,
        content_block: AnthropicStreamContentBlock,
    },
    ContentBlockDelta {
        #[allow(dead_code)]
        index: usize,
        delta: AnthropicStreamDelta,
    },
    ContentBlockStop {
        #[allow(dead_code)]
        index: usize,
    },
    MessageDelta {
        delta: AnthropicMessageDelta,
        usage: Option<AnthropicDeltaUsage>,
    },
    MessageStop,
    Ping,
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize)]
struct AnthropicStreamMessage {
    usage: Option<AnthropicUsage>,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
#[serde(rename_all = "snake_case")]
enum AnthropicStreamContentBlock {
    Text {
        #[allow(dead_code)]
        text: String,
    },
    ToolUse {
        id: String,
        name: String,
    },
    Thinking {
        #[allow(dead_code)]
        thinking: String,
    },
    RedactedThinking {
        data: String,
    },
    ServerToolUse {
        id: String,
        name: String,
        input: serde_json::Value,
    },
    WebSearchToolResult {
        tool_use_id: String,
        content: serde_json::Value,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
#[serde(rename_all = "snake_case")]
#[allow(clippy::enum_variant_names)]
enum AnthropicStreamDelta {
    TextDelta {
        text: String,
    },
    InputJsonDelta {
        partial_json: String,
    },
    ThinkingDelta {
        thinking: String,
    },
    SignatureDelta {
        signature: String,
    },
    CitationsDelta {
        citation: AnthropicCitation,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize)]
struct AnthropicMessageDelta {
    stop_reason: Option<String>,
}

#[derive(Deserialize)]
struct AnthropicDeltaUsage {
    output_tokens: u32,
    #[serde(default)]
    cache_read_input_tokens: Option<u32>,
    #[serde(default)]
    cache_creation_input_tokens: Option<u32>,
}

// ---------------------------------------------------------------------------
// Conversion helpers
// ---------------------------------------------------------------------------

fn parse_finish_reason(s: &str) -> FinishReason {
    match s {
        "end_turn" => FinishReason::Stop,
        "tool_use" => FinishReason::ToolCalls,
        "max_tokens" => FinishReason::Length,
        "stop_sequence" => FinishReason::Stop,
        "pause_turn" => FinishReason::ProviderPause,
        "model_context_window_exceeded" => FinishReason::ContextLimit,
        "refusal" => FinishReason::ContentFilter,
        other => FinishReason::Unknown(other.to_string()),
    }
}

fn normalized_finish_reason(stop_reason: Option<&str>, has_tool_calls: bool) -> FinishReason {
    stop_reason.map(parse_finish_reason).unwrap_or_else(|| {
        if has_tool_calls {
            FinishReason::ToolCalls
        } else {
            FinishReason::ProtocolIncomplete
        }
    })
}

fn classify_non_streaming_search_terminal(
    stop_reason: Option<&str>,
    has_tool_calls: bool,
    has_pending_server_searches: bool,
) -> (FinishReason, bool) {
    let finish_reason = normalized_finish_reason(stop_reason, has_tool_calls);
    let should_drain_fallbacks = stop_reason.is_some()
        && has_pending_server_searches
        && finish_reason.allows_completed_client_tools();
    (finish_reason, should_drain_fallbacks)
}

fn replayable_anthropic_thinking_blocks(
    message: &Message,
) -> Vec<super::provider_turn::AnthropicThinkingBlock> {
    if let Some(envelope) = message.provider_turn() {
        if let super::provider_turn::ProviderReplayPayload::AnthropicThinkingBlocks(blocks) =
            &envelope.replay_payload
        {
            return blocks.clone();
        }
    }
    message
        .tool_calls
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter_map(|call| call.thought_signature.as_deref())
        .find_map(super::provider_turn::decode_anthropic_thinking_blocks)
        .unwrap_or_default()
}

fn replayable_anthropic_native_blocks(message: &Message) -> Option<Vec<serde_json::Value>> {
    let envelope = message.provider_turn()?;
    if let super::provider_turn::ProviderReplayPayload::AnthropicAssistantBlocks(payload) =
        &envelope.replay_payload
    {
        return envelope
            .replay_payload
            .is_present()
            .then(|| payload.content.clone());
    }
    let super::provider_turn::ProviderReplayPayload::AnthropicPausedTurnBlocks(blocks) =
        &envelope.replay_payload
    else {
        return None;
    };
    envelope.replay_payload.is_present().then(|| blocks.clone())
}

fn evidence_block(part: &ContentPart) -> Option<AnthropicContentBlock> {
    match part {
        ContentPart::Text { text } if !text.trim().is_empty() => {
            Some(AnthropicContentBlock::Text {
                text: text.clone(),
                cache_control: None,
            })
        }
        ContentPart::Image { media_type, data } => Some(AnthropicContentBlock::Image {
            source: AnthropicImageSource {
                r#type: "base64".into(),
                media_type: media_type.clone(),
                data: data.clone(),
            },
        }),
        ContentPart::Document { document } => Some(AnthropicContentBlock::Document {
            title: document.name.clone(),
            source: AnthropicImageSource {
                r#type: "base64".into(),
                media_type: document.media_type.clone(),
                data: document.data().into(),
            },
        }),
        _ => None,
    }
}

// The host may group screenshots from parallel calls with other evidence in
// one synthetic message. Only attach a range when its exact tool_result exists.
fn attach_screen_results(messages: &mut [AnthropicMessage], evidence: &Message) -> Vec<bool> {
    let mut attached = vec![false; evidence.parts.len()];
    let Some(AnthropicMessage {
        content: AnthropicContent::Blocks(results),
        ..
    }) = messages.last_mut()
    else {
        return attached;
    };
    for (range, call_id) in evidence.screen_tool_parts() {
        let Some(parts) = evidence.parts.get(range.clone()) else {
            continue;
        };
        if !parts
            .iter()
            .any(|part| matches!(part, ContentPart::Image { .. }))
        {
            continue;
        }
        let Some(AnthropicContentBlock::ToolResult { content, .. }) = results.iter_mut().find(|block| {
            matches!(block, AnthropicContentBlock::ToolResult { tool_use_id, .. } if tool_use_id == call_id)
        }) else { continue; };
        let AnthropicContent::Text(text) = content else {
            continue;
        };
        let mut blocks = Vec::new();
        if !text.is_empty() {
            blocks.push(AnthropicContentBlock::Text {
                text: std::mem::take(text),
                cache_control: None,
            });
        }
        blocks.extend(parts.iter().filter_map(evidence_block));
        *content = AnthropicContent::Blocks(blocks);
        attached[range.clone()].fill(true);
    }
    attached
}

/// Convert our unified messages to Anthropic format.
///
/// - System messages are extracted and returned separately (Anthropic puts them top-level).
/// - Tool-result messages are wrapped in user messages with `tool_result` content blocks.
/// - Assistant messages with tool_calls become content block arrays.
fn convert_messages(
    messages: &[Message],
) -> (Option<Vec<AnthropicSystemBlock>>, Vec<AnthropicMessage>) {
    let mut system_blocks: Vec<AnthropicSystemBlock> = Vec::new();
    let mut out: Vec<AnthropicMessage> = Vec::new();
    for (index, msg) in messages.iter().enumerate() {
        let cache_boundary = msg
            .prompt_cache_hint()
            .is_some_and(|(stability, _)| stability != super::PromptStability::Volatile);
        match msg.role {
            Role::System => {
                let text = msg.text_content();
                if !text.is_empty() {
                    if messages
                        .iter()
                        .take(index)
                        .all(|message| message.role == Role::System)
                    {
                        system_blocks.push(AnthropicSystemBlock {
                            r#type: "text".to_string(),
                            text,
                            cache_control: cache_boundary.then(|| CacheControl {
                                r#type: "ephemeral".to_string(),
                            }),
                        });
                    } else {
                        let mut message = AnthropicMessage {
                            role: "user".to_string(),
                            content: AnthropicContent::Text(text),
                            replay_prefix: None,
                        };
                        if cache_boundary {
                            add_cache_control_to_message_content(&mut message);
                        }
                        out.push(message);
                    }
                }
            }
            Role::User => {
                if msg.has_images() || msg.has_documents() {
                    let attached = attach_screen_results(&mut out, msg);
                    let blocks: Vec<_> = msg
                        .parts
                        .iter()
                        .zip(attached)
                        .filter_map(
                            |(part, sent)| {
                                if sent {
                                    None
                                } else {
                                    evidence_block(part)
                                }
                            },
                        )
                        .collect();
                    if blocks.is_empty() {
                        if cache_boundary {
                            if let Some(previous) = out.last_mut() {
                                add_cache_control_to_message_content(previous);
                            }
                        }
                        continue;
                    }
                    let mut message = AnthropicMessage {
                        role: "user".to_string(),
                        content: AnthropicContent::Blocks(blocks),
                        replay_prefix: None,
                    };
                    if cache_boundary {
                        add_cache_control_to_message_content(&mut message);
                    }
                    out.push(message);
                } else {
                    let mut message = AnthropicMessage {
                        role: "user".to_string(),
                        content: AnthropicContent::Text(msg.text_content()),
                        replay_prefix: None,
                    };
                    if cache_boundary {
                        add_cache_control_to_message_content(&mut message);
                    }
                    out.push(message);
                }
            }
            Role::Assistant => {
                if let Some(blocks) = replayable_anthropic_native_blocks(msg) {
                    out.push(AnthropicMessage {
                        role: "assistant".to_string(),
                        content: AnthropicContent::RawBlocks(blocks),
                        replay_prefix: msg.provider_turn().and_then(|turn| match &turn.replay_payload {
                            super::provider_turn::ProviderReplayPayload::AnthropicAssistantBlocks(payload) => Some(payload.request_prefix.clone()),
                            _ => None,
                        }),
                    });
                } else if let Some(ref calls) = msg.tool_calls {
                    // Build content blocks: text (if any) + tool_use blocks.
                    let mut blocks = Vec::new();
                    blocks.extend(replayable_anthropic_thinking_blocks(msg).into_iter().map(
                        |block| match block {
                            super::provider_turn::AnthropicThinkingBlock::Thinking {
                                thinking,
                                signature,
                            } => AnthropicContentBlock::Thinking {
                                thinking,
                                signature,
                            },
                            super::provider_turn::AnthropicThinkingBlock::RedactedThinking {
                                data,
                            } => AnthropicContentBlock::RedactedThinking { data },
                        },
                    ));
                    let text = msg.text_content();
                    if !text.is_empty() {
                        blocks.push(AnthropicContentBlock::Text {
                            text,
                            cache_control: None,
                        });
                    }
                    for tc in calls {
                        let input: serde_json::Value =
                            serde_json::from_str(&tc.arguments).unwrap_or(serde_json::Value::Null);
                        blocks.push(AnthropicContentBlock::ToolUse {
                            id: tc.id.clone(),
                            name: tc.name.clone(),
                            input,
                        });
                    }
                    out.push(AnthropicMessage {
                        role: "assistant".to_string(),
                        content: AnthropicContent::Blocks(blocks),
                        replay_prefix: None,
                    });
                } else {
                    out.push(AnthropicMessage {
                        role: "assistant".to_string(),
                        content: AnthropicContent::Text(msg.text_content()),
                        replay_prefix: None,
                    });
                }
            }
            Role::Tool => {
                // Anthropic expects tool results as user messages with tool_result blocks.
                // If the previous message is already a user role with blocks, append.
                let appended = if let Some(last) = out.last_mut() {
                    if last.role == "user" {
                        if let AnthropicContent::Blocks(ref mut blocks) = last.content {
                            blocks.push(AnthropicContentBlock::ToolResult {
                                tool_use_id: msg.name.clone().unwrap_or_default(),
                                content: AnthropicContent::Text(msg.text_content()),
                                cache_control: None,
                            });
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    false
                };

                if !appended {
                    out.push(AnthropicMessage {
                        role: "user".to_string(),
                        replay_prefix: None,
                        content: AnthropicContent::Blocks(vec![
                            AnthropicContentBlock::ToolResult {
                                tool_use_id: msg.name.clone().unwrap_or_default(),
                                content: AnthropicContent::Text(msg.text_content()),
                                cache_control: None,
                            },
                        ]),
                    });
                }
            }
        }
    }

    let system = (!system_blocks.is_empty()).then_some(system_blocks);

    (system, out)
}

fn add_cache_control_to_message_content(message: &mut AnthropicMessage) {
    let cache_control = CacheControl {
        r#type: "ephemeral".to_string(),
    };
    match &mut message.content {
        AnthropicContent::Text(text) => {
            let text = std::mem::take(text);
            message.content = AnthropicContent::Blocks(vec![AnthropicContentBlock::Text {
                text,
                cache_control: Some(cache_control),
            }]);
        }
        AnthropicContent::Blocks(blocks) => {
            for block in blocks.iter_mut().rev() {
                match block {
                    AnthropicContentBlock::Text {
                        cache_control: target,
                        ..
                    }
                    | AnthropicContentBlock::ToolResult {
                        cache_control: target,
                        ..
                    } => {
                        *target = Some(cache_control.clone());
                        break;
                    }
                    AnthropicContentBlock::Image { .. }
                    | AnthropicContentBlock::Document { .. }
                    | AnthropicContentBlock::Thinking { .. }
                    | AnthropicContentBlock::RedactedThinking { .. }
                    | AnthropicContentBlock::ToolUse { .. } => {}
                }
            }
        }
        // Paused-turn blocks are provider-owned continuation state. Rewriting
        // them, even to add a cache hint, would invalidate verbatim replay.
        AnthropicContent::RawBlocks(_) => {}
    }
}

fn convert_tools(tools: &[ToolDefinition], cache_tools: bool) -> Vec<serde_json::Value> {
    let has_native_search = tools
        .iter()
        .any(crate::llm::native_search::is_native_marker);
    let send_local_search = crate::llm::native_search::should_send_local_search(tools);
    let client_tools = tools
        .iter()
        .filter(|tool| !crate::llm::native_search::is_native_marker(tool))
        .filter(|tool| {
            send_local_search || tool.name != crate::llm::native_search::LOCAL_WEB_SEARCH_TOOL
        })
        .collect::<Vec<_>>();
    let client_len = client_tools.len();
    let mut converted = client_tools
        .into_iter()
        .enumerate()
        .map(|(index, tool)| {
            let mut value = serde_json::json!({
                "name": tool.name,
                "description": tool.description,
                "input_schema": tool.parameters,
            });
            // Anthropic caches everything up to the breakpoint. The built-in
            // search tool does not consume a client cache breakpoint.
            if cache_tools && index + 1 == client_len {
                value["cache_control"] = serde_json::json!({"type": "ephemeral"});
            }
            value
        })
        .collect::<Vec<_>>();
    if has_native_search {
        converted.push(serde_json::json!({
            "type": "web_search_20260209",
            "name": "web_search",
        }));
    }
    converted
}

fn consume_cache_breakpoint(cache_control: &mut Option<CacheControl>, remaining: &mut usize) {
    if cache_control.is_none() {
        return;
    }
    if *remaining == 0 {
        *cache_control = None;
    } else {
        *remaining -= 1;
    }
}

/// Anthropic counts tool, system, and message cache controls against one
/// request-wide limit. Keep the controls in wire-prefix order so the stable
/// tool/policy prefixes retain their breakpoints before replayable turns.
fn enforce_cache_breakpoint_limit(
    system: &mut Option<Vec<AnthropicSystemBlock>>,
    messages: &mut [AnthropicMessage],
    reserved_tool_breakpoints: usize,
) {
    let mut remaining = MAX_CACHE_BREAKPOINTS.saturating_sub(reserved_tool_breakpoints);

    if let Some(blocks) = system {
        for block in blocks {
            consume_cache_breakpoint(&mut block.cache_control, &mut remaining);
        }
    }

    for message in messages {
        let AnthropicContent::Blocks(blocks) = &mut message.content else {
            continue;
        };
        for block in blocks {
            match block {
                AnthropicContentBlock::Text { cache_control, .. }
                | AnthropicContentBlock::ToolResult { cache_control, .. } => {
                    consume_cache_breakpoint(cache_control, &mut remaining);
                }
                AnthropicContentBlock::Image { .. }
                | AnthropicContentBlock::Document { .. }
                | AnthropicContentBlock::Thinking { .. }
                | AnthropicContentBlock::RedactedThinking { .. }
                | AnthropicContentBlock::ToolUse { .. } => {}
            }
        }
    }
}

fn uses_adaptive_thinking(model: &str) -> bool {
    matches!(
        model.trim().to_ascii_lowercase().as_str(),
        "claude-fable-5"
            | "claude-fable-5-1"
            | "claude-fable-5-2"
            | "claude-mythos-5"
            | "claude-mythos-5-1"
            | "claude-mythos-5-2"
            | "claude-opus-5"
            | "claude-opus-5-5"
            | "claude-sonnet-5"
            | "claude-sonnet-5-5"
            | "claude-haiku-5-5"
            | "claude-opus-4-8"
            | "claude-opus-4-7"
    )
}

fn requires_thinking_binding_controls(model: &str) -> bool {
    matches!(
        model.trim().to_ascii_lowercase().as_str(),
        "claude-fable-5-1"
            | "claude-fable-5-2"
            | "claude-mythos-5-1"
            | "claude-mythos-5-2"
            | "claude-opus-5-5"
            | "claude-sonnet-5-5"
            | "claude-haiku-5-5"
    )
}

fn anthropic_beta_headers(model: &str) -> &'static str {
    if sonnet55::is_model(model) {
        "prompt-caching-2024-07-31,thinking-binding-controls-2026-08-01,thinking-display-updates-2026-08-18"
    } else if requires_thinking_binding_controls(model) {
        "prompt-caching-2024-07-31,thinking-binding-controls-2026-08-01"
    } else {
        "prompt-caching-2024-07-31"
    }
}

pub(super) fn cloud_beta_flags(model: &str) -> Vec<&'static str> {
    anthropic_beta_headers(model)
        .split(',')
        .filter(|flag| flag.starts_with("thinking-"))
        .collect()
}

fn validate_thinking_request(request: &CompletionRequest) -> Result<(), CoreError> {
    if request.model.eq_ignore_ascii_case("claude-haiku-5-5")
        && request.reasoning_enabled == Some(false)
        && matches!(
            request.reasoning_effort,
            Some(ReasoningEffort::XHigh | ReasoningEffort::Max)
        )
    {
        return Err(CoreError::InvalidInput("Haiku 5.5 requires thinking for xhigh or max effort; enable thinking or select high, medium, or low.".into()));
    }
    if !uses_adaptive_thinking(&request.model) {
        if let (Some(output), Some(thinking)) = (request.max_tokens, request.thinking_budget) {
            if output <= thinking.max(1024) {
                return Err(CoreError::InvalidInput("Anthropic output capacity must exceed the configured thinking budget; increase the explicit output budget or reduce the thinking budget.".into()));
            }
        }
    }
    Ok(())
}

fn anthropic_reasoning_effort(effort: Option<&ReasoningEffort>) -> Option<String> {
    match effort {
        Some(ReasoningEffort::None) => None,
        Some(ReasoningEffort::Minimal) | Some(ReasoningEffort::Low) => Some("low".to_string()),
        Some(ReasoningEffort::Medium) => Some("medium".to_string()),
        None => Some("high".to_string()),
        Some(ReasoningEffort::High) => Some("high".to_string()),
        Some(ReasoningEffort::XHigh) => Some("xhigh".to_string()),
        Some(ReasoningEffort::Ultra) => None,
        Some(ReasoningEffort::Max) => Some("max".to_string()),
    }
}

fn build_request_body(
    request: &CompletionRequest,
    mut system: Option<Vec<AnthropicSystemBlock>>,
    mut messages: Vec<AnthropicMessage>,
    stream: bool,
) -> AnthropicRequest {
    let supports_adaptive_thinking = uses_adaptive_thinking(&request.model);
    let binding_controls = requires_thinking_binding_controls(&request.model);
    let haiku55 = request.model.eq_ignore_ascii_case("claude-haiku-5-5");
    let always_thinking = (binding_controls && !haiku55)
        || matches!(request.model.as_str(), "claude-fable-5" | "claude-mythos-5");
    let uses_adaptive = always_thinking
        || haiku55
        || (supports_adaptive_thinking
            && (request.reasoning_effort.is_some() || request.thinking_budget.is_some()));
    let temperature = if supports_adaptive_thinking {
        None
    } else {
        request.temperature
    };
    // NOTE: Anthropic's API returns a clear error for models that don't support
    // thinking, so budget-based thinking is not model-gated (unlike Gemini).
    let (thinking, output_config, temperature, effective_max_tokens) = if haiku55
        && (request.reasoning_enabled == Some(false)
            || request.reasoning_effort == Some(ReasoningEffort::None))
    {
        (
            Some(AnthropicThinking {
                r#type: "disabled".into(),
                budget_tokens: None,
                block_binding: None,
                display: None,
            }),
            Some(AnthropicOutputConfig {
                effort: if matches!(request.reasoning_effort, None | Some(ReasoningEffort::None)) {
                    "medium".into()
                } else {
                    anthropic_reasoning_effort(request.reasoning_effort.as_ref())
                        .unwrap_or_else(|| "medium".into())
                },
            }),
            None,
            request.max_tokens,
        )
    } else if sonnet55::between_tools(request) {
        (
            Some(AnthropicThinking {
                r#type: "between_tools".into(),
                budget_tokens: None,
                block_binding: None,
                display: None,
            }),
            Some(AnthropicOutputConfig {
                effort: anthropic_reasoning_effort(request.reasoning_effort.as_ref())
                    .filter(|effort| matches!(effort.as_str(), "low" | "medium" | "high"))
                    .unwrap_or_else(|| "high".into()),
            }),
            None,
            request.max_tokens,
        )
    } else if uses_adaptive {
        let effort = if (request.model == "claude-opus-5-5" || haiku55)
            && request.reasoning_effort.is_none()
        {
            Some("medium".to_string())
        } else {
            anthropic_reasoning_effort(request.reasoning_effort.as_ref())
        }
        .or_else(|| always_thinking.then(|| "low".to_string()));
        if let Some(effort) = effort {
            (
                Some(AnthropicThinking {
                    r#type: "adaptive".to_string(),
                    budget_tokens: None,
                    // Nexa may compact history or update the tool surface. Let
                    // Anthropic discard only invalidated thinking blocks while
                    // retaining the messages and completed tool results.
                    block_binding: binding_controls
                        .then(|| serde_json::json!({"prefix_mismatch_behavior":"drop_block"})),
                    display: if sonnet55::is_model(&request.model) {
                        Some("updates")
                    } else {
                        (request.model == "claude-opus-5-5" || haiku55).then_some("summarized")
                    },
                }),
                Some(AnthropicOutputConfig { effort }),
                None,
                request.max_tokens,
            )
        } else {
            (None, None, temperature, request.max_tokens)
        }
    } else if let Some(budget) = request.thinking_budget {
        // Anthropic requires budget_tokens >= 1024. Honor the selected sample
        // capacity instead of silently adding another fixed output allowance.
        let budget = budget.max(1024);
        let effective_max = request.max_tokens;
        (
            Some(AnthropicThinking {
                r#type: "enabled".to_string(),
                budget_tokens: Some(budget),
                block_binding: None,
                display: None,
            }),
            None,
            None, // Anthropic requires temperature unset when thinking is enabled
            effective_max,
        )
    } else {
        (None, None, temperature, request.max_tokens)
    };

    let anthropic_tools = request.tools.as_ref().map(|t| convert_tools(t, true));
    let tool_cache_breakpoints = anthropic_tools
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter(|tool| tool.get("cache_control").is_some())
        .count();
    enforce_cache_breakpoint_limit(&mut system, &mut messages, tool_cache_breakpoints);
    let tool_choice = match anthropic_tools.as_ref() {
        Some(tools) if !tools.is_empty() && request.parallel_tool_calls => {
            Some(AnthropicToolChoice {
                r#type: "auto".to_string(),
                disable_parallel_tool_use: Some(false),
            })
        }
        _ => None,
    };

    let mut body = AnthropicRequest {
        model: request.model.clone(),
        speed: request.service_tier,
        max_tokens: effective_max_tokens,
        system,
        messages,
        temperature,
        tools: anthropic_tools,
        tool_choice,
        stop_sequences: request.stop.clone(),
        stream: if stream { Some(true) } else { None },
        thinking,
        output_config,
    };
    sonnet55::reconcile_between_tools(&mut body);
    body
}

/// Cloud transports use the same model-specific thinking contract while owning
/// their native message envelopes and endpoint authentication.
pub(super) fn cloud_reasoning_fields(
    request: &CompletionRequest,
) -> Result<serde_json::Value, CoreError> {
    validate_thinking_request(request)?;
    let body = serde_json::to_value(build_request_body(request, None, Vec::new(), false))?;
    let mut fields = serde_json::Map::new();
    for key in ["thinking", "output_config"] {
        if let Some(value) = body.get(key) {
            fields.insert(key.into(), value.clone());
        }
    }
    let mut beta = cloud_beta_flags(&request.model);
    if request.thinking_budget.is_some() && !uses_adaptive_thinking(&request.model) {
        beta.push("interleaved-thinking-2025-05-14");
    }
    if !beta.is_empty() {
        fields.insert("anthropic_beta".into(), serde_json::json!(beta));
    }
    Ok(fields.into())
}

// ---------------------------------------------------------------------------
// Anthropic SSE stream parser
// ---------------------------------------------------------------------------

/// Parse Anthropic's SSE stream format.
///
/// Unlike OpenAI, Anthropic uses named `event:` lines followed by `data:` lines.
/// Events include `message_start`, `content_block_start`, `content_block_delta`,
/// `message_delta`, `message_stop`, and `ping`.
fn anthropic_search_mode(request: &CompletionRequest) -> super::native_search::SearchExecutionMode {
    request
        .tools
        .as_deref()
        .and_then(super::native_search::marker_mode)
        .unwrap_or(super::native_search::SearchExecutionMode::NexaRouter)
}

fn drain_server_search_fallbacks(
    pending: &mut HashMap<String, serde_json::Value>,
    mode: super::native_search::SearchExecutionMode,
) -> Result<Vec<(String, serde_json::Value)>, CoreError> {
    if pending.is_empty() {
        return Ok(Vec::new());
    }
    if !matches!(
        mode,
        super::native_search::SearchExecutionMode::Auto
            | super::native_search::SearchExecutionMode::Hybrid
    ) {
        return Err(CoreError::Llm(
            "Anthropic provider-native web search failed, and local search fallback is disabled for the selected search mode."
                .to_string(),
        ));
    }
    Ok(pending.drain().collect())
}

enum AnthropicParsedStreamItem {
    Chunk(Box<StreamChunk>),
    Replay(super::provider_turn::ProviderReplayPayload),
}

fn anthropic_pause_replay_payload(
    finish_reason: Option<&FinishReason>,
    mut content_blocks: Vec<serde_json::Value>,
) -> Option<super::provider_turn::ProviderReplayPayload> {
    if !matches!(finish_reason, Some(FinishReason::ProviderPause)) {
        return None;
    }
    // `pause_turn` commits provider-hosted tool state, but a concurrent client
    // `tool_use` block remains a draft because this terminal does not authorize
    // client dispatch. Preserve the former verbatim and exclude the latter from
    // the native assistant replay envelope.
    content_blocks
        .retain(|block| block.get("type").and_then(serde_json::Value::as_str) != Some("tool_use"));
    let payload =
        super::provider_turn::ProviderReplayPayload::AnthropicPausedTurnBlocks(content_blocks);
    payload.is_present().then_some(payload)
}

fn append_anthropic_block_string(
    blocks: &mut BTreeMap<usize, serde_json::Value>,
    index: usize,
    field: &str,
    delta: &str,
) {
    let Some(block) = blocks
        .get_mut(&index)
        .and_then(serde_json::Value::as_object_mut)
    else {
        return;
    };
    let target = block
        .entry(field.to_string())
        .or_insert_with(|| serde_json::Value::String(String::new()));
    if let Some(current) = target.as_str().map(str::to_owned) {
        *target = serde_json::Value::String(format!("{current}{delta}"));
    }
}

async fn parse_anthropic_stream(
    response: reqwest::Response,
    tx: mpsc::Sender<Result<AnthropicParsedStreamItem, CoreError>>,
    search_mode: super::native_search::SearchExecutionMode,
    stream_idle_timeout: Duration,
    request_prefix: Option<String>,
) -> Result<(), CoreError> {
    let mut byte_stream = response.bytes_stream();
    let mut buffer = String::new();
    // Track input_tokens from message_start for final usage assembly.
    let mut input_tokens: u32 = 0;
    let mut cache_read_tokens: Option<u32> = None;
    let mut cache_creation_tokens: Option<u32> = None;
    // Content block indexes own tool identity, including interleaved calls.
    let mut closed_tool_blocks = HashSet::<usize>::new();
    // Accumulate thinking content for token estimation.
    let mut thinking_text = String::new();
    let mut current_thinking_text = String::new();
    let mut current_thinking_signature = String::new();
    let mut current_block_is_thinking = false;
    let mut replay_thinking_blocks = Vec::new();
    let mut replay_content_blocks = BTreeMap::<usize, serde_json::Value>::new();
    let mut tool_input_deltas = HashMap::<usize, String>::new();
    let mut pending_server_searches = HashMap::<String, serde_json::Value>::new();
    let mut seen_citation_urls = HashSet::<String>::new();
    let mut synthesized_search_fallback = false;

    while let Some(chunk_result) = next_stream_item_with_idle_timeout(
        &mut byte_stream,
        stream_idle_timeout,
        "Anthropic SSE stream",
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

        // Process complete event blocks (separated by double newlines).
        while let Some(block_end) = buffer.find("\n\n") {
            let block = buffer[..block_end].to_string();
            buffer = buffer[block_end + 2..].to_string();

            // Extract event type and data from the block.
            let mut event_type = String::new();
            let mut data = String::new();
            for line in block.lines() {
                if let Some(ev) = line.strip_prefix("event: ") {
                    event_type = ev.trim().to_string();
                } else if let Some(d) = line
                    .strip_prefix("data: ")
                    .or_else(|| line.strip_prefix("data:"))
                {
                    data = d.trim().to_string();
                }
            }

            if data.is_empty() {
                continue;
            }

            // Parse the JSON data based on event type.
            let raw_event: serde_json::Value = match serde_json::from_str(&data) {
                Ok(value) => value,
                Err(e) => {
                    // Skip unparseable events (may be unknown new event types).
                    tracing::debug!("Anthropic SSE parse skip (event={event_type}): {e}");
                    continue;
                }
            };
            let event: AnthropicStreamEvent = match serde_json::from_value(raw_event.clone()) {
                Ok(ev) => ev,
                Err(e) => {
                    tracing::debug!("Anthropic SSE parse skip (event={event_type}): {e}");
                    continue;
                }
            };

            match event {
                AnthropicStreamEvent::MessageStart { message } => {
                    if let Some(u) = message.usage {
                        input_tokens = u.input_tokens;
                        cache_read_tokens = u.cache_read_input_tokens;
                        cache_creation_tokens = u.cache_creation_input_tokens;
                    }
                }
                AnthropicStreamEvent::ContentBlockStart {
                    index,
                    content_block,
                } => {
                    if let Some(block) = raw_event.get("content_block").cloned() {
                        if replay_content_blocks.contains_key(&index)
                            || (block.get("type").and_then(serde_json::Value::as_str)
                                == Some("tool_use")
                                && replay_content_blocks.values().any(|existing| {
                                    existing.get("type").and_then(serde_json::Value::as_str)
                                        == Some("tool_use")
                                        && existing.get("id") == block.get("id")
                                }))
                        {
                            return Err(CoreError::StreamIncomplete("Anthropic reused a content block index or tool call ID; refusing ambiguous tool identity".into()));
                        }
                        replay_content_blocks.insert(index, block);
                    }
                    match content_block {
                        AnthropicStreamContentBlock::Text { .. } => {
                            current_block_is_thinking = false;
                        }
                        AnthropicStreamContentBlock::Thinking { .. } => {
                            current_thinking_text.clear();
                            current_thinking_signature.clear();
                            current_block_is_thinking = true;
                        }
                        AnthropicStreamContentBlock::RedactedThinking { data } => {
                            current_block_is_thinking = false;
                            if !data.trim().is_empty() {
                                replay_thinking_blocks.push(
                                    super::provider_turn::AnthropicThinkingBlock::RedactedThinking {
                                        data,
                                    },
                                );
                            }
                        }
                        AnthropicStreamContentBlock::ToolUse { id, name } => {
                            current_block_is_thinking = false;
                            // Emit an initial tool call delta with the name.
                            let chunk = StreamChunk {
                                delta: String::new(),
                                tool_call_delta: Some(ToolCallDelta {
                                    id,
                                    name: Some(name),
                                    arguments_delta: String::new().into(),
                                    index: None,
                                    thought_signature:
                                        super::provider_turn::encode_anthropic_thinking_blocks(
                                            &replay_thinking_blocks,
                                        ),
                                }),
                                finish_reason: None,
                                usage: None,
                                thinking_delta: None,
                            };
                            if tx
                                .send(Ok(AnthropicParsedStreamItem::Chunk(Box::new(chunk))))
                                .await
                                .is_err()
                            {
                                return Ok(());
                            }
                        }
                        AnthropicStreamContentBlock::ServerToolUse { id, name, input } => {
                            current_block_is_thinking = false;
                            if name == super::native_search::LOCAL_WEB_SEARCH_TOOL {
                                pending_server_searches.insert(id, input);
                            }
                        }
                        AnthropicStreamContentBlock::WebSearchToolResult {
                            tool_use_id,
                            content,
                        } => {
                            current_block_is_thinking = false;
                            // Array content is a completed provider search. An
                            // object is the documented in-band error shape, so
                            // keep the query pending for Nexa Router fallback.
                            if content.is_array() {
                                pending_server_searches.remove(&tool_use_id);
                            }
                        }
                        AnthropicStreamContentBlock::Unknown => {
                            current_block_is_thinking = false;
                        }
                    }
                }
                AnthropicStreamEvent::ContentBlockDelta { index, delta } => match delta {
                    AnthropicStreamDelta::TextDelta { text } => {
                        append_anthropic_block_string(
                            &mut replay_content_blocks,
                            index,
                            "text",
                            &text,
                        );
                        let chunk = StreamChunk {
                            delta: text,
                            tool_call_delta: None,
                            finish_reason: None,
                            usage: None,
                            thinking_delta: None,
                        };
                        if tx
                            .send(Ok(AnthropicParsedStreamItem::Chunk(Box::new(chunk))))
                            .await
                            .is_err()
                        {
                            return Ok(());
                        }
                    }
                    AnthropicStreamDelta::ThinkingDelta { thinking } => {
                        append_anthropic_block_string(
                            &mut replay_content_blocks,
                            index,
                            "thinking",
                            &thinking,
                        );
                        thinking_text.push_str(&thinking);
                        current_thinking_text.push_str(&thinking);
                        let chunk = StreamChunk {
                            delta: String::new(),
                            tool_call_delta: None,
                            finish_reason: None,
                            usage: None,
                            thinking_delta: Some(thinking),
                        };
                        if tx
                            .send(Ok(AnthropicParsedStreamItem::Chunk(Box::new(chunk))))
                            .await
                            .is_err()
                        {
                            return Ok(());
                        }
                    }
                    AnthropicStreamDelta::SignatureDelta { signature } => {
                        append_anthropic_block_string(
                            &mut replay_content_blocks,
                            index,
                            "signature",
                            &signature,
                        );
                        current_thinking_signature.push_str(&signature);
                    }
                    AnthropicStreamDelta::InputJsonDelta { partial_json } => {
                        let tool = replay_content_blocks.get(&index)
                            .filter(|block| block.get("type").and_then(serde_json::Value::as_str) == Some("tool_use") && !closed_tool_blocks.contains(&index))
                            .ok_or_else(|| CoreError::StreamIncomplete(format!("Anthropic tool arguments referenced an unknown or closed content block {index}")))?;
                        let id = tool
                            .get("id")
                            .and_then(serde_json::Value::as_str)
                            .filter(|id| !id.trim().is_empty())
                            .ok_or_else(|| {
                                CoreError::StreamIncomplete(
                                    "Anthropic tool arguments have no call ID".into(),
                                )
                            })?;
                        let name = tool
                            .get("name")
                            .and_then(serde_json::Value::as_str)
                            .filter(|name| !name.trim().is_empty())
                            .ok_or_else(|| {
                                CoreError::StreamIncomplete(
                                    "Anthropic tool arguments have no tool name".into(),
                                )
                            })?;
                        tool_input_deltas
                            .entry(index)
                            .or_default()
                            .push_str(&partial_json);
                        let chunk = StreamChunk {
                            delta: String::new(),
                            tool_call_delta: Some(ToolCallDelta {
                                id: id.to_string(),
                                name: Some(name.to_string()),
                                arguments_delta: partial_json.into(),
                                index: None,
                                thought_signature: None,
                            }),
                            finish_reason: None,
                            usage: None,
                            thinking_delta: None,
                        };
                        if tx
                            .send(Ok(AnthropicParsedStreamItem::Chunk(Box::new(chunk))))
                            .await
                            .is_err()
                        {
                            return Ok(());
                        }
                    }
                    AnthropicStreamDelta::CitationsDelta { citation } => {
                        if let Some(raw_citation) = raw_event
                            .pointer("/delta/citation")
                            .cloned()
                            .filter(|value| !value.is_null())
                        {
                            if let Some(block) = replay_content_blocks
                                .get_mut(&index)
                                .and_then(serde_json::Value::as_object_mut)
                            {
                                block
                                    .entry("citations".to_string())
                                    .or_insert_with(|| serde_json::Value::Array(Vec::new()));
                                if let Some(citations) = block
                                    .get_mut("citations")
                                    .and_then(serde_json::Value::as_array_mut)
                                {
                                    citations.push(raw_citation);
                                }
                            }
                        }
                        if let AnthropicCitation::WebSearchResultLocation { url, title } = citation
                        {
                            if seen_citation_urls.insert(url.clone()) {
                                let label = title
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|value| !value.is_empty())
                                    .unwrap_or(&url);
                                let chunk = StreamChunk {
                                    delta: format!(" [{label}]({url})"),
                                    tool_call_delta: None,
                                    finish_reason: None,
                                    usage: None,
                                    thinking_delta: None,
                                };
                                if tx
                                    .send(Ok(AnthropicParsedStreamItem::Chunk(Box::new(chunk))))
                                    .await
                                    .is_err()
                                {
                                    return Ok(());
                                }
                            }
                        }
                    }
                    AnthropicStreamDelta::Unknown => {}
                },
                AnthropicStreamEvent::MessageDelta { delta, usage } => {
                    let mut finish = delta.stop_reason.as_deref().map(parse_finish_reason);
                    if delta.stop_reason.is_some()
                        && !pending_server_searches.is_empty()
                        && finish
                            .as_ref()
                            .is_some_and(FinishReason::allows_completed_client_tools)
                    {
                        synthesized_search_fallback = true;
                        for (id, input) in drain_server_search_fallbacks(
                            &mut pending_server_searches,
                            search_mode,
                        )? {
                            let chunk = StreamChunk {
                                delta: String::new(),
                                tool_call_delta: Some(ToolCallDelta {
                                    id,
                                    name: Some(
                                        super::native_search::LOCAL_WEB_SEARCH_TOOL.to_string(),
                                    ),
                                    arguments_delta: serde_json::to_string(&input)
                                        .unwrap_or_else(|_| "{}".to_string())
                                        .into(),
                                    index: None,
                                    thought_signature:
                                        super::provider_turn::encode_anthropic_thinking_blocks(
                                            &replay_thinking_blocks,
                                        ),
                                }),
                                finish_reason: None,
                                usage: None,
                                thinking_delta: None,
                            };
                            if tx
                                .send(Ok(AnthropicParsedStreamItem::Chunk(Box::new(chunk))))
                                .await
                                .is_err()
                            {
                                return Ok(());
                            }
                        }
                        finish = Some(FinishReason::ToolCalls);
                    }
                    let estimated_thinking = if !thinking_text.is_empty() {
                        Some(estimate_tokens(&thinking_text))
                    } else {
                        None
                    };
                    let usage_info = usage.map(|u| {
                        if u.cache_read_input_tokens.is_some() {
                            cache_read_tokens = u.cache_read_input_tokens;
                        }
                        if u.cache_creation_input_tokens.is_some() {
                            cache_creation_tokens = u.cache_creation_input_tokens;
                        }
                        Usage {
                            prompt_tokens: input_tokens,
                            completion_tokens: u.output_tokens,
                            total_tokens: input_tokens + u.output_tokens,
                            thinking_tokens: estimated_thinking,
                            tool_prompt_tokens: None,
                            cache_read_tokens,
                            cache_miss_tokens: None,
                            cache_creation_tokens,
                            provider_raw: None,
                        }
                    });
                    if let Some(replay) = sonnet55::replay_payload(
                        finish.as_ref(),
                        replay_content_blocks.values().cloned().collect(),
                        if synthesized_search_fallback {
                            None
                        } else {
                            request_prefix.as_deref()
                        },
                    ) {
                        if tx
                            .send(Ok(AnthropicParsedStreamItem::Replay(replay)))
                            .await
                            .is_err()
                        {
                            return Ok(());
                        }
                    }
                    let chunk = StreamChunk {
                        delta: String::new(),
                        tool_call_delta: None,
                        finish_reason: finish,
                        usage: usage_info,
                        thinking_delta: None,
                    };
                    if tx
                        .send(Ok(AnthropicParsedStreamItem::Chunk(Box::new(chunk))))
                        .await
                        .is_err()
                    {
                        return Ok(());
                    }
                }
                AnthropicStreamEvent::MessageStop => {
                    return Ok(());
                }
                AnthropicStreamEvent::ContentBlockStop { index } => {
                    closed_tool_blocks.insert(index);
                    if let Some(input_json) = tool_input_deltas.remove(&index) {
                        if let Ok(input) = serde_json::from_str::<serde_json::Value>(&input_json) {
                            if let Some(block) = replay_content_blocks
                                .get_mut(&index)
                                .and_then(serde_json::Value::as_object_mut)
                            {
                                block.insert("input".to_string(), input);
                            }
                        }
                    }
                    if current_block_is_thinking && !current_thinking_signature.trim().is_empty() {
                        replay_thinking_blocks.push(
                            super::provider_turn::AnthropicThinkingBlock::Thinking {
                                thinking: current_thinking_text.clone(),
                                signature: current_thinking_signature.clone(),
                            },
                        );
                    }
                    current_block_is_thinking = false;
                }
                AnthropicStreamEvent::Ping | AnthropicStreamEvent::Unknown => {}
            }
        }
    }

    // Stream ended without a `message_stop` event — server likely crashed or disconnected.
    Err(CoreError::StreamIncomplete(
        "stream ended without message_stop event".to_string(),
    ))
}

// ---------------------------------------------------------------------------
// Provider
// ---------------------------------------------------------------------------

/// Anthropic Claude LLM provider.
pub struct AnthropicProvider {
    transport: Arc<HttpTransport>,
    config: ProviderConfig,
    request_timeout: Option<Duration>,
    copilot_model: Option<Arc<super::copilot::Model>>,
}

impl AnthropicProvider {
    pub fn new(config: ProviderConfig) -> Result<Self, CoreError> {
        let timeout = config.timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS);
        let request_timeout = configured_request_timeout(timeout);
        let transport = shared_http_transport(&config)?;

        Ok(Self {
            transport,
            config,
            request_timeout,
            copilot_model: None,
        })
    }

    pub(super) fn with_copilot_model(mut self, model: Arc<super::copilot::Model>) -> Self {
        self.copilot_model = Some(model);
        self
    }

    fn base_url(&self) -> &str {
        self.config.base_url.as_deref().unwrap_or(DEFAULT_BASE_URL)
    }

    fn messages_url(&self) -> String {
        let base_url = self.base_url().trim_end_matches('/');
        if self.copilot_model.is_some()
            || super::provider_boundary::is_deepseek_anthropic_endpoint(
                self.config.provider_type,
                self.config.base_url.as_deref(),
            )
        {
            // DeepSeek documents an Anthropic SDK base URL. The SDK posts to
            // `/v1/messages` relative to that base rather than `/messages`.
            format!("{base_url}/v1/messages")
        } else {
            format!("{base_url}/messages")
        }
    }

    fn inference_url(&self, model: &str, streaming: bool) -> Result<String, CoreError> {
        if super::vertex::is_anthropic(&self.config) {
            super::vertex::inference_url(self.base_url(), model, streaming)
        } else {
            Ok(self.messages_url())
        }
    }

    fn authorize(
        &self,
        request: reqwest::RequestBuilder,
        api_key: &str,
        completion: &CompletionRequest,
    ) -> reqwest::RequestBuilder {
        if self.copilot_model.is_some() {
            super::copilot::headers(request.bearer_auth(api_key), Some(completion))
                .header("anthropic-version", ANTHROPIC_VERSION)
        } else if super::vertex::is_anthropic(&self.config) {
            request.bearer_auth(api_key)
        } else {
            let beta = anthropic_beta_headers(&completion.model);
            let beta = if self.config.service_tier(completion).is_some()
                && matches!(
                    completion.model.as_str(),
                    "claude-opus-5" | "claude-opus-4-8"
                ) {
                std::borrow::Cow::Owned(format!("{beta},fast-mode-2026-02-01"))
            } else {
                std::borrow::Cow::Borrowed(beta)
            };
            request
                .header("x-api-key", api_key)
                .header("anthropic-version", ANTHROPIC_VERSION)
                .header("anthropic-beta", beta.as_ref())
        }
    }

    fn wire_body<T: serde::Serialize>(
        &self,
        body: &T,
        request: &CompletionRequest,
    ) -> Result<bytes::Bytes, CoreError> {
        if let Some(model) = &self.copilot_model {
            model.wire_body(body, request, &self.config)
        } else if super::vertex::is_anthropic(&self.config) {
            serialized_json_body(
                &super::vertex::anthropic_body(body)?,
                "Vertex Claude request",
            )
        } else {
            serialized_json_body(body, "Anthropic request")
        }
    }

    fn resolve_output_capacity(
        &self,
        request: &CompletionRequest,
    ) -> Result<CompletionRequest, CoreError> {
        let mut resolved = request.clone();
        resolved.service_tier = self.config.service_tier(request);
        if resolved.max_tokens.is_none() {
            // The native API requires max_tokens; use the current catalog for
            // its exact route. Custom gateways retain their own default contract.
            resolved.max_tokens = resolve_model_contract(
                self.config.provider_type,
                self.config.base_url.as_deref(),
                ReasoningApiStyle::AnthropicMessages,
                &request.model,
            )
            .max_output_tokens;
        }
        if self.copilot_model.is_none() {
            validate_thinking_request(&resolved)?;
        }
        Ok(resolved)
    }

    fn api_key(&self) -> Result<&str, CoreError> {
        self.config
            .api_key
            .as_deref()
            .ok_or_else(|| CoreError::Llm("Anthropic API key not configured".to_string()))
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
        let message = serde_json::from_str::<AnthropicErrorResponse>(&body)
            .map(|e| e.error.message)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_screen_results_return_images_under_the_matching_tool_use_ids() {
        let mut assistant = Message::text(Role::Assistant, "");
        assistant.tool_calls = Some(
            ["call-a", "call-b"]
                .iter()
                .map(|id| ToolCallRequest {
                    id: (*id).into(),
                    name: "computer_use".into(),
                    arguments: r#"{"action":"observe","target":{"kind":"window"}}"#.into(),
                    thought_signature: None,
                })
                .collect(),
        );
        let mut history = vec![
            Message::text(Role::User, "Inspect both captures"),
            assistant,
            Message::text_with_name(Role::Tool, "first window", "call-a"),
            Message::text_with_name(Role::Tool, "second tab", "call-b"),
        ];
        let mut evidence = Message::text(Role::User, "independent evidence");
        for data in ["pixels-b", "pixels-a", "user-image"] {
            evidence.parts.push(ContentPart::Image {
                media_type: "image/png".into(),
                data: data.into(),
            });
        }
        history.push(
            evidence.with_screen_tool_parts(vec![(1..2, "call-b".into()), (2..3, "call-a".into())]),
        );
        let (_, messages) = convert_messages(&history);
        let wire = serde_json::to_value(messages).unwrap();
        assert_eq!(wire[2]["content"][0]["tool_use_id"], "call-a");
        assert_eq!(wire[2]["content"][0]["content"][0]["text"], "first window");
        assert_eq!(
            wire[2]["content"][0]["content"][1]["source"]["data"],
            "pixels-a"
        );
        assert_eq!(
            wire[2]["content"][1]["content"][1]["source"]["data"],
            "pixels-b"
        );
        assert_eq!(wire[3]["content"][0]["text"], "independent evidence");
        assert_eq!(wire[3]["content"][1]["source"]["data"], "user-image");
        assert_eq!(wire.to_string().matches("pixels-a").count(), 1);
        // Stored or user-supplied messages cannot claim a tool-result binding.
        let restored: Vec<Message> =
            serde_json::from_value(serde_json::to_value(history).unwrap()).unwrap();
        let (_, messages) = convert_messages(&restored);
        let wire = serde_json::to_value(messages).unwrap();
        assert_eq!(wire[2]["content"][0]["content"], "first window");
        assert_eq!(wire[3]["content"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn attachment_only_user_turn_omits_empty_text_blocks() {
        for text in ["", " \n"] {
            let mut message = Message::text(Role::User, text);
            message.parts.push(ContentPart::Image {
                media_type: "image/png".into(),
                data: "fixture-image".into(),
            });
            let (_, converted) = convert_messages(&[message]);
            let wire = serde_json::to_value(converted).unwrap();
            assert_eq!(wire[0]["content"].as_array().unwrap().len(), 1);
            assert_eq!(wire[0]["content"][0]["type"], "image");
        }
    }

    #[tokio::test]
    async fn model_discovery_reads_account_pages_and_filters_explicit_retirement() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for page in 0..2 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut bytes = Vec::new();
                while !bytes.windows(4).any(|part| part == b"\r\n\r\n") {
                    let mut buffer = [0; 1024];
                    let count = socket.read(&mut buffer).await.unwrap();
                    assert!(count > 0);
                    bytes.extend_from_slice(&buffer[..count]);
                }
                let request = String::from_utf8(bytes).unwrap();
                assert!(request.starts_with("GET /v1/models?limit=100"));
                assert!(request.contains("x-api-key: fixture"));
                if page == 1 {
                    assert!(request.contains("after_id=page-one"));
                }
                let value = if page == 0 {
                    serde_json::json!({"data":[{"id":"future-model","lifecycle":"active"},{"id":"retired-model","lifecycle":"retired"}],"has_more":true,"last_id":"page-one"})
                } else {
                    serde_json::json!({"data":[{"id":"still-supported","lifecycle":"deprecated"}],"has_more":false})
                };
                let body = value.to_string();
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            }
        });
        let provider = AnthropicProvider::new(ProviderConfig {
            provider_type: super::super::ProviderType::Anthropic,
            base_url: Some(format!("http://{address}/v1")),
            api_key: Some("fixture".into()),
            org_id: None,
            timeout_secs: Some(5),
            streaming: Default::default(),
        })
        .unwrap();
        assert_eq!(
            provider.list_models().await.unwrap(),
            ["future-model", "still-supported"]
        );
        server.await.unwrap();
    }

    #[test]
    fn deepseek_anthropic_base_uses_the_sdk_v1_messages_path() {
        let provider = AnthropicProvider::new(ProviderConfig {
            provider_type: super::super::ProviderType::DeepSeek,
            api_key: Some("test".to_string()),
            base_url: Some("https://api.deepseek.com/anthropic".to_string()),
            org_id: None,
            timeout_secs: None,
            streaming: Default::default(),
        })
        .expect("DeepSeek Anthropic provider");

        assert_eq!(
            provider.messages_url(),
            "https://api.deepseek.com/anthropic/v1/messages"
        );
    }

    #[test]
    fn provider_native_search_uses_server_tool_without_duplicate_local_search() {
        let local = ToolDefinition {
            name: crate::llm::native_search::LOCAL_WEB_SEARCH_TOOL.to_string(),
            description: "Local search".to_string(),
            parameters: serde_json::json!({"type": "object"}),
        };
        let file_tool = ToolDefinition {
            name: "read_file".to_string(),
            description: "Read file".to_string(),
            parameters: serde_json::json!({"type": "object"}),
        };
        let marker = crate::llm::native_search::NativeSearchPlan::resolve(
            crate::llm::native_search::SearchExecutionMode::ProviderNative,
            crate::llm::ProviderType::Anthropic,
            None,
            "claude-sonnet-5",
        )
        .marker()
        .unwrap();

        let tools = convert_tools(&[local, file_tool, marker], true);

        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0]["name"], "read_file");
        assert_eq!(tools[0]["cache_control"]["type"], "ephemeral");
        assert_eq!(tools[1]["type"], "web_search_20260209");
        assert_eq!(tools[1]["name"], "web_search");
    }

    #[tokio::test]
    async fn interleaved_tool_blocks_keep_arguments_with_their_declared_tool() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let events = [
            serde_json::json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"read-call","name":"read_file","input":{}}}),
            serde_json::json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"shell-call","name":"run_shell","input":{}}}),
            serde_json::json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"path\":\"README.md\"}"}}),
            serde_json::json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"command\":\"git status --short\"}"}}),
            serde_json::json!({"type":"content_block_stop","index":0}),
            serde_json::json!({"type":"content_block_stop","index":1}),
            serde_json::json!({"type":"message_delta","delta":{"stop_reason":"tool_use"}}),
            serde_json::json!({"type":"message_stop"}),
        ];
        let body = events
            .iter()
            .map(|event| {
                format!(
                    "event: {}\ndata: {event}\n\n",
                    event["type"].as_str().unwrap()
                )
            })
            .collect::<String>();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                let mut buffer = [0; 1024];
                let count = socket.read(&mut buffer).await.unwrap();
                assert!(count > 0);
                request.extend_from_slice(&buffer[..count]);
            }
            let response = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        let response = reqwest::Client::new()
            .get(format!("http://{address}"))
            .send()
            .await
            .unwrap();
        let (tx, mut rx) = mpsc::channel(32);
        parse_anthropic_stream(
            response,
            tx,
            super::super::native_search::SearchExecutionMode::NexaRouter,
            Duration::from_secs(5),
            None,
        )
        .await
        .unwrap();
        let mut argument_deltas = Vec::new();
        while let Some(item) = rx.recv().await {
            if let AnthropicParsedStreamItem::Chunk(chunk) = item.unwrap() {
                if let Some(delta) = chunk
                    .tool_call_delta
                    .filter(|delta| !delta.arguments_delta.is_empty())
                {
                    argument_deltas.push(delta);
                }
            }
        }
        server.await.unwrap();
        assert_eq!(argument_deltas.len(), 2);
        assert_eq!(argument_deltas[0].id, "read-call");
        assert_eq!(argument_deltas[0].name.as_deref(), Some("read_file"));
        assert_eq!(
            argument_deltas[0].arguments_delta.to_string(),
            r#"{"path":"README.md"}"#
        );
        assert_eq!(argument_deltas[1].id, "shell-call");
        assert_eq!(argument_deltas[1].name.as_deref(), Some("run_shell"));
    }

    #[test]
    fn provider_native_search_errors_do_not_fall_back_to_local_search() {
        let mut pending = HashMap::from([(
            "srvtoolu_1".to_string(),
            serde_json::json!({"query": "Nexa"}),
        )]);
        let error = drain_server_search_fallbacks(
            &mut pending,
            crate::llm::native_search::SearchExecutionMode::ProviderNative,
        )
        .expect_err("provider-native mode must fail closed");
        assert!(error
            .to_string()
            .contains("local search fallback is disabled"));
        assert_eq!(pending.len(), 1);

        let fallbacks = drain_server_search_fallbacks(
            &mut pending,
            crate::llm::native_search::SearchExecutionMode::Auto,
        )
        .expect("auto mode may use Nexa Router");
        assert_eq!(fallbacks.len(), 1);
        assert!(pending.is_empty());
    }

    #[test]
    fn signed_and_redacted_thinking_blocks_replay_in_provider_order() {
        let replay_blocks = vec![
            super::super::provider_turn::AnthropicThinkingBlock::Thinking {
                thinking: "private".to_string(),
                signature: "signed".to_string(),
            },
            super::super::provider_turn::AnthropicThinkingBlock::RedactedThinking {
                data: "opaque".to_string(),
            },
        ];
        let mut message = Message::text(Role::Assistant, "");
        message.tool_calls = Some(vec![ToolCallRequest {
            id: "toolu_1".to_string(),
            name: "lookup".to_string(),
            arguments: "{}".to_string(),
            thought_signature: super::super::provider_turn::encode_anthropic_thinking_blocks(
                &replay_blocks,
            ),
        }]);

        let (_, messages) = convert_messages(&[message]);
        let value = serde_json::to_value(messages).unwrap();

        assert_eq!(value[0]["content"][0]["type"], "thinking");
        assert_eq!(value[0]["content"][0]["signature"], "signed");
        assert_eq!(value[0]["content"][1]["type"], "redacted_thinking");
        assert_eq!(value[0]["content"][1]["data"], "opaque");
        assert_eq!(value[0]["content"][2]["type"], "tool_use");
    }

    #[test]
    fn paused_turn_replays_hosted_blocks_and_drops_client_drafts() {
        let source_blocks = vec![
            serde_json::json!({"type":"text","text":"Searching"}),
            serde_json::json!({
                "type":"server_tool_use",
                "id":"srvtoolu_1",
                "name":"web_search",
                "input":{"query":"Nexa"}
            }),
            serde_json::json!({
                "type":"web_search_tool_result",
                "tool_use_id":"srvtoolu_1",
                "content":[{"type":"web_search_result","url":"https://example.com"}]
            }),
            serde_json::json!({
                "type":"tool_use",
                "id":"toolu_draft",
                "name":"write_file",
                "input":{"path":"draft.txt"}
            }),
        ];
        let expected_blocks = source_blocks[..3].to_vec();
        let payload =
            anthropic_pause_replay_payload(Some(&FinishReason::ProviderPause), source_blocks)
                .expect("pause_turn should retain replayable provider blocks");
        let route = super::super::provider_turn::RouteSnapshot {
            provider_endpoint_id: "anthropic-public".to_string(),
            provider_family: "anthropic".to_string(),
            api_style: ReasoningApiStyle::AnthropicMessages,
            model_id: "claude-sonnet-5".to_string(),
            reasoning_profile_id: "anthropic-test".to_string(),
            reasoning_profile_version: 1,
            replay_policy:
                super::super::reasoning_profile::ReasoningReplayPolicy::RequiredOnToolCall,
        };
        let mut message = Message::text(Role::Assistant, "Searching");
        message.set_provider_turn(
            super::super::provider_turn::ProviderTurnEnvelope::capture_with_replay_payload(
                "turn-item",
                "sample",
                route,
                "Searching",
                None,
                None,
                Vec::new(),
                false,
                Some(payload),
            ),
        );

        let (_, converted) = convert_messages(&[message]);
        let value = serde_json::to_value(converted).expect("Anthropic messages");

        assert_eq!(
            value[0]["content"],
            serde_json::Value::Array(expected_blocks)
        );
        assert!(anthropic_pause_replay_payload(
            Some(&FinishReason::Stop),
            vec![serde_json::json!({"type":"text","text":"done"})],
        )
        .is_none());
        assert!(anthropic_pause_replay_payload(
            Some(&FinishReason::ProviderPause),
            vec![serde_json::json!({"type":"text","text":"still working"})],
        )
        .is_none());
    }

    #[test]
    fn server_search_blocks_and_citations_are_forward_compatible() {
        let response: AnthropicResponse = serde_json::from_value(serde_json::json!({
            "content": [
                {
                    "type": "server_tool_use",
                    "id": "srvtoolu_1",
                    "name": "web_search",
                    "input": {"query": "Nexa"}
                },
                {
                    "type": "web_search_tool_result",
                    "tool_use_id": "srvtoolu_1",
                    "content": [{
                        "type": "web_search_result",
                        "url": "https://example.com/nexa",
                        "title": "Nexa"
                    }]
                },
                {
                    "type": "text",
                    "text": "Grounded answer",
                    "citations": [{
                        "type": "web_search_result_location",
                        "url": "https://example.com/nexa",
                        "title": "Nexa",
                        "cited_text": "Grounded answer",
                        "encrypted_index": "opaque"
                    }]
                }
            ],
            "stop_reason": "end_turn"
        }))
        .expect("server search response");

        assert_eq!(response.content.len(), 3);
        let AnthropicResponseBlock::Text { citations, .. } = &response.content[2] else {
            panic!("expected text block");
        };
        let evidence = crate::llm::native_search::SearchEvidence {
            dialect: crate::model_catalog::NativeSearchDialect::AnthropicServerTool,
            query: None,
            citations: citations
                .iter()
                .filter_map(|citation| match citation {
                    AnthropicCitation::WebSearchResultLocation { url, title } => {
                        Some(crate::llm::native_search::SearchCitation {
                            url: url.clone(),
                            title: title.clone(),
                            start_index: None,
                            end_index: None,
                        })
                    }
                    AnthropicCitation::Unknown => None,
                })
                .collect(),
        };
        assert!(
            crate::llm::native_search::render_citation_appendix(&evidence)
                .contains("[Nexa](https://example.com/nexa)")
        );
    }

    fn cacheable_message(
        role: Role,
        content: impl Into<String>,
        stability: crate::llm::PromptStability,
        boundary: crate::llm::CacheBoundaryHint,
    ) -> Message {
        Message::text(role, content).with_prompt_cache_hint(stability, boundary)
    }

    fn request_with_messages(
        messages: Vec<Message>,
        tools: Option<Vec<ToolDefinition>>,
    ) -> CompletionRequest {
        CompletionRequest {
            model: "claude-sonnet-4-5".to_string(),
            messages,
            temperature: Some(0.2),
            max_tokens: Some(1024),
            tools,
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

    #[test]
    fn fast_speed_uses_the_anthropic_messages_field_and_beta_when_required() {
        use crate::model_catalog::ServiceTier;
        let mut provider = AnthropicProvider::new(ProviderConfig {
            provider_type: super::super::ProviderType::Anthropic,
            base_url: None,
            api_key: None,
            org_id: None,
            timeout_secs: None,
            streaming: Default::default(),
        })
        .unwrap();
        let mut request = request_with_messages(vec![], None);
        request.service_tier = Some(ServiceTier::Fast);
        for (model, supported, beta) in [
            ("claude-opus-5-5", true, false),
            ("claude-opus-5", true, true),
            ("claude-sonnet-5-5", false, false),
        ] {
            request.model = model.into();
            let resolved = provider.resolve_output_capacity(&request).unwrap();
            let body =
                serde_json::to_value(build_request_body(&resolved, None, vec![], true)).unwrap();
            assert_eq!(body["speed"].as_str(), supported.then_some("fast"));
            let authorized = provider
                .authorize(
                    reqwest::Client::new().post("https://api.anthropic.com/v1/messages"),
                    "test",
                    &request,
                )
                .build()
                .unwrap();
            assert_eq!(
                authorized.headers()["anthropic-beta"]
                    .to_str()
                    .unwrap()
                    .contains("fast-mode-2026-02-01"),
                beta
            );
        }
        provider.config.base_url = Some("https://private.example/v1".into());
        request.model = "claude-opus-5-5".into();
        assert_eq!(
            provider
                .resolve_output_capacity(&request)
                .unwrap()
                .service_tier,
            None
        );
    }

    #[test]
    fn automatic_output_uses_endpoint_capacity_without_a_4096_fallback() {
        let mut provider = AnthropicProvider::new(ProviderConfig {
            provider_type: super::super::ProviderType::Anthropic,
            base_url: None,
            api_key: None,
            org_id: None,
            timeout_secs: None,
            streaming: Default::default(),
        })
        .unwrap();
        let mut request = request_with_messages(vec![Message::text(Role::User, "hello")], None);
        request.model = "claude-fable-5-1".into();
        request.max_tokens = None;
        let resolved = provider.resolve_output_capacity(&request).unwrap();
        assert_eq!(resolved.max_tokens, Some(128_000));
        let (system, messages) = convert_messages(&resolved.messages);
        let body =
            serde_json::to_value(build_request_body(&resolved, system, messages, true)).unwrap();
        assert_eq!(body["max_tokens"], 128_000);

        provider.config.base_url = Some("https://private.example/v1".into());
        let resolved = provider.resolve_output_capacity(&request).unwrap();
        assert_eq!(resolved.max_tokens, None);
        let (system, messages) = convert_messages(&resolved.messages);
        let body =
            serde_json::to_value(build_request_body(&resolved, system, messages, false)).unwrap();
        assert!(body.get("max_tokens").is_none());
        request.max_tokens = Some(24_000);
        assert_eq!(
            provider
                .resolve_output_capacity(&request)
                .unwrap()
                .max_tokens,
            Some(24_000)
        );
        request.model = "claude-sonnet-4-5".into();
        request.max_tokens = Some(1024);
        request.thinking_budget = Some(2000);
        assert!(provider
            .resolve_output_capacity(&request)
            .unwrap_err()
            .to_string()
            .contains("must exceed"));
    }

    #[tokio::test]
    async fn absent_credentials_do_not_claim_static_models_are_live_discovery() {
        let provider = AnthropicProvider::new(ProviderConfig {
            provider_type: super::super::ProviderType::Anthropic,
            base_url: None,
            api_key: None,
            org_id: None,
            timeout_secs: None,
            streaming: Default::default(),
        })
        .unwrap();
        assert!(provider.list_models().await.is_err());
    }

    #[test]
    fn system_cache_control_stays_on_stable_first_block() {
        let messages = vec![
            cacheable_message(
                Role::System,
                "stable prompt",
                crate::llm::PromptStability::Stable,
                crate::llm::CacheBoundaryHint::PolicyEnd,
            ),
            Message::text(Role::System, "runtime date"),
            cacheable_message(
                Role::User,
                "hello",
                crate::llm::PromptStability::Replayable,
                crate::llm::CacheBoundaryHint::ReplayableTurnTail,
            ),
        ];

        let (system, api_messages) = convert_messages(&messages);
        let system_json = serde_json::to_value(system.unwrap()).unwrap();
        assert_eq!(
            system_json[0]["cache_control"],
            serde_json::json!({"type": "ephemeral"})
        );
        assert!(system_json[1].get("cache_control").is_none());

        let messages_json = serde_json::to_value(api_messages).unwrap();
        assert_eq!(
            messages_json[0]["content"][0]["cache_control"],
            serde_json::json!({"type": "ephemeral"})
        );
    }

    #[test]
    fn tool_cache_control_is_kept_when_system_has_volatile_blocks() {
        let tool = ToolDefinition {
            name: "search".into(),
            description: "Search".into(),
            parameters: serde_json::json!({"type":"object"}),
        };
        let messages = vec![
            cacheable_message(
                Role::System,
                "stable prompt",
                crate::llm::PromptStability::Stable,
                crate::llm::CacheBoundaryHint::PolicyEnd,
            ),
            Message::text(Role::System, "runtime plan"),
            cacheable_message(
                Role::User,
                "hello",
                crate::llm::PromptStability::Replayable,
                crate::llm::CacheBoundaryHint::ReplayableTurnTail,
            ),
        ];
        let (system, api_messages) = convert_messages(&messages);
        let body = build_request_body(
            &request_with_messages(messages, Some(vec![tool])),
            system,
            api_messages,
            false,
        );
        let body_json = serde_json::to_value(body).unwrap();
        assert_eq!(
            body_json["tools"][0]["cache_control"],
            serde_json::json!({"type": "ephemeral"})
        );
    }

    #[test]
    fn cache_breakpoints_share_one_request_wide_limit_with_tools() {
        let tool = ToolDefinition {
            name: "search".into(),
            description: "Search".into(),
            parameters: serde_json::json!({"type":"object"}),
        };
        let messages = vec![
            cacheable_message(
                Role::System,
                "stable policy",
                crate::llm::PromptStability::Stable,
                crate::llm::CacheBoundaryHint::PolicyEnd,
            ),
            cacheable_message(
                Role::User,
                "turn one",
                crate::llm::PromptStability::Replayable,
                crate::llm::CacheBoundaryHint::ReplayableTurnTail,
            ),
            cacheable_message(
                Role::User,
                "turn two",
                crate::llm::PromptStability::Replayable,
                crate::llm::CacheBoundaryHint::ReplayableTurnTail,
            ),
            cacheable_message(
                Role::User,
                "turn three",
                crate::llm::PromptStability::Replayable,
                crate::llm::CacheBoundaryHint::ReplayableTurnTail,
            ),
        ];

        let (system, api_messages) = convert_messages(&messages);
        let body = build_request_body(
            &request_with_messages(messages, Some(vec![tool])),
            system,
            api_messages,
            false,
        );
        let body_json = serde_json::to_value(body).unwrap();

        fn count_cache_controls(value: &serde_json::Value) -> usize {
            match value {
                serde_json::Value::Array(values) => values.iter().map(count_cache_controls).sum(),
                serde_json::Value::Object(object) => {
                    usize::from(object.contains_key("cache_control"))
                        + object.values().map(count_cache_controls).sum::<usize>()
                }
                _ => 0,
            }
        }

        assert_eq!(count_cache_controls(&body_json), MAX_CACHE_BREAKPOINTS);
        assert_eq!(
            body_json["tools"][0]["cache_control"],
            serde_json::json!({"type": "ephemeral"})
        );
        assert!(body_json["messages"][2]["content"][0]
            .get("cache_control")
            .is_none());
    }

    #[test]
    fn non_leading_system_messages_are_user_context_not_top_level_system() {
        let messages = vec![
            Message::text(Role::System, "stable prompt"),
            Message::text(Role::User, "question"),
            Message::text(Role::System, "runtime tail"),
        ];

        let (system, api_messages) = convert_messages(&messages);
        let system_json = serde_json::to_value(system.unwrap()).unwrap();
        let messages_json = serde_json::to_value(api_messages).unwrap();

        assert_eq!(system_json.as_array().expect("system blocks").len(), 1);
        assert_eq!(system_json[0]["text"], "stable prompt");
        assert_eq!(messages_json[0]["role"], "user");
        assert_eq!(messages_json[0]["content"], "question");
        assert_eq!(messages_json[1]["role"], "user");
        assert_eq!(messages_json[1]["content"], "runtime tail");
    }

    #[test]
    fn user_cache_control_stays_on_original_user_not_tool_result() {
        let mut assistant = Message::text(Role::Assistant, "");
        assistant.tool_calls = Some(vec![ToolCallRequest {
            id: "call-1".to_string(),
            name: "search".to_string(),
            arguments: "{}".to_string(),
            thought_signature: None,
        }]);
        let mut tool = Message::text(Role::Tool, "tool result");
        tool.name = Some("call-1".to_string());
        let messages = vec![
            Message::text(Role::System, "stable prompt"),
            cacheable_message(
                Role::User,
                "original request",
                crate::llm::PromptStability::Replayable,
                crate::llm::CacheBoundaryHint::ReplayableTurnTail,
            ),
            assistant,
            tool,
        ];

        let (_system, api_messages) = convert_messages(&messages);
        let messages_json = serde_json::to_value(api_messages).unwrap();

        assert_eq!(
            messages_json[0]["content"][0]["cache_control"],
            serde_json::json!({"type": "ephemeral"})
        );
        assert!(messages_json[2]["content"][0]
            .get("cache_control")
            .is_none());
    }

    #[test]
    fn opus_48_uses_adaptive_thinking_effort() {
        let messages = vec![Message::text(Role::User, "solve it")];
        let (_, api_messages) = convert_messages(&messages);
        let mut request = request_with_messages(messages, None);
        request.model = "claude-opus-4-8".to_string();
        request.reasoning_effort = Some(ReasoningEffort::XHigh);

        let body = build_request_body(&request, None, api_messages, false);
        let body_json = serde_json::to_value(body).unwrap();

        assert_eq!(
            body_json["thinking"],
            serde_json::json!({"type": "adaptive"})
        );
        assert_eq!(
            body_json["output_config"],
            serde_json::json!({"effort": "xhigh"})
        );
        assert!(body_json.get("temperature").is_none());
        assert!(body_json["thinking"].get("budget_tokens").is_none());
    }

    #[test]
    fn fable_5_uses_adaptive_thinking_effort() {
        let messages = vec![Message::text(Role::User, "solve it")];
        let (_, api_messages) = convert_messages(&messages);
        let mut request = request_with_messages(messages, None);
        request.model = "claude-fable-5".to_string();
        request.reasoning_effort = Some(ReasoningEffort::Max);

        let body = build_request_body(&request, None, api_messages, false);
        let body_json = serde_json::to_value(body).unwrap();

        assert_eq!(
            body_json["thinking"],
            serde_json::json!({"type": "adaptive"})
        );
        assert_eq!(
            body_json["output_config"],
            serde_json::json!({"effort": "max"})
        );
        assert!(body_json.get("temperature").is_none());
        assert!(body_json["thinking"].get("budget_tokens").is_none());
    }

    #[test]
    fn fable_51_uses_always_on_adaptive_thinking_and_handles_changed_history() {
        for model in ["claude-fable-5-1", "claude-fable-5-2", "claude-mythos-5-2"] {
            let messages = vec![Message::text(Role::User, "solve it")];
            let (_, api_messages) = convert_messages(&messages);
            let mut request = request_with_messages(messages, None);
            request.thinking_budget = Some(2048);
            request.model = model.to_string();
            request.reasoning_enabled = Some(false);
            request.reasoning_effort = Some(ReasoningEffort::None);
            let body = serde_json::to_value(build_request_body(&request, None, api_messages, true))
                .unwrap();
            assert_eq!(body["thinking"]["type"], "adaptive");
            assert_eq!(
                body["thinking"]["block_binding"]["prefix_mismatch_behavior"],
                "drop_block"
            );
            assert!(body["thinking"].get("budget_tokens").is_none());
            assert!(body.get("temperature").is_none());
            assert_eq!(body["output_config"]["effort"], "low");
            assert!(anthropic_beta_headers(&request.model)
                .contains("thinking-binding-controls-2026-08-01"));
        }
    }

    #[test]
    fn opus55_preserves_adaptive_thinking_and_visible_progress() {
        for effort in [
            None,
            Some(ReasoningEffort::None),
            Some(ReasoningEffort::Max),
        ] {
            let messages = vec![Message::text(Role::User, "solve it")];
            let (_, api_messages) = convert_messages(&messages);
            let mut request = request_with_messages(messages, None);
            request.model = "claude-opus-5-5".into();
            request.reasoning_enabled = Some(false);
            request.reasoning_effort = effort.clone();
            request.thinking_budget = Some(2048);
            let body = serde_json::to_value(build_request_body(&request, None, api_messages, true))
                .unwrap();
            assert_eq!(body["thinking"]["type"], "adaptive");
            assert_eq!(body["thinking"]["display"], "summarized");
            assert_eq!(
                body["thinking"]["block_binding"]["prefix_mismatch_behavior"],
                "drop_block"
            );
            assert_eq!(
                body["output_config"]["effort"],
                match effort {
                    None => "medium",
                    Some(ReasoningEffort::None) => "low",
                    _ => "max",
                }
            );
            assert!(body["thinking"].get("budget_tokens").is_none());
            assert!(body.get("temperature").is_none());
            assert!(anthropic_beta_headers(&request.model)
                .contains("thinking-binding-controls-2026-08-01"));
        }
    }

    #[test]
    fn opus_48_prefers_adaptive_thinking_over_budget() {
        let messages = vec![Message::text(Role::User, "solve it")];
        let (_, api_messages) = convert_messages(&messages);
        let mut request = request_with_messages(messages, None);
        request.model = "claude-opus-4-8".to_string();
        request.thinking_budget = Some(10_000);

        let body = build_request_body(&request, None, api_messages, false);
        let body_json = serde_json::to_value(body).unwrap();

        assert_eq!(
            body_json["thinking"],
            serde_json::json!({"type": "adaptive"})
        );
        assert_eq!(
            body_json["output_config"],
            serde_json::json!({"effort": "high"})
        );
        assert!(body_json["thinking"].get("budget_tokens").is_none());
        assert_eq!(body_json["max_tokens"], 1024);
    }

    #[test]
    fn opus_48_omits_temperature_without_thinking() {
        let messages = vec![Message::text(Role::User, "answer directly")];
        let (_, api_messages) = convert_messages(&messages);
        let mut request = request_with_messages(messages, None);
        request.model = "claude-opus-4-8".to_string();

        let body = build_request_body(&request, None, api_messages, false);
        let body_json = serde_json::to_value(body).unwrap();

        assert!(body_json.get("temperature").is_none());
        assert!(body_json.get("thinking").is_none());
        assert!(body_json.get("output_config").is_none());
    }

    #[test]
    fn sonnet_45_uses_budget_thinking() {
        let messages = vec![Message::text(Role::User, "solve it")];
        let (_, api_messages) = convert_messages(&messages);
        let mut request = request_with_messages(messages, None);
        request.model = "claude-sonnet-4-5".to_string();
        request.thinking_budget = Some(2_000);
        request.max_tokens = Some(12_000);

        let body = build_request_body(&request, None, api_messages, false);
        let body_json = serde_json::to_value(body).unwrap();

        assert_eq!(
            body_json["thinking"],
            serde_json::json!({"type": "enabled", "budget_tokens": 2000})
        );
        assert!(body_json.get("output_config").is_none());
        assert!(body_json.get("temperature").is_none());
        assert_eq!(body_json["max_tokens"], 12_000);
    }

    #[test]
    fn anthropic_usage_deserializes_cache_tokens() {
        let usage: AnthropicUsage = serde_json::from_value(serde_json::json!({
            "input_tokens": 100,
            "output_tokens": 25,
            "cache_read_input_tokens": 80,
            "cache_creation_input_tokens": 10
        }))
        .unwrap();

        assert_eq!(usage.cache_read_input_tokens, Some(80));
        assert_eq!(usage.cache_creation_input_tokens, Some(10));
    }

    #[test]
    fn anthropic_terminal_reason_has_priority_over_tool_content() {
        assert_eq!(
            normalized_finish_reason(Some("max_tokens"), true),
            FinishReason::Length
        );
        assert_eq!(
            normalized_finish_reason(Some("tool_use"), true),
            FinishReason::ToolCalls
        );
        assert_eq!(
            normalized_finish_reason(Some("pause_turn"), false),
            FinishReason::ProviderPause
        );
        assert_eq!(
            normalized_finish_reason(Some("model_context_window_exceeded"), false),
            FinishReason::ContextLimit
        );
        assert_eq!(
            normalized_finish_reason(Some("future_reason"), false),
            FinishReason::Unknown("future_reason".to_string())
        );
    }

    #[test]
    fn non_streaming_search_fallback_respects_terminal_reason() {
        let (pause, should_drain) =
            classify_non_streaming_search_terminal(Some("pause_turn"), false, true);
        assert_eq!(pause, FinishReason::ProviderPause);
        assert!(!should_drain);

        let (stop, should_drain) =
            classify_non_streaming_search_terminal(Some("end_turn"), false, true);
        assert_eq!(stop, FinishReason::Stop);
        assert!(should_drain);

        let (length, should_drain) =
            classify_non_streaming_search_terminal(Some("max_tokens"), false, true);
        assert_eq!(length, FinishReason::Length);
        assert!(!should_drain);
    }
}

#[async_trait]
impl LlmProvider for AnthropicProvider {
    fn manages_request_timeout(&self) -> bool {
        true
    }

    fn supports_document_input(
        &self,
        request: &CompletionRequest,
        document: &super::document::DocumentInput,
    ) -> bool {
        super::document::native_semantics(
            self.config.provider_type,
            self.config.base_url.as_deref(),
            super::reasoning_profile::ReasoningApiStyle::AnthropicMessages,
            &request.model,
            document,
        )
        .is_some()
    }

    fn name(&self) -> &str {
        if super::vertex::is_anthropic(&self.config) {
            "vertex"
        } else {
            "anthropic"
        }
    }

    fn stream_max_retries(&self) -> Option<u32> {
        self.config.streaming.stream_max_retries
    }

    fn prompt_cache_profile(&self, model: &str) -> super::prompt_cache::PromptCacheProfile {
        resolve_model_contract(
            self.config.provider_type,
            self.config.base_url.as_deref(),
            ReasoningApiStyle::AnthropicMessages,
            model,
        )
        .cache
        .clone()
    }

    fn reasoning_replay_policy(
        &self,
        model: &str,
    ) -> super::reasoning_profile::ReasoningReplayPolicy {
        resolve_model_contract(
            self.config.provider_type,
            self.config.base_url.as_deref(),
            ReasoningApiStyle::AnthropicMessages,
            model,
        )
        .reasoning
        .replay_policy
    }

    fn route_snapshot(&self, request: &CompletionRequest) -> super::provider_turn::RouteSnapshot {
        if let Some(model) = &self.copilot_model {
            return model.route(&self.config, request);
        }
        let contract = resolve_model_contract(
            self.config.provider_type,
            self.config.base_url.as_deref(),
            ReasoningApiStyle::AnthropicMessages,
            &request.model,
        );
        let mut snapshot = super::provider_turn::RouteSnapshot::from_profile_for_request(
            &contract.reasoning,
            request,
        );
        // Haiku's native assistant-block envelope remains replayable when
        // adaptive thinking is toggled. An OFF turn still captures its exact
        // text/tool blocks and prefix; it must not lose completed tool results
        // when a later request enables thinking on the same trusted route.
        if request.model.eq_ignore_ascii_case("claude-haiku-5-5")
            && contract.reasoning.id == "anthropic-signed-thinking-v1"
        {
            snapshot.replay_policy =
                super::reasoning_profile::ReasoningReplayPolicy::OpaqueSignature;
        }
        if !sonnet55::is_model(&request.model)
            && !request.model.eq_ignore_ascii_case("claude-haiku-5-5")
            && request.reasoning_enabled != Some(true)
            && request.reasoning_effort.is_none()
            && request.thinking_budget.is_none()
        {
            snapshot.replay_policy = super::reasoning_profile::ReasoningReplayPolicy::NotRequired;
        }
        snapshot
    }

    async fn list_models(&self) -> Result<Vec<String>, CoreError> {
        let transport = self.transport.for_request()?;
        let api_key = self.api_key()?;
        if super::vertex::is_anthropic(&self.config) {
            return super::vertex::list_models(
                &transport.client(),
                self.base_url(),
                api_key,
                self.request_timeout,
            )
            .await;
        }
        let url = self
            .messages_url()
            .strip_suffix("/messages")
            .unwrap_or(self.base_url())
            .to_owned()
            + "/models";
        let mut after: Option<String> = None;
        let mut cursors = HashSet::new();
        let mut models = Vec::new();
        loop {
            let mut request = transport
                .client()
                .get(&url)
                .header("x-api-key", api_key)
                .header("anthropic-version", ANTHROPIC_VERSION)
                .query(&[("limit", "100")]);
            if let Some(cursor) = &after {
                request = request.query(&[("after_id", cursor)]);
            }
            let response = with_request_timeout(request, self.request_timeout)
                .send()
                .await
                .map_err(|error| {
                    CoreError::Llm(format!(
                        "Model discovery failed: {}",
                        super::transport::describe_http_error(&error)
                    ))
                })?;
            let response = self.check_response(response).await?;
            let value: serde_json::Value = response.json().await.map_err(|error| {
                CoreError::Llm(format!(
                    "Invalid model catalog: {}",
                    super::transport::describe_http_error(&error)
                ))
            })?;
            let data = value["data"].as_array().ok_or_else(|| {
                CoreError::Llm("Anthropic model catalog has no data array".into())
            })?;
            models.extend(
                data.iter()
                    .filter(|item| item["lifecycle"] != "retired")
                    .filter_map(|item| item["id"].as_str())
                    .filter(|id| !id.trim().is_empty())
                    .map(str::to_owned),
            );
            if value["has_more"] != true {
                break;
            }
            let cursor = value["last_id"]
                .as_str()
                .filter(|id| !id.is_empty())
                .ok_or_else(|| {
                    CoreError::Llm("Anthropic model catalog omitted its continuation cursor".into())
                })?;
            if !cursors.insert(cursor.to_string()) {
                return Err(CoreError::Llm(
                    "Anthropic model catalog repeated a pagination cursor".into(),
                ));
            }
            after = Some(cursor.into());
        }
        models.sort();
        models.dedup();
        Ok(models)
    }

    async fn complete(&self, request: &CompletionRequest) -> Result<CompletionResponse, CoreError> {
        let transport = self.transport.for_request()?;
        let url = self.inference_url(&request.model, false)?;
        let api_key = self.api_key()?;
        crate::privacy::runtime::ensure_invocation_current()?;
        let projected = super::document::project_request(
            request,
            self.config.provider_type,
            self.config.base_url.as_deref(),
            super::reasoning_profile::ReasoningApiStyle::AnthropicMessages,
        );
        let request = projected.as_ref();
        let (system, messages) = convert_messages(&request.messages);
        let resolved_request = self.resolve_output_capacity(request)?;
        let body = build_request_body(&resolved_request, system, messages, false);
        let body_bytes = self.wire_body(&body, request)?;

        let response = with_request_timeout(
            self.authorize(transport.client().post(&url), api_key, request)
                .header("Content-Type", "application/json")
                .body(body_bytes),
            super::request_timeout::for_model(&self.config, &request.model, DEFAULT_TIMEOUT_SECS),
        )
        .send()
        .await
        .inspect_err(|error| {
            transport.record_transport_failure(error);
        })
        .map_err(|e| super::transport::classify_http_error(&e, "Request failed"))?;

        let status = response.status().as_u16();
        let response = match self.check_response(response).await {
            Ok(response) => response,
            Err(error) => {
                if let Some(fallback) =
                    super::document::rejected_document_fallback(request, status, &error)
                {
                    tracing::info!(
                        "Provider rejected native document input; retrying local extraction once"
                    );
                    return Box::pin(self.complete(&fallback)).await;
                }
                return Err(error);
            }
        };

        let raw_response: serde_json::Value = response
            .json()
            .await
            .inspect_err(|error| {
                transport.record_transport_failure(error);
            })
            .map_err(|e| super::transport::classify_http_error(&e, "Failed to parse response"))?;
        let raw_content_blocks = raw_response
            .get("content")
            .and_then(serde_json::Value::as_array)
            .cloned()
            .unwrap_or_default();
        let resp: AnthropicResponse = serde_json::from_value(raw_response)
            .map_err(|e| CoreError::Llm(format!("Failed to decode response: {e}")))?;
        transport.record_transport_success();

        // Extract text, thinking, and tool calls from content blocks.
        let mut text_parts = Vec::new();
        let mut tool_calls = Vec::new();
        let mut thinking_parts = Vec::new();
        let mut thinking_blocks = Vec::new();
        let mut pending_server_searches = HashMap::<String, serde_json::Value>::new();
        let mut completed_server_searches = HashSet::<String>::new();
        let mut citations = Vec::new();
        let search_mode = anthropic_search_mode(request);

        for block in resp.content {
            match block {
                AnthropicResponseBlock::Text {
                    text,
                    citations: block_citations,
                } => {
                    text_parts.push(text);
                    citations.extend(block_citations);
                }
                AnthropicResponseBlock::Thinking {
                    thinking,
                    signature,
                } => {
                    if let Some(signature) = signature.filter(|value| !value.trim().is_empty()) {
                        thinking_blocks.push(
                            super::provider_turn::AnthropicThinkingBlock::Thinking {
                                thinking: thinking.clone(),
                                signature,
                            },
                        );
                    }
                    thinking_parts.push(thinking);
                }
                AnthropicResponseBlock::RedactedThinking { data } => {
                    if !data.trim().is_empty() {
                        thinking_blocks.push(
                            super::provider_turn::AnthropicThinkingBlock::RedactedThinking { data },
                        );
                    }
                }
                AnthropicResponseBlock::ToolUse { id, name, input } => {
                    tool_calls.push(ToolCallRequest {
                        id,
                        name,
                        arguments: serde_json::to_string(&input).unwrap_or_default(),
                        thought_signature: None,
                    });
                }
                AnthropicResponseBlock::ServerToolUse { id, name, input } => {
                    if name == super::native_search::LOCAL_WEB_SEARCH_TOOL {
                        pending_server_searches.insert(id, input);
                    }
                }
                AnthropicResponseBlock::WebSearchToolResult {
                    tool_use_id,
                    content,
                } => {
                    if content.is_array() {
                        completed_server_searches.insert(tool_use_id);
                    }
                }
                AnthropicResponseBlock::Unknown => {}
            }
        }

        for completed in completed_server_searches {
            pending_server_searches.remove(&completed);
        }
        let (mut finish_reason, should_drain_search_fallbacks) =
            classify_non_streaming_search_terminal(
                resp.stop_reason.as_deref(),
                !tool_calls.is_empty(),
                !pending_server_searches.is_empty(),
            );
        if should_drain_search_fallbacks {
            tool_calls.extend(
                drain_server_search_fallbacks(&mut pending_server_searches, search_mode)?
                    .into_iter()
                    .map(|(id, input)| ToolCallRequest {
                        id,
                        name: super::native_search::LOCAL_WEB_SEARCH_TOOL.to_string(),
                        arguments: serde_json::to_string(&input)
                            .unwrap_or_else(|_| "{}".to_string()),
                        thought_signature: None,
                    }),
            );
            finish_reason = FinishReason::ToolCalls;
        }
        if let Some(first_tool_call) = tool_calls.first_mut() {
            first_tool_call.thought_signature =
                super::provider_turn::encode_anthropic_thinking_blocks(&thinking_blocks);
        }

        let evidence = super::native_search::SearchEvidence {
            dialect: crate::model_catalog::NativeSearchDialect::AnthropicServerTool,
            query: None,
            citations: citations
                .into_iter()
                .filter_map(|citation| match citation {
                    AnthropicCitation::WebSearchResultLocation { url, title } => {
                        Some(super::native_search::SearchCitation {
                            url,
                            title,
                            start_index: None,
                            end_index: None,
                        })
                    }
                    AnthropicCitation::Unknown => None,
                })
                .collect(),
        };
        let citation_appendix = super::native_search::render_citation_appendix(&evidence);

        let prefix = if should_drain_search_fallbacks {
            None
        } else {
            sonnet55::request_prefix(&body)
        };
        let provider_replay =
            sonnet55::replay_payload(Some(&finish_reason), raw_content_blocks, prefix.as_deref());

        let estimated_thinking = if !thinking_parts.is_empty() {
            let thinking_text = thinking_parts.join("");
            Some(estimate_tokens(&thinking_text))
        } else {
            None
        };

        let usage = resp
            .usage
            .map(|u| Usage {
                prompt_tokens: u.input_tokens,
                completion_tokens: u.output_tokens,
                total_tokens: u.input_tokens + u.output_tokens,
                thinking_tokens: estimated_thinking,
                tool_prompt_tokens: None,
                cache_read_tokens: u.cache_read_input_tokens,
                cache_miss_tokens: None,
                cache_creation_tokens: u.cache_creation_input_tokens,
                provider_raw: None,
            })
            .unwrap_or_default();

        Ok(CompletionResponse {
            content: format!("{}{}", text_parts.join(""), citation_appendix),
            tool_calls: if tool_calls.is_empty() {
                None
            } else {
                Some(tool_calls)
            },
            finish_reason,
            usage,
            thinking: if thinking_parts.is_empty() {
                None
            } else {
                Some(thinking_parts.join(""))
            },
            provider_replay,
        })
    }

    async fn stream_events(
        &self,
        request: &CompletionRequest,
    ) -> Result<BoxStream<'_, ProviderStreamEvent>, CoreError> {
        let transport = self.transport.for_request()?;
        let url = self.inference_url(&request.model, true)?;
        let api_key = self.api_key()?;
        crate::privacy::runtime::ensure_invocation_current()?;
        let projected = super::document::project_request(
            request,
            self.config.provider_type,
            self.config.base_url.as_deref(),
            super::reasoning_profile::ReasoningApiStyle::AnthropicMessages,
        );
        let request = projected.as_ref();
        let (system, messages) = convert_messages(&request.messages);
        let resolved_request = self.resolve_output_capacity(request)?;
        let body = build_request_body(&resolved_request, system, messages, true);
        let request_prefix = sonnet55::request_prefix(&body);
        let body_bytes = self.wire_body(&body, request)?;

        info!("Anthropic stream request to {url}, model={}", request.model);

        let response = send_stream_start_request(
            self.authorize(transport.client().post(&url), api_key, request)
                .header("Content-Type", "application/json")
                .body(body_bytes),
            super::request_timeout::for_model(&self.config, &request.model, DEFAULT_TIMEOUT_SECS),
            "Anthropic stream request",
        )
        .await
        .inspect_err(|e| {
            transport.record_transport_failure(e);
            error!("Anthropic stream send failed: {e}");
        })?;

        info!("Anthropic stream response status: {}", response.status());
        let status = response.status().as_u16();
        let response = match self.check_response(response).await {
            Ok(response) => response,
            Err(error) => {
                if let Some(fallback) =
                    super::document::rejected_document_fallback(request, status, &error)
                {
                    tracing::info!(
                        "Provider rejected native document input; retrying local extraction once"
                    );
                    return Box::pin(self.stream_events(&fallback)).await;
                }
                return Err(error);
            }
        };

        let (tx, rx) = mpsc::channel(64);
        info!("Anthropic SSE stream started");

        let search_mode = anthropic_search_mode(request);
        let stream_idle_timeout = self.config.streaming.stream_idle_timeout();
        tokio::spawn(async move {
            let parser_tx = tx.clone();
            let result = tokio::select! {
                biased;
                _ = tx.closed() => return,
                result = parse_anthropic_stream(response, parser_tx, search_mode, stream_idle_timeout, request_prefix) => result,
            };
            if let Err(e) = result {
                transport.record_transport_failure(&e);
                error!("Anthropic SSE stream error: {e}");
                let _ = tx.send(Err(e)).await;
            } else {
                transport.record_transport_success();
            }
            info!("Anthropic SSE stream ended");
        });

        let stream = futures::stream::unfold(rx, |mut rx| async {
            rx.recv().await.map(|item| {
                let event = match item {
                    Ok(AnthropicParsedStreamItem::Chunk(chunk)) => {
                        ProviderStreamEvent::Chunk { chunk }
                    }
                    Ok(AnthropicParsedStreamItem::Replay(replay)) => {
                        ProviderStreamEvent::ReplayState {
                            replay: Box::new(replay),
                        }
                    }
                    Err(error) => super::provider_stream_event_from_error(error),
                };
                (event, rx)
            })
        });

        Ok(Box::pin(stream))
    }

    async fn health_check(&self) -> Result<(), CoreError> {
        if self.list_models().await?.is_empty() {
            return Err(CoreError::Llm(
                "No models returned by the provider catalog".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "document-processing"))]
mod native_document_tests {
    use super::*;
    use crate::llm::ProviderType;
    #[test]
    fn native_document_wire_pdf_has_document_source_and_office_has_only_extraction() {
        let mut request = super::super::document::tests::pdf_request();
        request.model = "claude-sonnet-4-5".into();
        let projected = super::super::document::project_request(
            &request,
            ProviderType::Anthropic,
            None,
            super::super::reasoning_profile::ReasoningApiStyle::AnthropicMessages,
        );
        let (_, messages) = convert_messages(&projected.messages);
        let wire = serde_json::to_value(messages).unwrap();
        let block = wire[0]["content"].as_array().unwrap().last().unwrap();
        assert_eq!(block["type"], "document");
        assert_eq!(block["source"]["type"], "base64");
        assert_eq!(block["source"]["media_type"], "application/pdf");
        assert!(!serde_json::to_string(&wire)
            .unwrap()
            .contains("PDF fallback"));
        let office = super::super::document::tests::office_request(super::super::document::DOCX);
        let fallback = super::super::document::project_request(
            &office,
            ProviderType::Anthropic,
            None,
            super::super::reasoning_profile::ReasoningApiStyle::AnthropicMessages,
        );
        let (_, messages) = convert_messages(&fallback.messages);
        assert!(serde_json::to_string(&messages)
            .unwrap()
            .contains("fixture unique fallback"));
    }
}
