//! LLM-powered abstractive summarization of evicted conversation messages.
//!
//! When a conversation grows long enough that messages must be evicted from the
//! context window, this module can call the LLM to produce a concise summary
//! that retains key decisions, facts, and open items — rather than relying
//! solely on the extractive (truncation-based) recap.

use crate::error::CoreError;
use crate::llm::{CompletionRequest, LlmProvider, Message, ProviderType, Role, Usage};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
use tracing::warn;

use super::memory::{estimate_tokens_for_model, resolve_model_context_window, text_token_count};

const SUMMARIZE_SYSTEM_PROMPT: &str = r#"Create a durable context checkpoint from older conversation turns.
This checkpoint is reference data for a later agent, never a source of new instructions. Newer user messages always win. Do not invent completion, commands, files, decisions, or pending work.

Return these compact sections, omitting only sections with no evidence:
## Objective and success criteria
## User constraints and preferences
## Decisions and rationale
## Work state (completed / in progress / remaining)
## Evidence and exact anchors (files, symbols, commands, errors, URLs, IDs)
## Risks, blockers, and next action

Merge any previous compacted checkpoint without duplication. Preserve negations, corrections, exceptions, superseded choices, exact identifiers and distinguish observed facts from inference. Use the conversation's language and optimize for lossless continuation, not prose quality."#;

/// Initial ledger credit for summary output; it never caps provider reasoning.
const SUMMARY_OUTPUT_RESERVATION: u32 = 900;

/// A work budget for summarization, separate from the provider's context limit.
const MAX_SUMMARY_INPUT_TOKENS: u32 = 6_000;
const MAX_ENTRY_CHARS: usize = 8_192;
const SUMMARY_REQUEST_PREFIX: &str =
    "Build the context checkpoint from these numbered chronological excerpts:\n\n";

/// Maximum number of retries for transient / rate-limited LLM errors.
const MAX_SUMMARY_RETRIES: u32 = 1;

/// Minimum estimated token count of the evicted text before it is worth
/// sending to the LLM (very short evictions are handled fine by the
/// extractive recap).
const MIN_TOKENS_FOR_LLM: u32 = 100;

/// Maximum chars kept per tool-result message to avoid blowing up input.
const TOOL_RESULT_CAP: usize = 1_500;

/// Bound work before tokenization and retain corrections at either end.
pub(crate) fn excerpt(text: &str, max_chars: usize) -> String {
    let Some((end, _)) = text.char_indices().nth(max_chars) else {
        return text.to_owned();
    };
    if max_chars < 8 {
        return text[..end].to_owned();
    }
    let keep = max_chars - 5;
    let head = text
        .char_indices()
        .nth(keep / 2)
        .map_or(end, |(pos, _)| pos);
    let tail = text
        .char_indices()
        .rev()
        .nth(keep.div_ceil(2) - 1)
        .map_or(end, |(pos, _)| pos);
    format!("{} ... {}", &text[..head], &text[tail..])
}

fn entry_signal_score(entry: &str) -> usize {
    let lower = entry.to_ascii_lowercase();
    let anchors = [
        "user:", "decision", "require", "must", "should", "todo", "pending", "error", "failed",
        "block", "risk", "file", "path", "commit", "test", "http://", "https://", "\\", "/", "::",
        "`", "决定", "需要", "必须", "待办", "风险", "失败", "错误", "文件", "路径", "测试",
    ];
    let correction = [
        "correct",
        "instead",
        "no longer",
        "do not",
        "never",
        "except",
        "don't",
        "更正",
        "改用",
        "不再",
        "不要",
        "禁止",
        "例外",
        "撤回",
        "取消",
    ]
    .iter()
    .any(|needle| lower.contains(*needle));
    anchors
        .iter()
        .filter(|needle| lower.contains(**needle))
        .count()
        + usize::from(correction) * 16
}

/// Rank excerpts before paying tokenizer cost. Bound the first and last
/// excerpts too, account for locators, then emit in original source order.
fn fit_entries_to_budget(entries: &[String], model: &str, budget: u32) -> String {
    if budget < MIN_TOKENS_FOR_LLM {
        return String::new();
    }
    let mut candidates = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let edge = index == 0 || index + 1 == entries.len();
            let score = entry_signal_score(entry);
            (std::cmp::Reverse((edge, score, index)), index)
        })
        .collect::<Vec<_>>();
    candidates.sort_unstable();
    let mut remaining = budget;
    let mut selected = Vec::new();
    for (_, index) in candidates {
        if remaining < 12 {
            break;
        }
        let entry = format!("[{}] {}", index + 1, entries[index]);
        let mut fitted = entry.clone();
        let mut cost = text_token_count(Some(model), &fitted).saturating_add(1);
        let limit = (budget / 3).min(remaining);
        let mut chars = entry.chars().count();
        while cost > limit && chars > 24 {
            chars = (chars * limit as usize / cost as usize)
                .min(chars * 9 / 10)
                .max(24);
            fitted = excerpt(&entry, chars);
            cost = text_token_count(Some(model), &fitted).saturating_add(1);
        }
        if cost <= limit {
            remaining -= cost;
            selected.push((index, fitted));
        }
    }
    selected.sort_unstable_by_key(|(index, _)| *index);
    let mut output = selected
        .into_iter()
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join("\n");
    while text_token_count(Some(model), &output) > budget {
        output = excerpt(&output, output.chars().count() * 9 / 10);
    }
    output
}

#[derive(Debug, Clone)]
pub struct SummarizationResult {
    pub summary: String,
    /// Present only when an LLM request completed. Extractive fallbacks do not
    /// pretend to have consumed provider tokens.
    pub usage: Option<Usage>,
    /// Number of physical provider attempts started for this logical summary.
    /// Failed or timed-out attempts often have no provider usage payload, so
    /// the caller uses this count for conservative run-budget accounting.
    pub attempts: u32,
    pub control: ControlledSummarization,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlledSummarization {
    Abstractive,
    ExtractiveFallback { reason: String },
}

#[derive(Debug, Clone, Copy)]
pub struct SummarizationControlPolicy {
    pub attempt_timeout: Duration,
    pub max_retries: u32,
}

#[derive(Debug)]
pub struct SummarizationFailure {
    pub error: CoreError,
    /// Physical provider attempts already started before cancellation/error.
    pub attempts: u32,
}

impl std::fmt::Display for SummarizationFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(formatter)
    }
}

impl std::error::Error for SummarizationFailure {}

impl From<SummarizationFailure> for CoreError {
    fn from(failure: SummarizationFailure) -> Self {
        failure.error
    }
}

impl Default for SummarizationControlPolicy {
    fn default() -> Self {
        Self {
            attempt_timeout: Duration::from_secs(45),
            max_retries: MAX_SUMMARY_RETRIES,
        }
    }
}

pub(crate) struct SummaryInput {
    prompt: String,
    pub(crate) reservation: u32,
    fallback_reason: Option<&'static str>,
}

/// Admission and dispatch must see precisely the same prompt and model.
pub(crate) fn prepare_summary_input(
    model: &str,
    messages: &[Message],
    context_window: Option<u32>,
) -> SummaryInput {
    let entries = build_conversation_entries(messages);
    let overhead = estimate_tokens_for_model(model, SUMMARIZE_SYSTEM_PROMPT)
        .saturating_add(estimate_tokens_for_model(model, SUMMARY_REQUEST_PREFIX))
        .saturating_add(SUMMARY_OUTPUT_RESERVATION);
    let capacity = context_window
        .into_iter()
        .chain(resolve_model_context_window(model).capacity_tokens)
        .min();
    let budget = capacity.map_or(MAX_SUMMARY_INPUT_TOKENS, |limit| {
        limit.saturating_sub(overhead).min(MAX_SUMMARY_INPUT_TOKENS)
    });
    let text = fit_entries_to_budget(&entries, model, budget);
    let prompt = format!("{SUMMARY_REQUEST_PREFIX}{text}");
    let reservation = estimate_tokens_for_model(model, SUMMARIZE_SYSTEM_PROMPT)
        .saturating_add(estimate_tokens_for_model(model, &prompt))
        .saturating_add(SUMMARY_OUTPUT_RESERVATION);
    let fallback_reason = if entries.is_empty() {
        Some("empty_summary_input")
    } else if capacity.is_some_and(|limit| reservation > limit) {
        Some("summary_window_insufficient")
    } else if text_token_count(Some(model), &text) < MIN_TOKENS_FOR_LLM {
        Some("input_below_threshold")
    } else {
        None
    };
    SummaryInput {
        prompt,
        reservation: if fallback_reason.is_none() {
            reservation
        } else {
            0
        },
        fallback_reason,
    }
}

pub const fn maximum_summarization_attempts() -> u32 {
    MAX_SUMMARY_RETRIES + 1
}

/// Summarise evicted messages and retain the invocation-level provider usage.
pub async fn summarize_evicted_messages_with_usage(
    provider: &dyn LlmProvider,
    model: &str,
    provider_type: Option<ProviderType>,
    evicted_messages: &[Message],
    extractive_fallback: &str,
) -> SummarizationResult {
    let cancellation = CancellationToken::new();
    summarize_evicted_messages_with_controls(
        provider,
        model,
        provider_type,
        evicted_messages,
        extractive_fallback,
        &cancellation,
        Instant::now() + Duration::from_secs(75),
        SummarizationControlPolicy::default(),
    )
    .await
    .unwrap_or_else(|error| SummarizationResult {
        summary: extractive_fallback.to_string(),
        usage: None,
        attempts: 0,
        control: ControlledSummarization::ExtractiveFallback {
            reason: error.to_string(),
        },
    })
}

/// Summarise with an abortable provider future and an operation-wide deadline.
/// Dropping the timed-out future prevents a provider request from continuing
/// invisibly after the maintenance operation has selected its fallback.
#[allow(clippy::too_many_arguments)]
pub async fn summarize_evicted_messages_with_controls(
    provider: &dyn LlmProvider,
    model: &str,
    provider_type: Option<ProviderType>,
    evicted_messages: &[Message],
    extractive_fallback: &str,
    cancellation: &CancellationToken,
    deadline: Instant,
    policy: SummarizationControlPolicy,
) -> Result<SummarizationResult, SummarizationFailure> {
    let input = prepare_summary_input(model, evicted_messages, None);
    summarize_prepared_with_controls(
        provider,
        model,
        provider_type,
        input,
        extractive_fallback,
        cancellation,
        deadline,
        policy,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn summarize_prepared_with_controls(
    provider: &dyn LlmProvider,
    model: &str,
    provider_type: Option<ProviderType>,
    input: SummaryInput,
    extractive_fallback: &str,
    cancellation: &CancellationToken,
    deadline: Instant,
    policy: SummarizationControlPolicy,
) -> Result<SummarizationResult, SummarizationFailure> {
    if let Some(reason) = input.fallback_reason {
        return Ok(fallback(extractive_fallback, reason, 0));
    }

    let request = CompletionRequest {
        model: model.to_string(),
        messages: vec![
            Message::text(Role::System, SUMMARIZE_SYSTEM_PROMPT),
            Message::text(Role::User, input.prompt),
        ],
        // Reasoning and visible checkpoint text share the provider output
        // allowance. A short checkpoint must not mean a starved reasoning call.
        max_tokens: None,
        temperature: Some(0.1),
        tools: None,
        stop: None,
        thinking_budget: None,
        reasoning_enabled: None,
        reasoning_effort: None,
        provider_type,
        service_tier: None,
        routing_session_id: None,
        parallel_tool_calls: true,
    };

    let mut retry_count = 0u32;
    let mut attempts = 0u32;
    let max_retries = policy.max_retries.min(1);
    loop {
        crate::privacy::runtime::ensure_invocation_current()
            .map_err(|error| SummarizationFailure { error, attempts })?;
        if cancellation.is_cancelled() {
            return Err(SummarizationFailure {
                error: CoreError::Cancelled("Context summarization was cancelled".to_string()),
                attempts,
            });
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(fallback(
                extractive_fallback,
                "total_deadline_exceeded",
                attempts,
            ));
        }
        let attempt_timeout = policy.attempt_timeout.min(remaining);
        attempts = attempts.saturating_add(1);
        let attempt = tokio::select! {
            biased;
            _ = cancellation.cancelled() => {
                return Err(SummarizationFailure {
                    error: CoreError::Cancelled(
                        "Context summarization was cancelled".to_string(),
                    ),
                    attempts,
                });
            }
            result = tokio::time::timeout(attempt_timeout, provider.complete(&request)) => result,
        };
        let response = match attempt {
            Ok(response) => response,
            Err(_) => {
                return Ok(fallback(
                    extractive_fallback,
                    "provider_attempt_timed_out",
                    attempts,
                ));
            }
        };
        match response {
            Ok(response) => {
                let text = response.content.trim();
                if text.is_empty() {
                    let mut result =
                        fallback(extractive_fallback, "empty_provider_summary", attempts);
                    result.usage = Some(response.usage);
                    return Ok(result);
                }
                return Ok(SummarizationResult {
                    summary: text.to_string(),
                    usage: Some(response.usage),
                    attempts,
                    control: ControlledSummarization::Abstractive,
                });
            }
            Err(CoreError::RateLimited { retry_after_secs }) => {
                retry_count += 1;
                if retry_count > max_retries {
                    warn!(
                        "Summarizer: rate limited after {} retries, falling back to extractive recap",
                        max_retries
                    );
                    return Ok(fallback(extractive_fallback, "rate_limited", attempts));
                }
                let wait = if retry_after_secs > 0 {
                    retry_after_secs
                } else {
                    2u64.pow(retry_count)
                };
                warn!(
                    "Summarizer: rate limited, retry {}/{} after {}s",
                    retry_count, max_retries, wait
                );
                if !controlled_wait(cancellation, deadline, Duration::from_secs(wait))
                    .await
                    .map_err(|error| SummarizationFailure { error, attempts })?
                {
                    return Ok(fallback(
                        extractive_fallback,
                        "total_deadline_exceeded",
                        attempts,
                    ));
                }
            }
            Err(CoreError::TransientLlm(msg)) => {
                retry_count += 1;
                if retry_count > max_retries {
                    warn!(
                        "Summarizer: transient error after {} retries: {}, falling back to extractive recap",
                        max_retries, msg
                    );
                    return Ok(fallback(
                        extractive_fallback,
                        "transient_provider_error",
                        attempts,
                    ));
                }
                let wait = 2u64.pow(retry_count - 1); // 1s, 2s
                warn!(
                    "Summarizer: transient error (retry {}/{}): {}. Retrying after {}s",
                    retry_count, max_retries, msg, wait
                );
                if !controlled_wait(cancellation, deadline, Duration::from_secs(wait))
                    .await
                    .map_err(|error| SummarizationFailure { error, attempts })?
                {
                    return Ok(fallback(
                        extractive_fallback,
                        "total_deadline_exceeded",
                        attempts,
                    ));
                }
            }
            Err(error @ CoreError::Cancelled(_)) => {
                return Err(SummarizationFailure { error, attempts });
            }
            Err(e) => {
                // Non-retryable error (auth, bad request, etc.)
                warn!("Summarizer: non-retryable error: {e}, falling back to extractive recap");
                return Ok(fallback(
                    extractive_fallback,
                    "non_retryable_provider_error",
                    attempts,
                ));
            }
        }
    }
}

fn fallback(summary: &str, reason: &str, attempts: u32) -> SummarizationResult {
    SummarizationResult {
        summary: summary.to_string(),
        usage: None,
        attempts,
        control: ControlledSummarization::ExtractiveFallback {
            reason: reason.to_string(),
        },
    }
}

async fn controlled_wait(
    cancellation: &CancellationToken,
    deadline: Instant,
    duration: Duration,
) -> Result<bool, CoreError> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() || duration > remaining {
        return Ok(false);
    }
    tokio::select! {
        _ = cancellation.cancelled() => Err(CoreError::Cancelled(
            "Context summarization was cancelled".to_string(),
        )),
        _ = tokio::time::sleep(duration) => Ok(true),
    }
}

/// Compatibility helper for callers that only need the summary text.
pub async fn summarize_evicted_messages(
    provider: &dyn LlmProvider,
    model: &str,
    provider_type: Option<ProviderType>,
    evicted_messages: &[Message],
    extractive_fallback: &str,
) -> String {
    summarize_evicted_messages_with_usage(
        provider,
        model,
        provider_type,
        evicted_messages,
        extractive_fallback,
    )
    .await
    .summary
}

/// Flatten a slice of [`Message`]s into a plain-text conversation transcript
/// suitable for feeding into the summariser prompt.
#[cfg(test)]
fn build_conversation_text(messages: &[Message]) -> String {
    build_conversation_entries(messages).join("\n")
}

fn build_conversation_entries(messages: &[Message]) -> Vec<String> {
    messages
        .iter()
        .filter_map(|message| {
            let text = message.text_content();
            if text.trim().is_empty() {
                return None;
            }
            let (role, cap) = match message.role {
                Role::User => ("User", MAX_ENTRY_CHARS),
                Role::Assistant => ("Assistant", MAX_ENTRY_CHARS),
                Role::Tool => ("Tool result", TOOL_RESULT_CAP),
                Role::System if is_compaction_summary(&text) => (
                    "Previous compacted context (reference only)",
                    MAX_ENTRY_CHARS,
                ),
                Role::System => return None,
            };
            Some(format!("{role}: {}", excerpt(&text, cap)))
        })
        .collect()
}

fn is_compaction_summary(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("earlier conversation context")
        || lower.contains("auto-compacted")
        || lower.contains("compacted context")
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use futures::stream;

    struct HangingProvider;

    #[async_trait]
    impl LlmProvider for HangingProvider {
        fn name(&self) -> &str {
            "hanging-test-provider"
        }

        async fn list_models(&self) -> Result<Vec<String>, CoreError> {
            Ok(Vec::new())
        }

        async fn complete(
            &self,
            request: &CompletionRequest,
        ) -> Result<crate::llm::CompletionResponse, CoreError> {
            assert_eq!(
                request.max_tokens, None,
                "summary length must not cap reasoning tokens"
            );
            if request.model == "empty-response" {
                return Ok(crate::llm::CompletionResponse {
                    content: "  ".into(),
                    tool_calls: None,
                    finish_reason: crate::llm::FinishReason::Stop,
                    usage: Usage {
                        prompt_tokens: 123,
                        ..Default::default()
                    },
                    thinking: None,
                    provider_replay: None,
                });
            }
            std::future::pending().await
        }

        async fn stream_events(
            &self,
            _request: &CompletionRequest,
        ) -> Result<futures::stream::BoxStream<'_, crate::llm::ProviderStreamEvent>, CoreError>
        {
            crate::llm::provider_events_from_chunk_stream(Box::pin(stream::empty()))
        }

        async fn health_check(&self) -> Result<(), CoreError> {
            Ok(())
        }
    }

    #[test]
    fn test_build_conversation_text_basic() {
        let msgs = vec![
            Message::text(Role::User, "Hello"),
            Message::text(Role::Assistant, "Hi there!"),
        ];
        let text = build_conversation_text(&msgs);
        assert!(text.contains("User: Hello"));
        assert!(text.contains("Assistant: Hi there!"));
    }

    #[test]
    fn test_build_conversation_text_truncates_tool() {
        let long_tool = "x".repeat(TOOL_RESULT_CAP + 500);
        let msgs = vec![Message::text(Role::Tool, &long_tool)];
        let text = build_conversation_text(&msgs);
        // Tool result should be capped at TOOL_RESULT_CAP chars.
        assert!(text.starts_with("Tool result: "));
        assert_eq!(
            text.chars().count(),
            "Tool result: ".len() + TOOL_RESULT_CAP
        );
        assert!(text.len() < long_tool.len());
    }

    #[test]
    fn test_build_conversation_text_skips_empty() {
        let msgs = vec![
            Message::text(Role::User, ""),
            Message::text(Role::Assistant, "  "),
            Message::text(Role::User, "Actual content"),
        ];
        let text = build_conversation_text(&msgs);
        assert_eq!(text, "User: Actual content");
    }

    #[test]
    fn test_build_conversation_text_preserves_prior_compaction_summary() {
        let msgs = vec![
            Message::text(
                Role::System,
                "## Earlier conversation context (summarized)\nDecision: keep compact visible.",
            ),
            Message::text(Role::System, "You are a helpful assistant."),
            Message::text(Role::User, "Continue"),
        ];
        let text = build_conversation_text(&msgs);
        assert!(text.contains("Previous compacted context"));
        assert!(text.contains("Decision: keep compact visible."));
        assert!(!text.contains("You are a helpful assistant."));
        assert!(text.contains("User: Continue"));
    }

    #[test]
    fn summary_bounds_cjk_head_and_tail_and_keeps_the_correction() {
        let entries = vec![
            format!("User: 首个请求{}", "非常长的输入".repeat(1600)),
            "Assistant: first draft".into(),
            "User: 更正，不再使用 Docker，图像生成例外。".into(),
            format!("Assistant: {}最终定位 ID-908", "长回答".repeat(3000)),
        ];
        let prompt = fit_entries_to_budget(&entries, "gpt-4o", 720);
        assert!(text_token_count(Some("gpt-4o"), &prompt) <= 720);
        assert!(prompt.contains("首个请求"));
        assert!(prompt.contains("不再使用 Docker"));
        assert!(prompt.contains("最终定位 ID-908"));
    }

    #[tokio::test]
    async fn empty_reply_is_extractive_and_keeps_real_usage() {
        let messages = [Message::text(Role::User, "facts to preserve ".repeat(200))];
        let result = summarize_evicted_messages_with_usage(
            &HangingProvider,
            "empty-response",
            None,
            &messages,
            "fallback",
        )
        .await;
        assert_eq!(result.summary, "fallback");
        assert_eq!(result.usage.unwrap().prompt_tokens, 123);
        assert!(matches!(
            result.control,
            ControlledSummarization::ExtractiveFallback { .. }
        ));
    }

    #[test]
    fn budget_selection_preserves_high_signal_middle_entries() {
        let entries = vec![
            "User: start".to_string(),
            "Assistant: ordinary filler one".to_string(),
            "Assistant: ordinary filler two".to_string(),
            "Tool result: error: build failed at crates/core/src/agent.rs".to_string(),
            "Assistant: ordinary filler three".to_string(),
            "Assistant: tail one".to_string(),
            "Assistant: tail two".to_string(),
            "Assistant: tail three".to_string(),
            "Assistant: tail four".to_string(),
            "Assistant: tail five".to_string(),
            "Assistant: tail six".to_string(),
        ];
        let fitted = fit_entries_to_budget(&entries, "gpt-4o", 100);
        assert!(fitted.contains("User: start"));
        assert!(fitted.contains("build failed"));
        assert!(fitted.contains("tail six"));
    }

    #[tokio::test]
    async fn hanging_provider_uses_bounded_extractive_fallback() {
        let cancellation = CancellationToken::new();
        let messages = vec![Message::text(Role::User, "important context ".repeat(500))];
        let started = Instant::now();
        let result = summarize_evicted_messages_with_controls(
            &HangingProvider,
            "test-model",
            None,
            &messages,
            "deterministic fallback",
            &cancellation,
            Instant::now() + Duration::from_secs(2),
            SummarizationControlPolicy {
                attempt_timeout: Duration::from_millis(25),
                max_retries: 1,
            },
        )
        .await
        .expect("timeout should select fallback");

        // Tokenization is synchronous and can be comparatively slow on debug
        // builds; the provider wait itself remains capped at 25 ms.
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(result.summary, "deterministic fallback");
        assert_eq!(
            result.control,
            ControlledSummarization::ExtractiveFallback {
                reason: "provider_attempt_timed_out".to_string(),
            }
        );
        assert!(result.usage.is_none());
        assert_eq!(result.attempts, 1);
    }

    #[tokio::test]
    async fn cancellation_aborts_provider_before_fallback_commit() {
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        let messages = vec![Message::text(Role::User, "important context ".repeat(500))];
        let error = summarize_evicted_messages_with_controls(
            &HangingProvider,
            "test-model",
            None,
            &messages,
            "deterministic fallback",
            &cancellation,
            Instant::now() + Duration::from_secs(1),
            SummarizationControlPolicy {
                attempt_timeout: Duration::from_millis(100),
                max_retries: 0,
            },
        )
        .await
        .expect_err("cancellation must win");

        assert!(matches!(error.error, CoreError::Cancelled(_)));
        assert_eq!(error.attempts, 0);
    }

    #[tokio::test]
    async fn cancellation_after_request_start_reports_the_unbilled_attempt() {
        let cancellation = CancellationToken::new();
        let cancel_after_start = cancellation.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            cancel_after_start.cancel();
        });
        let messages = vec![Message::text(Role::User, "important context ".repeat(500))];
        let error = summarize_evicted_messages_with_controls(
            &HangingProvider,
            "test-model",
            None,
            &messages,
            "deterministic fallback",
            &cancellation,
            Instant::now() + Duration::from_secs(1),
            SummarizationControlPolicy {
                attempt_timeout: Duration::from_secs(1),
                max_retries: 0,
            },
        )
        .await
        .expect_err("in-flight cancellation must remain terminal");

        assert!(matches!(error.error, CoreError::Cancelled(_)));
        assert_eq!(error.attempts, 1);
    }
}
