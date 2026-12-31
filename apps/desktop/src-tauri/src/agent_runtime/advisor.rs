//! Single-request subscription inference. Advisors have no tools, chat transcript, or workspace.
use super::{codex, copilot, protocol_error};
use async_trait::async_trait;
use nexa_core::{
    error::CoreError,
    llm::{CompletionRequest, CompletionResponse, FinishReason, Role, Usage},
    mixture_of_agents::MoaAdvisorModel,
};

pub(crate) fn record_usage(
    db: &std::sync::Arc<nexa_core::db::Database>,
    conversation: &str,
    turn: &str,
    cancel: &nexa_core::agent::CancellationToken,
    slot: &nexa_core::mixture_of_agents::MoaReferenceSlot,
    usage: &Usage,
    accepted: bool,
) -> Result<(), CoreError> {
    super::usage_accounting::RuntimeUsageAccounting::new(
        db.clone(),
        conversation.into(),
        turn.into(),
        &slot.provider,
        cancel.clone(),
        None,
    )?
    .finish_advisor(&slot.model, usage, accepted)
}

/// Preserve the user's chosen slot on initialization failure. It participates
/// in the normal receipt and deadline path without retrying another account.
pub(crate) struct UnavailableAdvisor;

#[async_trait]
impl MoaAdvisorModel for UnavailableAdvisor {
    async fn advise(&self, _: &CompletionRequest) -> Result<CompletionResponse, CoreError> {
        Err(CoreError::Llm("Advisor connection unavailable".into()))
    }
}

pub(crate) enum SubscriptionAdvisor {
    Codex,
    Copilot,
}

impl SubscriptionAdvisor {
    pub(crate) fn for_provider(provider: &str) -> Option<Self> {
        match provider {
            "openai_codex" => Some(Self::Codex),
            "github_copilot" => Some(Self::Copilot),
            _ => None,
        }
    }
}

#[async_trait]
impl MoaAdvisorModel for SubscriptionAdvisor {
    async fn advise(&self, request: &CompletionRequest) -> Result<CompletionResponse, CoreError> {
        if request
            .tools
            .as_ref()
            .is_some_and(|tools| !tools.is_empty())
        {
            return Err(protocol_error("MoA advisors cannot receive tools"));
        }
        let (instruction, evidence) = request
            .messages
            .split_first()
            .filter(|(message, _)| message.role == Role::System)
            .ok_or_else(|| protocol_error("Missing advisor instructions"))?;
        // The core has already redacted and bounded these messages. Preserve role boundaries
        // as quoted data and keep native provider credentials inside the signed-in CLI.
        let evidence = evidence
            .iter()
            .map(|message| {
                serde_json::json!({
                    "role": message.role, "text": message.text_content()
                })
            })
            .collect::<Vec<_>>();
        let prompt = serde_json::to_string(&evidence).map_err(protocol_error)?;
        let cwd = tempfile::tempdir().map_err(protocol_error)?;
        let instructions = instruction.text_content();
        let effort = request
            .reasoning_effort
            .as_ref()
            .map(serde_json::to_value)
            .transpose()
            .map_err(protocol_error)?;
        let effort = effort.as_ref().and_then(serde_json::Value::as_str);
        let (content, usage) = match self {
            Self::Codex => {
                codex::advise(&request.model, &instructions, &prompt, cwd.path(), effort).await?
            }
            Self::Copilot => {
                copilot::advise(&request.model, &instructions, &prompt, cwd.path(), effort).await?
            }
        };
        if content.trim().is_empty() {
            return Err(protocol_error(
                "The subscription advisor returned no answer",
            ));
        }
        Ok(CompletionResponse {
            content,
            usage,
            tool_calls: None,
            finish_reason: FinishReason::Stop,
            thinking: None,
            provider_replay: None,
        })
    }
}

pub(super) fn usage(data: &serde_json::Value) -> Usage {
    let tokens = |key: &str| data[key].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32;
    let prompt_tokens = tokens("inputTokens");
    let completion_tokens = tokens("outputTokens");
    Usage {
        prompt_tokens,
        completion_tokens,
        total_tokens: data["totalTokens"].as_u64().map_or_else(
            || prompt_tokens.saturating_add(completion_tokens),
            |n| n.min(u32::MAX as u64) as u32,
        ),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::stream::BoxStream;
    use nexa_core::llm::{LlmProvider, Message, ProviderStreamEvent};
    use nexa_core::mixture_of_agents::{MoaAdvisor, MoaPreset, MoaPresetId, MoaProvider};
    use std::sync::Arc;

    // Return the advisor tail as the acting provider's answer so this smoke can
    // inspect the handoff without sending another subscription/API request.
    struct InspectHandoff;

    #[async_trait]
    impl LlmProvider for InspectHandoff {
        fn name(&self) -> &str {
            "smoke-aggregator"
        }
        async fn list_models(&self) -> Result<Vec<String>, CoreError> {
            unreachable!()
        }
        async fn health_check(&self) -> Result<(), CoreError> {
            unreachable!()
        }
        async fn stream_events(
            &self,
            _: &CompletionRequest,
        ) -> Result<BoxStream<'_, ProviderStreamEvent>, CoreError> {
            unreachable!()
        }
        async fn complete(
            &self,
            request: &CompletionRequest,
        ) -> Result<CompletionResponse, CoreError> {
            Ok(CompletionResponse {
                content: request.messages.last().unwrap().text_content(),
                usage: Usage::default(),
                finish_reason: FinishReason::Stop,
                tool_calls: None,
                thinking: None,
                provider_replay: None,
            })
        }
    }

    #[tokio::test]
    #[ignore = "one opted-in subscription inference with a synthetic control list and no tools"]
    async fn fast_control_subscription_choice_probe() {
        let provider = std::env::var("NEXA_MOA_TEST_PROVIDER").expect("choose a subscription");
        let model = std::env::var("NEXA_MOA_TEST_MODEL").expect("choose a model");
        let advisor =
            SubscriptionAdvisor::for_provider(&provider).expect("unsupported subscription");
        let request = CompletionRequest {
            model,
            reasoning_effort: Some(nexa_core::llm::ReasoningEffort::Low),
            messages: vec![
                Message::text(Role::System,"Select one button from the supplied synthetic accessibility tree. Output only its ID, without punctuation. No explanation."),
                Message::text(Role::User,"当前窗口有三个按钮。a7 是重置，b8 是取消，c9 是确定。点击取消。"),
            ],
            ..Default::default()
        };
        let started = std::time::Instant::now();
        let response =
            tokio::time::timeout(std::time::Duration::from_secs(40), advisor.advise(&request))
                .await
                .expect("subscription timed out")
                .unwrap_or_else(|_| panic!("subscription call unavailable"));
        assert!(
            response.content.trim() == "b8",
            "did not select the requested button"
        );
        println!("NEXA_FIXTURE_CHOICE b8 {}", started.elapsed().as_millis());
    }

    #[tokio::test]
    #[ignore = "uses one explicitly chosen model from a signed-in Codex or Copilot subscription"]
    async fn subscription_advisor_round_trip_without_tools() {
        let provider = std::env::var("NEXA_MOA_TEST_PROVIDER").unwrap();
        let model = std::env::var("NEXA_MOA_TEST_MODEL").unwrap();
        let preset = MoaPreset::builtin(MoaPresetId::FastReview, "open_ai", "smoke-actor");
        let mut slot = preset.references[0].clone();
        slot.provider = provider.clone();
        slot.model = model;
        let advisor = MoaAdvisor {
            slot,
            provider: Arc::new(SubscriptionAdvisor::for_provider(&provider).unwrap()),
        };
        let moa = MoaProvider::new(Arc::new(InspectHandoff), preset, vec![advisor]).unwrap();
        let result = moa
            .complete(&CompletionRequest {
                messages: vec![Message::text(
                    Role::User,
                    "Calculate 17 times 19. Give the numerical answer with digits.",
                )],
                ..Default::default()
            })
            .await
            .unwrap();
        let usage = moa.usage_snapshot().await;
        assert_eq!((usage.advisor_calls, usage.advisor_failures), (1, 0));
        assert!(
            result.content.contains("Private MoA Advisor Tail") && result.content.contains("323"),
            "advisor answer was missing or incorrect"
        );
    }
}
