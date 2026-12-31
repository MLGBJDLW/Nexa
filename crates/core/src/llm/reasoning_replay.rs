use super::provider_turn::RouteSnapshot;
use super::reasoning_profile::ReasoningReplayPolicy;
use super::{Message, Role};
use std::borrow::Cow;

pub const LEGACY_MISSING_REASONING_SENTINEL: &str =
    "[reasoning content unavailable in local history]";

const MAX_BOUNDARY_FIELD_CHARS: usize = 1_500;

#[derive(Debug, Clone)]
pub struct ReasoningReplayProjection {
    pub messages: Vec<Message>,
    pub omitted_units: usize,
}

/// One projection seam for physical requests, context occupancy and cache
/// diagnostics. A route-selecting provider retains ownership until selection.
pub(crate) fn prepare_invocation_history<'a>(
    provider: &dyn super::LlmProvider,
    request: &'a super::CompletionRequest,
) -> (Cow<'a, [Message]>, Option<usize>) {
    let screen = |message: &Message| {
        message
            .name
            .as_deref()
            .is_some_and(|name| name.starts_with("nexa_screen_"))
    };
    let mut messages = Cow::Borrowed(request.messages.as_slice());
    if messages.iter().any(screen) {
        messages.to_mut().retain(|message| !screen(message));
    }
    let policy = match provider.replay_history_projection(request) {
        super::ReplayHistoryProjection::ProviderSelectedRoute => return (messages, None),
        super::ReplayHistoryProjection::Caller(policy) => policy,
    };
    let mut route = provider.route_snapshot(request);
    route.replay_policy = policy;
    let (messages, omitted) = project_history(messages, policy, Some(&route));
    (messages, Some(omitted))
}

/// Observe a provider-owned projection only after selecting its route.
pub(crate) fn projected_history<'a>(
    messages: Cow<'a, [Message]>,
    route: &RouteSnapshot,
) -> (Cow<'a, [Message]>, usize) {
    project_history(messages, route.replay_policy, Some(route))
}

pub fn sanitize_reasoning_text(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty() && *value != LEGACY_MISSING_REASONING_SENTINEL)
        .map(str::to_string)
}

fn bounded_visible_text(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.chars().count() <= MAX_BOUNDARY_FIELD_CHARS {
        return trimmed.to_string();
    }
    let mut bounded = trimmed
        .chars()
        .take(MAX_BOUNDARY_FIELD_CHARS)
        .collect::<String>();
    bounded.push_str("… [truncated at replay boundary]");
    bounded
}

/// Keep only the user-visible conclusion from a provider-incompatible tool
/// unit. Tool names, tool receipts, and replay diagnostics are control-plane
/// data; projecting them as an assistant-authored summary teaches the next
/// model to repeat Nexa internals in its visible answer.
fn compact_visible_conclusion(unit: &[Message]) -> Option<Message> {
    unit.iter()
        .rev()
        .find(|message| {
            message.role == Role::Assistant
                && message
                    .tool_calls
                    .as_ref()
                    .is_none_or(|calls| calls.is_empty())
                && !message.text_view().trim().is_empty()
        })
        .map(|message| Message::text(Role::Assistant, bounded_visible_text(&message.text_view())))
}

/// Return the exclusive end of one assistant/tool replay chain.
///
/// A chain starts with an assistant tool call and includes every following
/// tool result, subsequent assistant tool call, and the final assistant
/// response. Keeping this boundary shared prevents trimming and replay repair
/// from retaining only a dependent suffix of a multi-tool turn.
pub(crate) fn atomic_tool_replay_unit_end(messages: &[Message], start: usize) -> usize {
    debug_assert!(
        messages.get(start).is_some_and(|message| {
            message.role == Role::Assistant
                && message
                    .tool_calls
                    .as_ref()
                    .is_some_and(|calls| !calls.is_empty())
        }),
        "atomic replay units must start at an assistant tool call"
    );

    let mut end = start + 1;
    loop {
        while end < messages.len() && messages[end].role == Role::Tool {
            end += 1;
        }
        let Some(assistant) = messages
            .get(end)
            .filter(|message| message.role == Role::Assistant)
        else {
            break;
        };
        end += 1;
        if assistant
            .tool_calls
            .as_ref()
            .is_none_or(|calls| calls.is_empty())
        {
            break;
        }
    }
    end
}

pub fn prepare_reasoning_replay_history(
    messages: &[Message],
    policy: ReasoningReplayPolicy,
) -> ReasoningReplayProjection {
    let (messages, omitted_units) = project_history(Cow::Borrowed(messages), policy, None);
    ReasoningReplayProjection {
        messages: messages.into_owned(),
        omitted_units,
    }
}

/// Project history for one concrete provider route. Required replay payloads
/// must come from a compatible typed envelope. Legacy text cannot stand in for
/// another provider's typed replay state.
pub fn prepare_provider_replay_history(
    messages: &[Message],
    route: &RouteSnapshot,
) -> ReasoningReplayProjection {
    let (messages, omitted_units) = projected_history(Cow::Borrowed(messages), route);
    ReasoningReplayProjection {
        messages: messages.into_owned(),
        omitted_units,
    }
}

fn has_tool_calls(message: &Message) -> bool {
    message.role == Role::Assistant
        && message
            .tool_calls
            .as_ref()
            .is_some_and(|calls| !calls.is_empty())
}

// Share the original snapshots until a concrete normalization or omission is
// required. A display-only projection must never change the canonical replay.
fn project_history<'a>(
    mut messages: Cow<'a, [Message]>,
    policy: ReasoningReplayPolicy,
    route: Option<&RouteSnapshot>,
) -> (Cow<'a, [Message]>, usize) {
    let required = policy.requires_tool_call_payload();
    let check_envelope = route.filter(|_| required || policy == ReasoningReplayPolicy::NotRequired);
    for i in 0..messages.len() {
        let message = &messages[i];
        let envelope = route.and_then(|route| message.provider_turn().map(|turn| (turn, route)));
        // A hosted read can have a signed page without a client tool call.
        // Keep its visible answer but drop its signature on a route change.
        let clear = message.tool_calls.as_ref().is_none_or(Vec::is_empty)
            && envelope.is_some_and(|(turn, route)| !turn.route.same_route_identity(route));
        let reasoning = if clear || policy == ReasoningReplayPolicy::Forbidden {
            None
        } else if let Some((turn, _)) = envelope.filter(|_| check_envelope.is_some()) {
            turn.replay_payload.reasoning_content_ref()
        } else if envelope.is_some_and(|(turn, route)| {
            (turn.route.provider_family == "strata" && !turn.route.same_route_identity(route))
                || matches!(
                    turn.replay_payload,
                    super::provider_turn::ProviderReplayPayload::OllamaThinking(_)
                )
        }) {
            None
        } else {
            message
                .reasoning_content
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty() && *text != LEGACY_MISSING_REASONING_SENTINEL)
        };
        if clear || message.reasoning_content.as_deref() != reasoning {
            let reasoning = reasoning.map(str::to_owned);
            let message = &mut messages.to_mut()[i];
            if clear {
                message.clear_provider_turn();
            }
            message.reasoning_content = reasoning;
        }
    }

    if !required && check_envelope.is_none() {
        return (messages, 0);
    }
    let invalid = |message: &Message| {
        if !has_tool_calls(message) {
            return false;
        }
        let Some(route) = check_envelope else {
            return message.reasoning_content.is_none();
        };
        let Some(envelope) = message.provider_turn() else {
            return required;
        };
        (required
            || !matches!(
                envelope.replay_payload,
                super::provider_turn::ProviderReplayPayload::None
            ))
            && (!envelope.is_compatible_with(route) || !envelope.authorizes_tool_dispatch())
    };
    let mut projected = Vec::new();
    let mut omitted = 0;
    let mut retained = 0;
    let mut index = 0;
    while index < messages.len() {
        if !has_tool_calls(&messages[index]) {
            index += 1;
            continue;
        }
        let end = atomic_tool_replay_unit_end(&messages, index);
        if messages[index..end].iter().any(invalid) {
            omitted += 1;
            projected.extend_from_slice(&messages[retained..index]);
            if let Some(conclusion) = compact_visible_conclusion(&messages[index..end]) {
                projected.push(conclusion);
            }
            retained = end;
        }
        index = end;
    }
    if omitted == 0 {
        return (messages, 0);
    }
    projected.extend_from_slice(&messages[retained..]);
    (Cow::Owned(projected), omitted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::provider_turn::{ProviderTurnEnvelope, RouteSnapshot};
    use crate::llm::reasoning_profile::ReasoningApiStyle;
    use crate::llm::ToolCallRequest;

    fn tool_call_message(reasoning: Option<&str>) -> Message {
        let mut message = Message::text(Role::Assistant, "");
        message.reasoning_content = reasoning.map(str::to_string);
        message.tool_calls = Some(vec![ToolCallRequest {
            id: "call-1".to_string(),
            name: "lookup".to_string(),
            arguments: "{}".to_string(),
            thought_signature: None,
        }]);
        message
    }

    #[test]
    fn required_tool_reasoning_omits_the_whole_legacy_replay_unit() {
        let mut tool = Message::text(Role::Tool, "result");
        tool.name = Some("call-1".to_string());
        let projection = prepare_reasoning_replay_history(
            &[
                Message::text(Role::System, "policy"),
                Message::text(Role::User, "old question"),
                tool_call_message(Some(LEGACY_MISSING_REASONING_SENTINEL)),
                tool,
                Message::text(Role::Assistant, "old answer"),
                Message::text(Role::User, "new question"),
            ],
            ReasoningReplayPolicy::RequiredOnToolCall,
        );

        assert_eq!(projection.omitted_units, 1);
        assert!(projection.messages.iter().any(|message| {
            message.role == Role::Assistant && message.text_content() == "old answer"
        }));
        assert!(!projection.messages.iter().any(|message| {
            message.role == Role::Tool
                || message
                    .reasoning_content
                    .as_deref()
                    .is_some_and(|value| value == LEGACY_MISSING_REASONING_SENTINEL)
        }));
        assert_eq!(
            projection
                .messages
                .last()
                .map(Message::text_content)
                .as_deref(),
            Some("new question")
        );
    }

    #[test]
    fn real_reasoning_keeps_the_atomic_tool_replay_unit() {
        let mut tool = Message::text(Role::Tool, "result");
        tool.name = Some("call-1".to_string());
        let projection = prepare_reasoning_replay_history(
            &[tool_call_message(Some("captured")), tool],
            ReasoningReplayPolicy::RequiredOnToolCall,
        );

        assert_eq!(projection.omitted_units, 0);
        assert_eq!(projection.messages.len(), 2);
        assert_eq!(
            projection.messages[0].reasoning_content.as_deref(),
            Some("captured")
        );
    }

    #[test]
    fn missing_payload_drops_the_entire_multi_tool_chain() {
        let first_tool = Message::text_with_name(Role::Tool, "first result", "call-1");
        let second_tool = Message::text_with_name(Role::Tool, "second result", "call-1");
        let projection = prepare_reasoning_replay_history(
            &[
                Message::text(Role::User, "old question"),
                tool_call_message(Some("captured first step")),
                first_tool,
                tool_call_message(None),
                second_tool,
                Message::text(Role::Assistant, "dependent final answer"),
                Message::text(Role::User, "new question"),
            ],
            ReasoningReplayPolicy::RequiredOnToolCall,
        );

        assert_eq!(projection.omitted_units, 1);
        assert!(!projection
            .messages
            .iter()
            .any(|message| message.role == Role::Tool));
        assert_eq!(
            projection
                .messages
                .iter()
                .map(Message::text_content)
                .collect::<Vec<_>>(),
            vec![
                "old question".to_string(),
                "dependent final answer".to_string(),
                "new question".to_string(),
            ]
        );
        assert!(projection.messages.iter().all(|message| {
            let text = message.text_content();
            !text.contains("Verified legacy visible-history summary")
                && !text.contains("Provider replay boundary")
                && !text.contains("first result")
                && !text.contains("second result")
        }));
    }

    #[test]
    fn forbidden_policy_strips_reasoning_without_dropping_messages() {
        let projection = prepare_reasoning_replay_history(
            &[tool_call_message(Some("private"))],
            ReasoningReplayPolicy::Forbidden,
        );

        assert_eq!(projection.omitted_units, 0);
        assert_eq!(projection.messages.len(), 1);
        assert!(projection.messages[0].reasoning_content.is_none());
    }

    fn deepseek_route(model: &str) -> RouteSnapshot {
        RouteSnapshot {
            provider_endpoint_id: "deepseek-public".to_string(),
            provider_family: "deepseek".to_string(),
            api_style: ReasoningApiStyle::OpenAiChatCompletions,
            model_id: model.to_string(),
            reasoning_profile_id: "deepseek-chat-v1".to_string(),
            reasoning_profile_version: 1,
            replay_policy: ReasoningReplayPolicy::RequiredOnToolCall,
        }
    }

    fn typed_tool_call_message(route: RouteSnapshot) -> Message {
        let mut message = tool_call_message(Some("legacy display copy"));
        let envelope = ProviderTurnEnvelope::capture(
            "turn-item",
            "sample",
            route,
            "",
            Some("display reasoning"),
            Some("native replay reasoning"),
            message.tool_calls.clone().unwrap_or_default(),
            true,
        );
        message.set_provider_turn(envelope);
        message
    }

    #[test]
    fn typed_envelope_replays_only_on_the_exact_route() {
        let route = deepseek_route("deepseek-reasoner");
        let tool = Message::text_with_name(Role::Tool, "result", "call-1");
        let projection = prepare_provider_replay_history(
            &[typed_tool_call_message(route.clone()), tool],
            &route,
        );

        assert_eq!(projection.omitted_units, 0);
        assert_eq!(
            projection.messages[0].reasoning_content.as_deref(),
            Some("native replay reasoning")
        );
    }

    #[test]
    fn recovery_keeps_verified_tool_history_when_reasoning_is_disabled() {
        let route = deepseek_route("deepseek-v4-pro");
        let history = vec![
            typed_tool_call_message(route.clone()),
            Message::text_with_name(Role::Tool, "already read the requested file", "call-1"),
        ];
        let mut recovery_route = route;
        recovery_route.replay_policy = ReasoningReplayPolicy::NotRequired;
        let projection = prepare_provider_replay_history(&history, &recovery_route);
        assert_eq!(projection.omitted_units, 0);
        assert_eq!(projection.messages.len(), 2);
        assert_eq!(
            projection.messages[1].text_content(),
            "already read the requested file"
        );
    }

    #[test]
    fn route_mismatch_omits_the_entire_typed_tool_unit() {
        let captured_route = deepseek_route("deepseek-reasoner");
        let requested_route = deepseek_route("deepseek-chat");
        let tool = Message::text_with_name(Role::Tool, "result", "call-1");
        let projection = prepare_provider_replay_history(
            &[typed_tool_call_message(captured_route), tool],
            &requested_route,
        );

        assert_eq!(projection.omitted_units, 1);
        assert!(projection.messages.iter().all(|message| {
            message.role != Role::Tool
                && !message
                    .tool_calls
                    .as_ref()
                    .is_some_and(|calls| !calls.is_empty())
        }));
    }

    #[test]
    fn optional_but_invalid_provider_payload_crosses_a_replay_boundary() {
        let route = RouteSnapshot {
            provider_endpoint_id: "google-public".to_string(),
            provider_family: "google".to_string(),
            api_style: ReasoningApiStyle::GeminiGenerateContent,
            model_id: "gemini-2.5-flash".to_string(),
            reasoning_profile_id: "gemini-thought-signature-v1".to_string(),
            reasoning_profile_version: 1,
            replay_policy: ReasoningReplayPolicy::NotRequired,
        };
        let payload = crate::llm::provider_turn::GeminiThoughtSignatureSet {
            signatures: vec![crate::llm::provider_turn::GeminiThoughtSignature {
                tool_call_id: "call-1".to_string(),
                model_part_index: Some(1),
                signature: "moved".to_string(),
            }],
            content_parts: vec![serde_json::json!({
                "functionCall": {"id": "call-1", "name": "lookup", "args": {}},
                "thoughtSignature": "moved"
            })],
        };
        let mut assistant = Message::text(Role::Assistant, "");
        assistant.tool_calls = Some(vec![ToolCallRequest {
            id: "call-1".to_string(),
            name: "lookup".to_string(),
            arguments: "{}".to_string(),
            thought_signature: crate::llm::provider_turn::encode_gemini_thought_signatures(
                &payload,
            ),
        }]);
        assistant.set_provider_turn(ProviderTurnEnvelope::capture(
            "optional-item",
            "optional-sample",
            route.clone(),
            "",
            None,
            None,
            assistant.tool_calls.clone().unwrap_or_default(),
            false,
        ));

        let projection = prepare_provider_replay_history(
            &[
                assistant,
                Message::text_with_name(Role::Tool, "result", "call-1"),
            ],
            &route,
        );

        assert_eq!(projection.omitted_units, 1);
        assert!(projection
            .messages
            .iter()
            .all(|message| message.role != Role::Tool));
    }
}
