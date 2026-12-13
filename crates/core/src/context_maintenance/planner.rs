use crate::agent::context::build_evicted_recap_from_messages;
use crate::conversation::memory::estimate_tokens_for_model;
use crate::conversation::{
    conversation_message_llm_context_content, ConversationMessage, ImageAttachment,
};
use crate::llm::{Message, Role};

const TARGET_USAGE: f32 = 0.55;
const TOOL_RESULT_CAP: usize = 1_500;
const MESSAGE_CONTENT_CAP: usize = 6_000;
const TOOL_CALL_CAP: usize = 2_000;

#[derive(Debug)]
pub(crate) enum PlanOutcome {
    Noop {
        messages_before: usize,
        tokens_before: u32,
    },
    Planned(CompactionPlan),
}

#[derive(Debug)]
pub(crate) struct CompactionPlan {
    pub snapshot_high_watermark: i64,
    pub source_message_ids: Vec<String>,
    pub source_start_sort_order: i64,
    pub source_boundary_sort_order: i64,
    pub source_digest: String,
    pub source_image_digest: String,
    pub expected_checkpoint_generation: u64,
    pub summary_messages: Vec<Message>,
    pub history_image_flags: Vec<bool>,
    pub extractive_fallback: String,
    pub retained_tail_message_ids: Vec<String>,
    pub retained_start_sort_order: i64,
    pub messages_before: usize,
    pub evicted_messages: usize,
    pub tokens_before: u32,
    pub retained_tokens: u32,
}

// Steering, answers and resume markers are persisted as User rows within
// the current turn. Splitting there would discard the request they amend.
fn starts_turn(message: &ConversationMessage) -> bool {
    message.role == Role::User
        && !matches!(
            message
                .artifacts
                .as_ref()
                .and_then(|a| a.get("kind"))
                .and_then(serde_json::Value::as_str),
            Some("steering" | "questionResponse" | "checkpointContinuation")
        )
}

pub(crate) fn plan_compaction(
    messages: Vec<ConversationMessage>,
    model: &str,
    configured_context_window: Option<u32>,
    max_response_tokens: u32,
    expected_checkpoint_generation: u64,
    mode: crate::context_history::ContextManagementMode,
) -> PlanOutcome {
    if mode.uses_history() {
        return plan_history_handoff(messages, model, expected_checkpoint_generation);
    }
    let messages_before = messages.len();
    let tokens = messages
        .iter()
        .map(|message| estimated_message_tokens(message, model))
        .collect::<Vec<_>>();
    let tokens_before = tokens.iter().copied().fold(0_u32, u32::saturating_add);
    if messages.is_empty() {
        return PlanOutcome::Noop {
            messages_before,
            tokens_before,
        };
    }

    let budget = configured_context_window
        .map(|context_window| context_window.saturating_sub(max_response_tokens))
        // Manual compaction of a provider-managed context should compact the
        // observed history, not pretend the endpoint has a 32K window.
        .unwrap_or(tokens_before);
    if budget == 0 {
        return PlanOutcome::Noop {
            messages_before,
            tokens_before,
        };
    }

    let prefix_end = messages
        .iter()
        .position(|message| {
            message.role != Role::System || is_existing_compaction_summary(&message.content)
        })
        .unwrap_or(messages.len());
    let user_starts = messages
        .iter()
        .enumerate()
        .skip(prefix_end)
        .filter_map(|(index, message)| starts_turn(message).then_some(index))
        .skip(1);

    let mut suffix_tokens = vec![0_u32; messages.len() + 1];
    for index in (prefix_end..messages.len()).rev() {
        suffix_tokens[index] = suffix_tokens[index + 1].saturating_add(tokens[index]);
    }
    let target = (budget as f32 * TARGET_USAGE) as u32;
    let prefix_tokens = tokens[..prefix_end]
        .iter()
        .copied()
        .fold(0_u32, u32::saturating_add);
    let mut boundary = None;
    for candidate in user_starts {
        boundary = Some(candidate);
        if prefix_tokens.saturating_add(suffix_tokens[candidate]) <= target {
            break;
        }
    }
    let Some(evict_end) = boundary else {
        return PlanOutcome::Noop {
            messages_before,
            tokens_before,
        };
    };
    let summary_messages = messages[prefix_end..evict_end]
        .iter()
        .map(summary_message)
        .collect::<Vec<_>>();
    let extractive_fallback = build_evicted_recap_from_messages(&summary_messages);
    let retained_tail_message_ids = messages[evict_end..]
        .iter()
        .map(|message| message.id.clone())
        .collect::<Vec<_>>();
    let retained_start_sort_order = messages[evict_end].sort_order;
    let retained_tokens = prefix_tokens.saturating_add(suffix_tokens[evict_end]);

    let source_messages = &messages[prefix_end..evict_end];

    PlanOutcome::Planned(CompactionPlan {
        snapshot_high_watermark: messages
            .iter()
            .map(|message| message.sort_order)
            .max()
            .unwrap_or_default(),
        source_message_ids: source_messages
            .iter()
            .map(|message| message.id.clone())
            .collect(),
        source_start_sort_order: source_messages
            .first()
            .map(|message| message.sort_order)
            .unwrap_or_default(),
        source_boundary_sort_order: source_messages
            .last()
            .map(|message| message.sort_order)
            .unwrap_or_default(),
        source_digest: source_digest(source_messages),
        source_image_digest: source_image_digest(source_messages),
        expected_checkpoint_generation,
        summary_messages,
        history_image_flags: Vec::new(),
        extractive_fallback,
        retained_tail_message_ids,
        retained_start_sort_order,
        messages_before,
        evicted_messages: evict_end.saturating_sub(prefix_end),
        tokens_before,
        retained_tokens,
    })
}

fn plan_history_handoff(
    messages: Vec<ConversationMessage>,
    model: &str,
    expected_checkpoint_generation: u64,
) -> PlanOutcome {
    let tokens = messages
        .iter()
        .map(|message| estimated_message_tokens(message, model))
        .collect::<Vec<_>>();
    let tokens_before = tokens.iter().copied().fold(0_u32, u32::saturating_add);
    let snapshot = messages
        .iter()
        .map(|message| {
            let mut item = Message::text(
                message.role.clone(),
                conversation_message_llm_context_content(message),
            );
            item.name = message.tool_call_id.clone();
            item.tool_calls = (!message.tool_calls.is_empty()).then(|| message.tool_calls.clone());
            item
        })
        .collect::<Vec<_>>();
    let active = messages.iter().rposition(starts_turn);
    let Some(plan) = crate::context_history::HistoryHandoffPlan::prepare_persisted(
        &snapshot,
        active.map(|index| &snapshot[index]),
    ) else {
        return PlanOutcome::Noop {
            messages_before: messages.len(),
            tokens_before,
        };
    };
    let retained_start_sort_order = plan
        .retained
        .iter()
        .map(|&index| messages[index].sort_order)
        .min()
        .unwrap_or_default();
    let retained_tokens = plan
        .retained
        .iter()
        .map(|&index| tokens[index])
        .fold(0_u32, u32::saturating_add);
    PlanOutcome::Planned(CompactionPlan {
        snapshot_high_watermark: messages
            .iter()
            .map(|message| message.sort_order)
            .max()
            .unwrap_or_default(),
        source_message_ids: messages.iter().map(|message| message.id.clone()).collect(),
        source_start_sort_order: messages
            .first()
            .map(|message| message.sort_order)
            .unwrap_or_default(),
        source_boundary_sort_order: messages
            .last()
            .map(|message| message.sort_order)
            .unwrap_or_default(),
        source_digest: source_digest(&messages),
        source_image_digest: source_image_digest(&messages),
        expected_checkpoint_generation,
        summary_messages: snapshot,
        // Keep the archive's image locators without cloning image bytes into
        // the text-only planning snapshot or the history database.
        history_image_flags: messages
            .iter()
            .map(|message| {
                message.image_attachments.as_deref().is_some_and(|files| {
                    files
                        .iter()
                        .any(|file| file.media_type.starts_with("image/"))
                })
            })
            .collect(),
        extractive_fallback: String::new(),
        retained_tail_message_ids: plan
            .retained
            .iter()
            .map(|&index| messages[index].id.clone())
            .collect(),
        retained_start_sort_order,
        messages_before: messages.len(),
        evicted_messages: messages.len().saturating_sub(plan.retained.len()),
        tokens_before,
        retained_tokens,
    })
}

fn estimated_message_tokens(message: &ConversationMessage, model: &str) -> u32 {
    let content_tokens = if message.token_count > 0 {
        message.token_count
    } else {
        estimate_tokens_for_model(model, conversation_message_llm_context_content(message))
    };
    let thinking_tokens = message
        .thinking
        .as_deref()
        .map(|thinking| estimate_tokens_for_model(model, thinking))
        .unwrap_or(0);
    let tool_call_tokens = message
        .tool_calls
        .iter()
        .map(|call| estimate_tokens_for_model(model, &call.arguments))
        .fold(0_u32, u32::saturating_add);
    content_tokens
        .saturating_add(thinking_tokens)
        .saturating_add(tool_call_tokens)
}

fn summary_message(message: &ConversationMessage) -> Message {
    let raw = conversation_message_llm_context_content(message);
    let cap = if message.role == Role::Tool {
        TOOL_RESULT_CAP
    } else {
        MESSAGE_CONTENT_CAP
    };
    let mut content = bounded_reference(raw, cap);
    if message.role == Role::Assistant && !message.tool_calls.is_empty() {
        let calls = message
            .tool_calls
            .iter()
            .map(|call| format!("{}({})", call.name, call.arguments))
            .collect::<Vec<_>>()
            .join("\n");
        content.push_str("\nAssistant tool calls: ");
        content.push_str(&bounded_reference(&calls, TOOL_CALL_CAP));
    }
    if message.role == Role::Assistant && content.trim().is_empty() {
        if let Some(thinking) = crate::conversation::conversation_message_display_thinking(message)
        {
            content = format!(
                "Assistant reasoning: {}",
                bounded_reference(&thinking, TOOL_CALL_CAP)
            );
        }
    }
    Message::text(message.role.clone(), content)
}

fn bounded_reference(text: &str, cap: usize) -> String {
    if text.len() <= cap {
        return text.to_string();
    }
    let mut end = cap;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let digest = blake3::hash(text.as_bytes()).to_hex();
    format!(
        "{}\n[content referenced: {} bytes, blake3:{}]",
        &text[..end],
        text.len(),
        digest
    )
}

pub(crate) fn source_digest(messages: &[ConversationMessage]) -> String {
    let mut hash = blake3::Hasher::new();
    for message in messages {
        let tool_calls_json = serde_json::to_string(&message.tool_calls).unwrap_or_default();
        hash_source_message(
            &mut hash,
            &message.id,
            message.sort_order,
            role_label(&message.role),
            conversation_message_llm_context_content(message),
            message.tool_call_id.as_deref(),
            &tool_calls_json,
        );
    }
    hash.finalize().to_hex().to_string()
}

// This transient fingerprint closes image-only edits between plan and commit
// without changing the source digest stored by existing checkpoints.
pub(crate) fn source_image_digest(messages: &[ConversationMessage]) -> String {
    let mut hash = blake3::Hasher::new();
    for message in messages {
        hash_source_images(
            &mut hash,
            &message.id,
            message.image_attachments.as_deref().unwrap_or_default(),
        );
    }
    hash.finalize().to_hex().to_string()
}

pub(crate) fn hash_source_images(hash: &mut blake3::Hasher, id: &str, images: &[ImageAttachment]) {
    hash_field(hash, id.as_bytes());
    hash_field(hash, &(images.len() as u64).to_le_bytes());
    for image in images {
        hash_field(hash, image.base64_data.as_bytes());
        hash_field(hash, image.media_type.as_bytes());
        hash_field(hash, image.original_name.as_bytes());
        for identity in [
            image.attachment_id.as_deref(),
            image.attachment_hash.as_deref(),
        ] {
            hash_field(hash, &[u8::from(identity.is_some())]);
            hash_field(hash, identity.unwrap_or_default().as_bytes());
        }
        // vision_analysis caches are not source evidence. Its model-visible
        // observation text is already covered by the canonical source digest.
    }
}

pub(crate) fn hash_source_message(
    hash: &mut blake3::Hasher,
    id: &str,
    sort_order: i64,
    role: &str,
    canonical_content: &str,
    tool_call_id: Option<&str>,
    tool_calls_json: &str,
) {
    hash_field(hash, id.as_bytes());
    hash_field(hash, &sort_order.to_le_bytes());
    hash_field(hash, role.as_bytes());
    hash_field(hash, canonical_content.as_bytes());
    hash_field(hash, tool_call_id.unwrap_or_default().as_bytes());
    hash_field(hash, tool_calls_json.as_bytes());
}

pub(crate) fn hash_field(hash: &mut blake3::Hasher, value: &[u8]) {
    hash.update(&(value.len() as u64).to_le_bytes());
    hash.update(value);
}

fn role_label(role: &Role) -> &'static str {
    match role {
        Role::System => "system",
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::Tool => "tool",
    }
}

fn is_existing_compaction_summary(content: &str) -> bool {
    let lower = content.to_ascii_lowercase();
    lower.contains("earlier conversation context") || lower.contains("compacted context")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(index: usize, role: Role, content: String) -> ConversationMessage {
        ConversationMessage {
            id: format!("message-{index}"),
            conversation_id: "conversation-1".to_string(),
            role,
            content,
            tool_call_id: None,
            tool_calls: vec![],
            artifacts: None,
            token_count: 4,
            created_at: String::new(),
            sort_order: index as i64,
            thinking: None,
            image_attachments: None,
        }
    }

    #[test]
    fn summary_keeps_the_whole_active_turn_and_counts_the_policy_prefix() {
        let mut messages = vec![
            message(0, Role::System, "Keep the user's language".into()),
            message(1, Role::User, "Earlier task".into()),
            message(2, Role::Assistant, "Done".into()),
            message(3, Role::User, "Summarize my notes".into()),
            message(4, Role::Assistant, "Which notes?".into()),
        ];
        for kind in ["questionResponse", "steering", "checkpointContinuation"] {
            let mut control = message(messages.len(), Role::User, kind.into());
            control.artifacts = Some(serde_json::json!({"kind":kind}));
            messages.push(control);
        }
        let plan = |messages| {
            plan_compaction(
                messages,
                "test",
                Some(10),
                0,
                0,
                crate::context_history::ContextManagementMode::Summary,
            )
        };
        assert!(matches!(
            plan(messages[3..].to_vec()),
            PlanOutcome::Noop { .. }
        ));
        let PlanOutcome::Planned(plan) = plan(messages) else {
            panic!("expected summary")
        };
        assert_eq!(plan.source_message_ids, ["message-1", "message-2"]);
        assert_eq!(plan.retained_start_sort_order, 3);
        assert_eq!(plan.retained_tokens, 24);
    }

    #[test]
    fn plans_fifty_thousand_messages_without_quadratic_scans() {
        let mut messages = Vec::with_capacity(50_000);
        for index in 0..25_000 {
            messages.push(message(index * 2, Role::User, format!("request {index}")));
            messages.push(message(
                index * 2 + 1,
                Role::Assistant,
                "response".to_string(),
            ));
        }
        let started = std::time::Instant::now();
        let outcome = plan_compaction(
            messages,
            "gpt-4o",
            Some(16_000),
            4_096,
            0,
            crate::context_history::ContextManagementMode::Summary,
        );
        assert!(matches!(outcome, PlanOutcome::Planned(_)));
        assert!(started.elapsed() < std::time::Duration::from_secs(4));
    }

    #[test]
    fn large_tool_results_are_referenced_before_summary_input_is_cloned() {
        let messages = vec![
            message(0, Role::User, "first".to_string()),
            message(1, Role::Tool, "x".repeat(2_000_000)),
            message(2, Role::Assistant, "done".to_string()),
            message(3, Role::User, "latest".to_string()),
        ];
        let PlanOutcome::Planned(plan) = plan_compaction(
            messages,
            "gpt-4o",
            Some(8_000),
            1_000,
            0,
            crate::context_history::ContextManagementMode::Summary,
        ) else {
            panic!("expected compaction plan");
        };
        let tool = plan
            .summary_messages
            .iter()
            .find(|message| message.role == Role::Tool)
            .expect("tool summary entry")
            .text_content();
        assert!(tool.len() < 2_000);
        assert!(tool.contains("content referenced"));
    }
}
