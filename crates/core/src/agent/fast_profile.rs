//! Nexa Mode sampling policy for the already selected route. This only
//! narrows a provider request. It never selects an actor or enables a tool.

use super::{model_recovery, AgentConfig, AgentRequestKind, LlmProvider, ReasoningEffort};
use crate::llm::model_contract::ResolvedModelContract;
use crate::llm::reasoning_profile::{ReasoningEffortField, ThinkingModeControl};
use crate::nexa_mode::DesktopIntent;

impl AgentRequestKind {
    pub(super) fn wants_fast_minimum(self) -> bool {
        matches!(
            self,
            Self::FastComputerUse {
                minimum_reasoning: true
            } | Self::FastAnswer
        )
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct FastProfile {
    pub(super) tool_step_limit: Option<u32>,
    pub(super) routing_session_affinity: bool,
    pub(super) effort_budget_exclusive: bool,
}

fn minimum(
    config: &AgentConfig,
    contract: &ResolvedModelContract,
) -> Option<model_recovery::ModelProgressRecoveryControls> {
    // A model alias alone does not establish the endpoint's capabilities.
    // The control bar's Model choice retains the account's configured effort.
    if !config.request_kind.wants_fast_minimum()
        || !contract.catalog_authoritative
        || config.catalog_limits_authoritative == Some(false)
        || config.provider_type != Some(contract.provider_type)
        || config.reasoning_effort.as_ref().is_some_and(|effort| {
            matches!(
                effort,
                ReasoningEffort::Manual { .. } | ReasoningEffort::Native(_) | ReasoningEffort::None
            )
        })
    {
        return None;
    }
    let reasoning = contract.catalog_reasoning?;
    if !matches!(reasoning.mode.as_deref(), Some("optional" | "always"))
        || contract.reasoning.mode_control == ThinkingModeControl::Unsupported
    {
        return None;
    }
    Some(model_recovery::minimum_controls(
        reasoning,
        contract.reasoning.effort_field == ReasoningEffortField::NestedReasoning,
    ))
}

/// The pinned endpoint, effort and service settings remain fixed for this
/// executor. Resolve once rather than scanning the catalog at every step.
pub(super) fn configure(config: &mut AgentConfig, provider: &dyn LlmProvider) -> FastProfile {
    let Some(contract) = config
        .effective_model(provider)
        .ok()
        .and_then(|model| provider.configured_model_contract(model))
    else {
        return FastProfile::default();
    };
    let mut profile = FastProfile {
        routing_session_affinity: contract.cache.routing_session_affinity,
        effort_budget_exclusive: contract
            .catalog_reasoning
            .is_some_and(|r| r.effort_budget_exclusive),
        tool_step_limit: None,
    };
    let Some(minimum) = minimum(config, &contract) else {
        return profile;
    };
    // Some routes debit hidden reasoning against the same output limit.
    // Only use the shorter budget when thinking can actually be disabled.
    profile.tool_step_limit = if config.max_tokens.is_some()
        || config.request_kind == AgentRequestKind::FastAnswer
        || contract.catalog_tool_calling != Some(true)
        || contract.max_output_tokens.is_none()
    {
        None
    } else if minimum.reasoning_enabled == Some(false)
        && contract.reasoning.requested_mode(Some(false), None, None) == Some(false)
    {
        Some(1_024)
    } else if matches!(
        minimum.reasoning_effort,
        Some(ReasoningEffort::Minimal | ReasoningEffort::Low)
    ) {
        Some(4_096)
    } else {
        None
    };
    config.reasoning_enabled = minimum.reasoning_enabled;
    config.reasoning_effort = minimum.reasoning_effort;
    config.thinking_budget = minimum.thinking_budget;
    profile
}

/// Only a short, direct gesture or pointing request is likely to need a
/// compact tool envelope. Screen interpretation can be a long final answer.
pub(super) fn short_gesture(words: &str) -> bool {
    let words = words.trim().trim_end_matches(['。', '.']);
    words.len() <= 240
        && !words.contains(['\n', '\r', '，', ',', ';', '；', '。', '：', ':'])
        && super::fast_minimum_reasoning(words, false, true)
        && matches!(
            crate::nexa_mode::desktop_intent(words),
            DesktopIntent::Gesture | DesktopIntent::Guide
        )
}

pub(super) fn is_observation(call: &crate::llm::ToolCallRequest) -> bool {
    serde_json::from_str::<serde_json::Value>(&call.arguments).is_ok_and(|args| {
        matches!(
            args["action"].as_str(),
            Some("observe" | "look" | "list_windows")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{model_step::ModelStepRequestOptions, AgentExecutor, ToolRegistry};
    use crate::llm::{create_provider, CompletionRequest, ProviderConfig, ProviderType};

    fn request(
        provider_type: ProviderType,
        url: Option<&str>,
        model: &str,
        configure: impl FnOnce(&mut AgentConfig),
    ) -> (CompletionRequest, Option<u32>) {
        let provider = create_provider(ProviderConfig {
            provider_type,
            api_key: Some("test-only".into()),
            base_url: url.map(str::to_owned),
            org_id: None,
            timeout_secs: None,
            streaming: Default::default(),
        })
        .unwrap();
        let contract = provider.configured_model_contract(model).unwrap();
        let mut config = AgentConfig {
            provider_type: Some(provider_type),
            model: Some(model.into()),
            request_kind: AgentRequestKind::FastComputerUse {
                minimum_reasoning: true,
            },
            catalog_limits_authoritative: Some(contract.catalog_authoritative),
            resolved_catalog_limits: contract.catalog_limits(),
            reasoning_enabled: None,
            ..Default::default()
        };
        configure(&mut config);
        let executor = AgentExecutor::new(provider, ToolRegistry::new(), config);
        let plan = executor.resolved_output_budget(model);
        let request = executor
            .prepare_model_step_request(
                Vec::new(),
                &[],
                ModelStepRequestOptions {
                    native_search_plan: Default::default(),
                    model,
                    conversation_id: Some("private-chat"),
                    max_response_tokens: plan.effective_tokens,
                    wire_max_response_tokens: plan.wire_max_tokens_for_prompt(100),
                    force_answer_only: false,
                    reasoning_disabled_for_tool_loop: false,
                },
            )
            .unwrap();
        (
            request,
            plan.wire_max_tokens_for_step(100, executor.fast_profile.unwrap().tool_step_limit),
        )
    }

    #[test]
    fn verified_routes_distinguish_optional_and_mandatory_thinking() {
        for (route, model, effort, budget) in [
            (
                ProviderType::OpenAi,
                "gpt-6.2-sol",
                Some(ReasoningEffort::Low),
                4_096,
            ),
            (ProviderType::Anthropic, "claude-haiku-5-5", None, 1_024),
            (
                ProviderType::Google,
                "gemini-4-argon",
                Some(ReasoningEffort::Low),
                4_096,
            ),
            (ProviderType::DeepSeek, "deepseek-flash", None, 1_024),
        ] {
            let (req, gesture) = request(route, None, model, |_| {});
            assert_eq!(req.model, model);
            assert_eq!(req.reasoning_enabled, Some(effort.is_some()), "{model}");
            assert_eq!(req.reasoning_effort, effort, "{model}");
            assert_eq!(gesture, Some(budget), "{model}");
            assert!(req.max_tokens.is_some_and(|limit| limit > budget));
            assert_eq!(req.routing_session_id, None);
            assert!(!req.parallel_tool_calls);
        }
    }

    #[test]
    fn unknown_or_edited_routes_do_not_borrow_a_profile() {
        for (provider, url, model) in [
            (
                ProviderType::Custom,
                Some("https://internal.example/v1"),
                "gpt-6.2-sol",
            ),
            (
                ProviderType::OpenAi,
                Some("https://internal.example/v1"),
                "gpt-6.2-sol",
            ),
            (ProviderType::OpenAi, None, "private-model"),
        ] {
            let (req, gesture) = request(provider, url, model, |_| {});
            assert_eq!(req.reasoning_enabled, None);
            assert_eq!(req.reasoning_effort, None);
            assert_eq!(req.thinking_budget, None);
            assert_eq!(gesture, None);
            assert_eq!(req.routing_session_id, None);
        }
    }

    #[test]
    fn routing_affinity_is_limited_to_the_declared_route() {
        let model = "moonshotai/kimi-k3";
        let (public, _) = request(ProviderType::OpenRouter, None, model, |_| {});
        let (edited, _) = request(
            ProviderType::OpenRouter,
            Some("https://internal.example/v1"),
            model,
            |_| {},
        );
        let session = public.routing_session_id.expect("public gateway affinity");
        assert!(session.starts_with("nexa-") && !session.contains("private-chat"));
        assert!(edited.routing_session_id.is_none());
    }

    #[test]
    fn saved_limits_model_effort_and_answer_steps_keep_their_own_budgets() {
        let model = "gpt-6.2-sol";
        let (req, gesture) = request(ProviderType::OpenAi, None, model, |config| {
            config.max_tokens = Some(9_000);
            config.service_tier = Some(crate::model_catalog::ServiceTier::Fast);
        });
        assert_eq!(gesture, Some(9_000));
        assert_eq!(
            req.service_tier,
            Some(crate::model_catalog::ServiceTier::Fast)
        );
        let (req, gesture) = request(ProviderType::OpenAi, None, model, |config| {
            config.request_kind = AgentRequestKind::FastComputerUse {
                minimum_reasoning: false,
            };
            config.reasoning_effort = Some(ReasoningEffort::High);
        });
        assert_eq!(req.reasoning_effort, Some(ReasoningEffort::High));
        assert_eq!(gesture, req.max_tokens);
        let (req, gesture) = request(ProviderType::Google, None, "gemini-4-argon", |config| {
            config.request_kind = AgentRequestKind::FastAnswer;
        });
        assert_eq!(gesture, req.max_tokens);
    }

    #[test]
    fn compact_envelopes_are_for_short_gestures_only() {
        assert!(short_gesture("点击右上角的按钮"));
        assert!(short_gesture("Click the Calendar button once."));
        assert!(short_gesture("用箭头指向红色图标"));
        assert!(!short_gesture("打开网页查看我的余额并用箭头标出"));
        assert!(!short_gesture("看看屏幕上的内容并解释一下"));
        assert!(!short_gesture(
            "Click the Calendar button, then compare the events."
        ));
        assert!(!short_gesture("Explain how to use the button"));
        assert!(!short_gesture("输入一篇文章"));
    }
}
