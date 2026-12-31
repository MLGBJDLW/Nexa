use log::warn;
use nexa_core::agent::{AgentEvent, StreamBlockChannel, ToolRunItem};
use nexa_core::agent_run::{
    AgentRunDisplayKind, AgentRunEvent, AgentRunEventImportance, AgentRunEventVisibility,
};
use nexa_core::llm::{ContentPart, Message};
use nexa_core::runtime::AgentRunEventOutbox;
pub(crate) use nexa_core::stream_projection::agent_event_rotates_stream_blocks;
pub(crate) use nexa_core::stream_projection::split_text_by_utf8_bytes;
use nexa_core::stream_projection::StreamBlockProjector;
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::app_events::emit_main_window_event;

/// Envelope for agent stream events sent to frontend.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AgentFrontendEvent<'a> {
    conversation_id: &'a str,
    #[serde(rename = "runEvent")]
    run_event: &'a AgentRunEvent,
}

pub(crate) async fn emit_agent_frontend_event(
    event_outbox: &AgentRunEventOutbox,
    conversation_id: &str,
    task_run_id: &str,
    turn_id: Option<&str>,
    event: AgentEvent,
) {
    let (_, run_event) = prepare_agent_run_event_for_frontend(task_run_id, turn_id, event);
    if let Err(error) = publish_run_event(event_outbox, run_event).await {
        warn!("Failed to submit RunEvent for {conversation_id}: {error}");
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn emit_agent_frontend_event_with_presentation(
    event_outbox: &AgentRunEventOutbox,
    conversation_id: &str,
    task_run_id: &str,
    turn_id: Option<&str>,
    event: AgentEvent,
    visibility: AgentRunEventVisibility,
    display_kind: AgentRunDisplayKind,
    importance: AgentRunEventImportance,
) {
    let (_, run_event) = prepare_agent_run_event_for_frontend(task_run_id, turn_id, event);
    let run_event = run_event.with_presentation(visibility, display_kind, importance);
    if let Err(error) = publish_run_event(event_outbox, run_event).await {
        warn!("Failed to submit RunEvent for {conversation_id}: {error}");
    }
}

pub(crate) fn emit_agent_run_frontend_event(
    handle: &AppHandle,
    conversation_id: &str,
    run_event: &AgentRunEvent,
) {
    // Authorize the paired projection against the typed envelope before
    // touching its payload. The local webview still gets the original event.
    if let Some(remote) = handle.try_state::<crate::remote::RemoteState>() {
        remote.publish_run_event(conversation_id, run_event, || {
            handle
                .try_state::<crate::commands::AppState>()
                .is_some_and(|state| {
                    state
                        .db_executor
                        .read_handle()
                        .require_remote_conversation(conversation_id)
                        .is_ok()
                })
        });
    }
    let payload = AgentFrontendEvent {
        conversation_id,
        run_event,
    };
    emit_main_window_event(handle, "agent://run-event", &payload);
}

pub(crate) enum PendingStreamDelta {
    Text(String),
    Thinking(String),
    Native {
        id: String,
        channel: StreamBlockChannel,
        offset: usize,
        text: String,
    },
}

pub(crate) const MAX_FRONTEND_TOOL_CONTENT_CHARS: usize = 128 * 1024;
const MAX_FRONTEND_TOOL_ARGUMENT_CHARS: usize = 128 * 1024;
const MAX_FRONTEND_MESSAGE_TEXT_CHARS: usize = 64 * 1024;
pub(crate) const MAX_FRONTEND_ARTIFACT_STRING_CHARS: usize = 32 * 1024;
const MAX_FRONTEND_ARTIFACT_ITEMS: usize = 512;
const MAX_FRONTEND_ARTIFACT_DEPTH: usize = 8;
pub(crate) const MAX_TASK_EVENT_TEXT_CHARS: usize = 4_000;

fn compact_json_value_for_frontend(
    mut value: serde_json::Value,
    depth: usize,
) -> serde_json::Value {
    use serde_json::Value;
    // The stream owns this projection. Keep existing keys and string buffers
    // unless a field actually exceeds a frontend bound.
    match value {
        Value::String(text) => {
            return Value::String(truncate_task_event_text(
                text,
                MAX_FRONTEND_ARTIFACT_STRING_CHARS,
            ))
        }
        other if depth >= MAX_FRONTEND_ARTIFACT_DEPTH => {
            return Value::String(truncate_task_event_text(
                other.to_string(),
                MAX_FRONTEND_ARTIFACT_STRING_CHARS,
            ));
        }
        Value::Array(ref mut items) => {
            let omitted = items.len().saturating_sub(MAX_FRONTEND_ARTIFACT_ITEMS);
            if omitted != 0 {
                items.truncate(MAX_FRONTEND_ARTIFACT_ITEMS);
            }
            for item in items.iter_mut() {
                *item = compact_json_value_for_frontend(item.take(), depth + 1);
            }
            if omitted != 0 {
                items.push(serde_json::json!({"truncated": true,"omittedItems": omitted}));
                items.shrink_to_fit();
            }
        }
        Value::Object(ref mut map) => {
            let omitted = map.len().saturating_sub(MAX_FRONTEND_ARTIFACT_ITEMS);
            if omitted != 0 {
                *map = std::mem::take(map)
                    .into_iter()
                    .take(MAX_FRONTEND_ARTIFACT_ITEMS)
                    .collect();
            }
            for item in map.values_mut() {
                *item = compact_json_value_for_frontend(item.take(), depth + 1);
            }
            if omitted != 0 {
                map.insert("_truncated".into(), Value::Bool(true));
                map.insert("_omittedKeys".into(), Value::from(omitted));
            }
        }
        _ => {}
    }
    value
}

fn compact_tool_run_for_frontend(mut run: ToolRunItem) -> ToolRunItem {
    run.arguments = run
        .arguments
        .map(|arguments| truncate_task_event_text(arguments, MAX_FRONTEND_TOOL_ARGUMENT_CHARS));
    run.content = run
        .content
        .map(|content| truncate_task_event_text(content, MAX_FRONTEND_TOOL_CONTENT_CHARS));
    run.progress_note = run
        .progress_note
        .map(|note| truncate_task_event_text(note, MAX_TASK_EVENT_TEXT_CHARS));
    run.artifacts = run
        .artifacts
        .map(|artifacts| compact_json_value_for_frontend(artifacts, 0));
    run
}

fn done_message_will_truncate(event: &AgentEvent) -> bool {
    let AgentEvent::Done { message, .. } = event else {
        return false;
    };
    message.parts.iter().any(|part| {
        matches!(part, ContentPart::Text { text } if exceeds_text_limit(text, MAX_FRONTEND_MESSAGE_TEXT_CHARS))
    })
}

fn compact_message_for_frontend(mut message: Message) -> Message {
    message.parts.retain_mut(|part| {
        match part {
            ContentPart::Text { text } => {
                *text =
                    truncate_task_event_text(std::mem::take(text), MAX_FRONTEND_MESSAGE_TEXT_CHARS);
                true
            }
            ContentPart::Image { data, .. } => {
                if data.len() > MAX_TASK_EVENT_TEXT_CHARS {
                    *data = "[image data omitted from stream event]".to_string();
                }
                true
            }
            // Provider replay envelopes can contain opaque signatures or
            // encrypted state. They are durable backend protocol state, never
            // a frontend stream payload.
            ContentPart::Document { document } => {
                *part = ContentPart::Text {
                    text: document.fallback("display extraction"),
                };
                true
            }
            ContentPart::ProviderTurn { .. } => false,
        }
    });
    message.reasoning_content = message
        .reasoning_content
        .take()
        .map(|text| truncate_task_event_text(text, MAX_TASK_EVENT_TEXT_CHARS));
    message
}

fn mark_truncated_done_message(run_event: &mut AgentRunEvent, message_truncated: bool) {
    if !message_truncated {
        return;
    }
    if let Some(payload) = run_event.payload.as_object_mut() {
        payload.insert(
            "messageTruncated".to_string(),
            serde_json::Value::Bool(true),
        );
    }
}

pub(crate) fn prepare_agent_run_event_for_frontend(
    task_run_id: &str,
    turn_id: Option<&str>,
    event: AgentEvent,
) -> (AgentEvent, AgentRunEvent) {
    let message_truncated = done_message_will_truncate(&event);
    let event = compact_agent_event_for_frontend(event);
    let mut run_event =
        AgentRunEvent::from_agent_event(&event).with_context(Some(task_run_id), turn_id, Some(0));
    mark_truncated_done_message(&mut run_event, message_truncated);
    (event, run_event)
}

pub(crate) fn compact_agent_event_for_frontend(event: AgentEvent) -> AgentEvent {
    match event {
        AgentEvent::ToolCallStart {
            call_id,
            tool_name,
            arguments,
        } => AgentEvent::ToolCallStart {
            call_id,
            tool_name,
            arguments: truncate_task_event_text(arguments, MAX_FRONTEND_TOOL_ARGUMENT_CHARS),
        },
        AgentEvent::ToolCallArgsDelta {
            call_id,
            tool_name,
            arguments_delta,
            index,
        } => AgentEvent::ToolCallArgsDelta {
            call_id,
            tool_name,
            arguments_delta: truncate_task_event_text(
                arguments_delta,
                MAX_FRONTEND_TOOL_ARGUMENT_CHARS,
            ),
            index,
        },
        AgentEvent::ToolCallResult {
            call_id,
            tool_name,
            content,
            is_error,
            artifacts,
        } => AgentEvent::ToolCallResult {
            call_id,
            tool_name,
            content: truncate_task_event_text(content, MAX_FRONTEND_TOOL_CONTENT_CHARS),
            is_error,
            artifacts: artifacts.map(|value| compact_json_value_for_frontend(value, 0)),
        },
        AgentEvent::ToolRunStarted { run } => AgentEvent::ToolRunStarted {
            run: compact_tool_run_for_frontend(run),
        },
        AgentEvent::ToolRunUpdated { run } => AgentEvent::ToolRunUpdated {
            run: compact_tool_run_for_frontend(run),
        },
        AgentEvent::ToolRunCompleted { run } => AgentEvent::ToolRunCompleted {
            run: compact_tool_run_for_frontend(run),
        },
        AgentEvent::Thinking { content } => AgentEvent::Thinking {
            content: truncate_task_event_text(content, MAX_FRONTEND_TOOL_CONTENT_CHARS),
        },
        AgentEvent::Status { content, tone } => AgentEvent::Status {
            content: truncate_task_event_text(content, MAX_TASK_EVENT_TEXT_CHARS),
            tone,
        },
        AgentEvent::Steering { content } => AgentEvent::Steering {
            content: truncate_task_event_text(content, MAX_TASK_EVENT_TEXT_CHARS),
        },
        AgentEvent::PlanUpdated {
            plan,
            phase,
            summary,
        } => AgentEvent::PlanUpdated {
            plan: compact_json_value_for_frontend(plan, 0),
            phase,
            summary: summary.map(|text| truncate_task_event_text(text, MAX_TASK_EVENT_TEXT_CHARS)),
        },
        AgentEvent::Done {
            message,
            assistant_message_id,
            usage_total,
            last_prompt_tokens,
            context_breakdown,
            cached,
            finish_reason,
        } => AgentEvent::Done {
            message: compact_message_for_frontend(message),
            assistant_message_id,
            usage_total,
            last_prompt_tokens,
            context_breakdown,
            cached,
            finish_reason,
        },
        other => other,
    }
}

pub(crate) struct StreamBlockEmitter {
    event_outbox: AgentRunEventOutbox,
    projector: StreamBlockProjector,
}

impl StreamBlockEmitter {
    pub(crate) fn new(event_outbox: AgentRunEventOutbox) -> Self {
        Self {
            event_outbox,
            projector: StreamBlockProjector::default(),
        }
    }

    pub(crate) fn rotate_blocks(&mut self) {
        self.projector.rotate();
    }

    pub(crate) async fn emit_event(&self, conversation_id: &str, run_event: AgentRunEvent) {
        if let Err(error) = publish_run_event(&self.event_outbox, run_event).await {
            warn!("Failed to submit RunEvent for {conversation_id}: {error}");
        }
    }

    pub(crate) async fn flush_pending(
        &mut self,
        pending: &mut Option<PendingStreamDelta>,
        conversation_id: &str,
        task_run_id: &str,
        turn_id: Option<&str>,
    ) {
        let Some(delta) = pending.take() else {
            return;
        };
        match delta {
            PendingStreamDelta::Text(delta) if !delta.is_empty() => {
                self.emit_block_delta(
                    conversation_id,
                    task_run_id,
                    turn_id,
                    StreamBlockChannel::Answer,
                    delta,
                )
                .await
            }
            PendingStreamDelta::Thinking(content) if !content.is_empty() => {
                self.emit_block_delta(
                    conversation_id,
                    task_run_id,
                    turn_id,
                    StreamBlockChannel::Thinking,
                    content,
                )
                .await
            }
            PendingStreamDelta::Native {
                id,
                channel,
                mut offset,
                text,
            } => {
                for chunk in split_text_by_utf8_bytes(&text, 8 * 1024) {
                    let event = AgentRunEvent::output_delta(
                        task_run_id,
                        turn_id,
                        0,
                        &id,
                        channel,
                        offset,
                        chunk,
                    );
                    self.emit_event(conversation_id, event).await;
                    offset += chunk.len();
                }
            }
            _ => {}
        }
    }

    async fn emit_block_delta(
        &mut self,
        conversation_id: &str,
        task_run_id: &str,
        turn_id: Option<&str>,
        channel: StreamBlockChannel,
        delta: String,
    ) {
        if let Err(error) = self
            .projector
            .submit(&self.event_outbox, task_run_id, turn_id, channel, &delta)
            .await
        {
            warn!("Failed to submit stream block for {conversation_id}: {error}");
        }
    }
}

async fn publish_run_event(
    event_outbox: &AgentRunEventOutbox,
    run_event: AgentRunEvent,
) -> Result<(), nexa_core::runtime::AgentRunEventSubmitError> {
    if run_event.is_durable() {
        event_outbox.submit_wait(run_event).await
    } else {
        event_outbox.publish_ephemeral(run_event)
    }
}

fn exceeds_text_limit(value: &str, max_chars: usize) -> bool {
    value.len() > max_chars && value.chars().nth(max_chars).is_some()
}

fn truncate_task_event_text(value: String, max_chars: usize) -> String {
    if !exceeds_text_limit(&value, max_chars) {
        return value;
    }
    let mut out = value
        .chars()
        .take(max_chars.saturating_sub(32))
        .collect::<String>();
    out.push_str("\n[truncated]");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_core::llm::provider_turn::{ProviderTurnEnvelope, RouteSnapshot};
    use nexa_core::llm::reasoning_profile::{ReasoningApiStyle, ReasoningReplayPolicy};
    use nexa_core::llm::Role;

    #[test]
    fn frontend_messages_drop_provider_replay_envelopes() {
        let mut message = Message::text(Role::Assistant, "visible answer");
        message.set_provider_turn(ProviderTurnEnvelope::capture(
            "turn-item",
            "sample",
            RouteSnapshot {
                provider_endpoint_id: "openai-public".to_string(),
                provider_family: "openai".to_string(),
                api_style: ReasoningApiStyle::OpenAiResponses,
                model_id: "gpt-5.6".to_string(),
                reasoning_profile_id: "openai-responses-reasoning-v1".to_string(),
                reasoning_profile_version: 1,
                replay_policy: ReasoningReplayPolicy::RequiredOnToolCall,
            },
            "visible answer",
            None,
            None,
            Vec::new(),
            true,
        ));

        let compacted = compact_message_for_frontend(message);

        assert_eq!(compacted.text_content(), "visible answer");
        assert!(compacted.provider_turn().is_none());
    }

    #[test]
    fn frontend_done_event_marks_truncated_message_text() {
        let event = AgentEvent::Done {
            message: Message::text(
                Role::Assistant,
                "x".repeat(MAX_FRONTEND_MESSAGE_TEXT_CHARS + 1),
            ),
            usage_total: nexa_core::llm::Usage::default(),
            last_prompt_tokens: 0,
            context_breakdown: None,
            assistant_message_id: None,
            cached: false,
            finish_reason: Some("stop".to_string()),
        };
        let (compacted, run_event) =
            prepare_agent_run_event_for_frontend("run-1", Some("turn-1"), event);

        assert!(matches!(
            compacted,
            AgentEvent::Done { message, .. } if message.text_content().ends_with("[truncated]")
        ));
        assert_eq!(
            run_event.payload.get("messageTruncated"),
            Some(&serde_json::Value::Bool(true))
        );
    }
}
