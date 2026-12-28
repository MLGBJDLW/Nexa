//! Endpoint-scoped reasoning capabilities for OpenAI-compatible providers.
//!
//! The same model family can use different request fields when it is served
//! directly, through Alibaba Model Studio, or through a subscription endpoint.
//! Resolve that boundary once and let the wire adapter consume the profile.

use serde::{Deserialize, Serialize};

use crate::provider_catalog::{
    find_endpoint_model_preset, find_provider_preset, model_capabilities_from_catalog,
    ModelLifecycleStatus, ProviderModelPreset, ReasoningCapability,
};

use super::provider_boundary::{
    endpoint_id, is_alibaba_chat_endpoint, is_alibaba_coding_chat_endpoint,
    is_anthropic_public_endpoint, is_azure_openai_endpoint, is_deepseek_anthropic_endpoint,
    is_deepseek_public_endpoint, is_doubao_public_endpoint, is_google_public_endpoint,
    is_meta_model_api_model, is_mimo_public_endpoint, is_minimax_public_endpoint,
    is_mistral_public_endpoint, is_moonshot_public_endpoint, is_openai_public_endpoint,
    is_openrouter_public_endpoint, is_siliconflow_public_endpoint, is_xai_public_endpoint,
    is_zhipu_model_api_endpoint, provider_id,
};
use super::{ProviderType, ReasoningEffort};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ReasoningApiStyle {
    OpenAiChatCompletions,
    OpenAiResponses,
    AnthropicMessages,
    GeminiGenerateContent,
    BedrockConverse,
    Local,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ThinkingModeControl {
    Unsupported,
    ProviderDefault,
    AlwaysOn,
    AlwaysOnThinkingType,
    AlwaysOnEnableThinking,
    EnableThinking,
    ChatTemplateEnableThinking,
    ThinkingType,
    ThinkingTypeWithKeep,
    AdaptiveThinking,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ReasoningEffortField {
    None,
    TopLevel,
    NestedReasoning,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ReasoningBudgetField {
    None,
    ThinkingBudget,
    ReasoningBudget,
    NestedReasoning,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ReasoningEffortMapping {
    Exact,
    OpenAiCompatible,
    Qwen38Chat,
    Qwen4Max,
    DeepSeek,
    SiliconFlowDeepSeekFlash,
    ArkSeed,
    ArkSeed22,
    ArkGlm,
    ArkDeepSeek,
    ArkGlm52,
    ArkDeepSeekV4,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CapabilityConfidence {
    Verified,
    ConflictingDocs,
    CuratedCompatibility,
    Unknown,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ReasoningHistoryEncoding {
    ReasoningContent,
    ThinkTags,
    MistralContentChunks,
    ArkEncryptedContent,
    CopilotReasoning,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum ReasoningReplayPolicy {
    NotRequired,
    RequiredOnToolCall,
    RequiredAlways,
    OpaqueSignature,
    Forbidden,
    #[default]
    Unknown,
}

impl ReasoningReplayPolicy {
    pub fn requires_tool_call_payload(self) -> bool {
        matches!(
            self,
            Self::RequiredOnToolCall | Self::RequiredAlways | Self::OpaqueSignature
        )
    }

    pub fn authorizes_tool_call(self, payload_present: bool) -> bool {
        match self {
            Self::NotRequired => true,
            Self::RequiredOnToolCall | Self::RequiredAlways | Self::OpaqueSignature => {
                payload_present
            }
            Self::Forbidden | Self::Unknown => false,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ReasoningCaptureStatus {
    Captured,
    NotRequested,
    NotRequired,
    OmittedByProvider,
    MissingFromLegacyHistory,
    Interrupted,
    Truncated,
    Redacted,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReasoningEnvelope {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_payload: Option<serde_json::Value>,
    pub status: ReasoningCaptureStatus,
    pub required_for_replay: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_field: Option<String>,
    pub provider_id: String,
    pub model_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReasoningProfileKey {
    pub provider_id: String,
    pub endpoint_id: String,
    pub api_style: ReasoningApiStyle,
    pub model_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReasoningProfile {
    pub id: String,
    pub version: u32,
    pub key: ReasoningProfileKey,
    pub mode_control: ThinkingModeControl,
    pub effort_field: ReasoningEffortField,
    pub effort_mapping: ReasoningEffortMapping,
    pub accepted_efforts: Vec<ReasoningEffort>,
    pub default_effort: Option<ReasoningEffort>,
    #[serde(default)]
    pub default_enabled: Option<bool>,
    pub budget_field: ReasoningBudgetField,
    pub min_budget_tokens: Option<u32>,
    pub max_budget_tokens: Option<u32>,
    pub effort_budget_exclusive: bool,
    pub preserve_reasoning_history: bool,
    pub reasoning_history_encoding: ReasoningHistoryEncoding,
    pub replay_policy: ReasoningReplayPolicy,
    pub send_preserve_thinking: bool,
    #[serde(default)]
    pub send_clear_thinking: bool,
    pub omit_temperature_when_reasoning: bool,
    #[serde(default)]
    pub omit_stop_when_reasoning: bool,
    pub use_max_completion_tokens: bool,
    pub confidence: CapabilityConfidence,
}

impl ReasoningProfile {
    fn unsupported(key: ReasoningProfileKey) -> Self {
        Self {
            id: "unsupported-v1".to_string(),
            version: 1,
            key,
            mode_control: ThinkingModeControl::Unsupported,
            effort_field: ReasoningEffortField::None,
            effort_mapping: ReasoningEffortMapping::Exact,
            accepted_efforts: Vec::new(),
            default_effort: None,
            default_enabled: None,
            budget_field: ReasoningBudgetField::None,
            min_budget_tokens: None,
            max_budget_tokens: None,
            effort_budget_exclusive: false,
            preserve_reasoning_history: false,
            reasoning_history_encoding: ReasoningHistoryEncoding::ReasoningContent,
            replay_policy: ReasoningReplayPolicy::Unknown,
            send_preserve_thinking: false,
            send_clear_thinking: false,
            omit_temperature_when_reasoning: false,
            omit_stop_when_reasoning: false,
            use_max_completion_tokens: false,
            confidence: CapabilityConfidence::Unknown,
        }
    }

    pub(crate) fn requested_mode(
        &self,
        enabled: Option<bool>,
        effort: Option<&ReasoningEffort>,
        budget: Option<u32>,
    ) -> Option<bool> {
        if matches!(
            self.mode_control,
            ThinkingModeControl::AlwaysOn
                | ThinkingModeControl::AlwaysOnThinkingType
                | ThinkingModeControl::AlwaysOnEnableThinking
        ) {
            return Some(true);
        }
        if effort == Some(&ReasoningEffort::None) {
            return Some(false);
        }
        if matches!(
            self.effort_mapping,
            ReasoningEffortMapping::ArkSeed
                | ReasoningEffortMapping::ArkSeed22
                | ReasoningEffortMapping::ArkGlm52
                | ReasoningEffortMapping::ArkDeepSeekV4
        ) && effort == Some(&ReasoningEffort::Minimal)
        {
            return Some(false);
        }
        enabled
            .or_else(|| effort.map(|_| true))
            .or_else(|| budget.map(|_| true))
    }

    pub(crate) fn wire_effort(&self, effort: Option<&ReasoningEffort>) -> Option<String> {
        let effort = effort?;
        if matches!(
            effort,
            ReasoningEffort::Native(_) | ReasoningEffort::Manual { .. }
        ) {
            return None;
        }
        let normalized = match self.effort_mapping {
            ReasoningEffortMapping::Qwen38Chat => match effort {
                ReasoningEffort::Minimal | ReasoningEffort::Low => ReasoningEffort::Low,
                ReasoningEffort::Medium => ReasoningEffort::Medium,
                ReasoningEffort::High
                | ReasoningEffort::Max
                | ReasoningEffort::XHigh
                | ReasoningEffort::Ultra => ReasoningEffort::XHigh,
                // Only profiles that explicitly accept `none` may send it.
                // Omni uses this value to disable thinking; Max/Flash use
                // enable_thinking and do not accept it in this profile.
                ReasoningEffort::None => ReasoningEffort::None,
                ReasoningEffort::Native(_) | ReasoningEffort::Manual { .. } => return None,
            },
            ReasoningEffortMapping::Qwen4Max => match effort {
                ReasoningEffort::Native(_) | ReasoningEffort::Manual { .. } => return None,
                ReasoningEffort::None => ReasoningEffort::None,
                ReasoningEffort::Minimal | ReasoningEffort::Low => ReasoningEffort::Low,
                ReasoningEffort::Medium | ReasoningEffort::High => ReasoningEffort::High,
                ReasoningEffort::Max | ReasoningEffort::XHigh | ReasoningEffort::Ultra => {
                    ReasoningEffort::XHigh
                }
            },
            ReasoningEffortMapping::OpenAiCompatible | ReasoningEffortMapping::Exact => {
                effort.clone()
            }
            ReasoningEffortMapping::ArkSeed => match effort {
                ReasoningEffort::None | ReasoningEffort::Minimal => ReasoningEffort::Minimal,
                ReasoningEffort::Low => ReasoningEffort::Low,
                ReasoningEffort::Medium => ReasoningEffort::Medium,
                _ => ReasoningEffort::High,
            },
            ReasoningEffortMapping::ArkSeed22 | ReasoningEffortMapping::ArkGlm => match effort {
                ReasoningEffort::None | ReasoningEffort::Minimal | ReasoningEffort::Low => {
                    ReasoningEffort::Low
                }
                ReasoningEffort::Medium | ReasoningEffort::High => ReasoningEffort::High,
                _ => ReasoningEffort::Max,
            },
            ReasoningEffortMapping::DeepSeek | ReasoningEffortMapping::ArkDeepSeek => {
                effort.deepseek_level()
            }
            ReasoningEffortMapping::SiliconFlowDeepSeekFlash => match effort {
                ReasoningEffort::Low | ReasoningEffort::Medium => ReasoningEffort::High,
                ReasoningEffort::XHigh => ReasoningEffort::Max,
                _ => effort.clone(),
            },
            ReasoningEffortMapping::ArkGlm52 => match effort {
                ReasoningEffort::XHigh | ReasoningEffort::Max | ReasoningEffort::Ultra => {
                    ReasoningEffort::Max
                }
                _ => ReasoningEffort::High,
            },
            ReasoningEffortMapping::ArkDeepSeekV4 => match effort {
                ReasoningEffort::Low | ReasoningEffort::Medium => ReasoningEffort::Low,
                ReasoningEffort::Max | ReasoningEffort::Ultra => ReasoningEffort::Max,
                _ => ReasoningEffort::High,
            },
        };
        self.accepted_efforts
            .contains(&normalized)
            .then(|| normalized.to_string())
    }

    pub(crate) fn wire_budget(&self, budget: Option<u32>, has_wire_effort: bool) -> Option<u32> {
        if self.budget_field == ReasoningBudgetField::None
            || (self.effort_budget_exclusive && has_wire_effort)
        {
            return None;
        }
        budget.map(|value| {
            let with_min = self.min_budget_tokens.map_or(value, |min| value.max(min));
            self.max_budget_tokens
                .map_or(with_min, |max| with_min.min(max))
        })
    }

    pub(crate) fn should_replay_reasoning(&self, requested_mode: Option<bool>) -> bool {
        self.preserve_reasoning_history && requested_mode != Some(false)
    }
}

fn profile(
    key: ReasoningProfileKey,
    id: &str,
    mode_control: ThinkingModeControl,
    effort_field: ReasoningEffortField,
    effort_mapping: ReasoningEffortMapping,
    effort_policy: (&[ReasoningEffort], Option<ReasoningEffort>),
    budget_field: ReasoningBudgetField,
) -> ReasoningProfile {
    let (accepted_efforts, default_effort) = effort_policy;
    ReasoningProfile {
        id: id.to_string(),
        version: 1,
        key,
        mode_control,
        effort_field,
        effort_mapping,
        accepted_efforts: accepted_efforts.to_vec(),
        default_effort,
        default_enabled: None,
        budget_field,
        min_budget_tokens: None,
        max_budget_tokens: None,
        effort_budget_exclusive: false,
        preserve_reasoning_history: false,
        reasoning_history_encoding: ReasoningHistoryEncoding::ReasoningContent,
        replay_policy: ReasoningReplayPolicy::NotRequired,
        send_preserve_thinking: false,
        send_clear_thinking: false,
        omit_temperature_when_reasoning: false,
        omit_stop_when_reasoning: false,
        use_max_completion_tokens: false,
        confidence: CapabilityConfidence::Verified,
    }
}

fn catalog_reasoning_effort_policy(
    provider: ProviderType,
    model: &str,
) -> Option<(Vec<ReasoningEffort>, Option<ReasoningEffort>, bool)> {
    let reasoning = model_capabilities_from_catalog(provider, model)?.reasoning?;
    Some(reasoning_effort_policy(&reasoning))
}

fn reasoning_effort_policy(
    reasoning: &ReasoningCapability,
) -> (Vec<ReasoningEffort>, Option<ReasoningEffort>, bool) {
    let accepted = reasoning
        .effort_levels
        .iter()
        .filter_map(|effort| ReasoningEffort::from_wire(effort))
        .collect::<Vec<_>>();
    let default = reasoning
        .default_effort
        .as_deref()
        .and_then(ReasoningEffort::from_wire);
    let mandatory = reasoning.mode.as_deref() == Some("always");
    (accepted, default, mandatory)
}

const GATEWAY_EFFORTS: &[ReasoningEffort] = &[
    ReasoningEffort::None,
    ReasoningEffort::Minimal,
    ReasoningEffort::Low,
    ReasoningEffort::Medium,
    ReasoningEffort::High,
    ReasoningEffort::Max,
    ReasoningEffort::XHigh,
];

/// A reviewed Chat Completions tool route need not expose thinking controls.
/// Unknown models and private endpoints keep their existing replay policy.
fn chat_tool_profile(key: ReasoningProfileKey, id: &str) -> ReasoningProfile {
    profile(
        key,
        id,
        ThinkingModeControl::ProviderDefault,
        ReasoningEffortField::None,
        ReasoningEffortMapping::Exact,
        (&[], None),
        ReasoningBudgetField::None,
    )
}

fn catalog_tool_model(
    provider: &str,
    base_url: Option<&str>,
    model: &str,
) -> Option<&'static ProviderModelPreset> {
    find_provider_preset(provider, base_url)?
        .models
        .iter()
        .find(|entry| {
            entry.status != Some(ModelLifecycleStatus::Removed)
                && entry.supports_tools == Some(true)
                && std::iter::once(&entry.id)
                    .chain(&entry.aliases)
                    .any(|id| id.eq_ignore_ascii_case(model))
        })
}

fn hosted_catalog_profile(
    key: &ReasoningProfileKey,
    base_url: Option<&str>,
    model: &str,
) -> Option<ReasoningProfile> {
    let id = match key.endpoint_id.as_str() {
        "baseten" => "baseten-catalog-chat-v1",
        "verda" => "verda-catalog-chat-v1",
        "friendli" => "friendli-catalog-chat-v1",
        "qiniu-ai" => "qiniu-catalog-chat-v1",
        "zenmux" => "zenmux-catalog-chat-v1",
        "tencent-tokenhub-cn"
        | "tencent-tokenhub-cn-sg"
        | "tencent-tokenhub-intl"
        | "tencent-token-plan-cn"
        | "tencent-token-plan-intl" => "tencent-catalog-chat-v1",
        "ark-coding-plan" | "ark-agent-plan" => "ark-plan-catalog-chat-v1",
        _ => return None,
    };
    let preset = catalog_tool_model("open_ai", base_url, model)?;
    let mut value = chat_tool_profile(key.clone(), id);
    if let Some(reasoning) = preset
        .capabilities
        .as_ref()
        .and_then(|caps| caps.reasoning.as_ref())
    {
        let (efforts, default, mandatory) = reasoning_effort_policy(reasoning);
        value.effort_field = ReasoningEffortField::TopLevel;
        value.accepted_efforts = efforts;
        value.default_effort = default;
        value.default_enabled = reasoning.default_enabled;
        if mandatory {
            value.mode_control = ThinkingModeControl::AlwaysOn;
        }
    }
    value.preserve_reasoning_history = match key.endpoint_id.as_str() {
        "baseten" => model == "reflection/beam-1.0",
        "friendli" => preset
            .capabilities
            .as_ref()
            .is_some_and(|caps| caps.reasoning.is_some()),
        _ => true,
    };
    match (key.endpoint_id.as_str(), model) {
        ("zenmux", _) => {
            let parameters = preset.supported_parameters.as_deref()?;
            let supports = |name| parameters.iter().any(|p| p == name);
            value.use_max_completion_tokens = supports("max_completion_tokens");
            value.omit_temperature_when_reasoning = !supports("temperature");
            value.omit_stop_when_reasoning = !supports("stop");
            if !supports("reasoning_effort") {
                if supports("reasoning") {
                    value.id = "zenmux-nested-chat-v1".into();
                    value.effort_field = ReasoningEffortField::NestedReasoning;
                } else {
                    value.effort_field = ReasoningEffortField::None;
                }
            }
        }
        ("baseten", "reflection/beam-1.0") => {
            value.replay_policy = ReasoningReplayPolicy::RequiredAlways
        }
        ("baseten", "zai-org/glm-5.2") => {
            value.mode_control = ThinkingModeControl::ChatTemplateEnableThinking
        }
        ("verda", "kimi-k3-1-pro") => {
            value.replay_policy = ReasoningReplayPolicy::RequiredOnToolCall
        }
        (
            "ark-coding-plan" | "ark-agent-plan",
            "doubao-seed-evolving" | "doubao-seed-2.1-pro" | "doubao-seed-2.1-lite",
        ) => {
            value.reasoning_history_encoding = ReasoningHistoryEncoding::ArkEncryptedContent;
        }
        _ => {}
    }
    Some(value)
}

fn is_alibaba_model_studio_payg_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    provider == ProviderType::AlibabaModelStudio
        && find_provider_preset("alibaba_model_studio", base_url)
            .is_some_and(|preset| preset.id == "alibaba-model-studio")
}

pub fn resolve_reasoning_profile(
    provider: ProviderType,
    base_url: Option<&str>,
    api_style: ReasoningApiStyle,
    model: &str,
) -> ReasoningProfile {
    let key = ReasoningProfileKey {
        provider_id: provider_id(provider).to_string(),
        endpoint_id: endpoint_id(provider, base_url),
        api_style,
        model_id: model.to_string(),
    };
    if provider == ProviderType::GithubCopilotApi
        && super::provider_boundary::is_copilot_endpoint(base_url)
    {
        let mut value = ReasoningProfile::unsupported(key);
        value.id = "github-copilot-api-v1".into();
        value.mode_control = ThinkingModeControl::ProviderDefault;
        value.preserve_reasoning_history = true;
        value.replay_policy = ReasoningReplayPolicy::NotRequired;
        value.reasoning_history_encoding = ReasoningHistoryEncoding::CopilotReasoning;
        value.confidence = CapabilityConfidence::Verified;
        // Live discovery validates exact controls before the codec is invoked.
        return value;
    }
    if api_style == ReasoningApiStyle::OpenAiResponses {
        if is_xai_public_endpoint(provider, base_url)
            && super::openai::is_xai_multi_agent_model(model)
        {
            return profile(
                key,
                "xai-grok-multi-agent-v1",
                ThinkingModeControl::AlwaysOn,
                ReasoningEffortField::NestedReasoning,
                ReasoningEffortMapping::Exact,
                (
                    &[
                        ReasoningEffort::Low,
                        ReasoningEffort::Medium,
                        ReasoningEffort::High,
                        ReasoningEffort::XHigh,
                    ],
                    Some(ReasoningEffort::Low),
                ),
                ReasoningBudgetField::None,
            );
        }
        let mut value = ReasoningProfile::unsupported(key);
        let trusted_codec = match provider {
            ProviderType::DeepSeek => is_deepseek_public_endpoint(provider, base_url),
            ProviderType::OpenAi => is_openai_public_endpoint(provider, base_url),
            ProviderType::OpenRouter => is_openrouter_public_endpoint(provider, base_url),
            _ => false,
        };
        if !trusted_codec {
            return value;
        }
        value.id = match provider {
            ProviderType::DeepSeek => "deepseek-responses-replay-v1",
            ProviderType::OpenRouter => "openrouter-responses-replay-v1",
            _ => "openai-responses-replay-v1",
        }
        .to_string();
        value.preserve_reasoning_history = true;
        value.replay_policy = if provider == ProviderType::OpenRouter {
            // The normalized gateway also serves non-reasoning models. Any
            // returned native replay payload is still validated atomically;
            // a plain, complete tool call needs no fabricated thought item.
            ReasoningReplayPolicy::NotRequired
        } else {
            ReasoningReplayPolicy::OpaqueSignature
        };
        if provider == ProviderType::OpenAi
            && (super::openai::openai_pro_preset(model).is_some()
                || super::openai::gpt6_reasoning_required(model) == Some(true))
        {
            value.mode_control = ThinkingModeControl::AlwaysOn;
        }
        value.confidence = CapabilityConfidence::Verified;
        return value;
    }
    if api_style == ReasoningApiStyle::BedrockConverse {
        let mut value = ReasoningProfile::unsupported(key);
        if !super::provider_boundary::is_bedrock_endpoint(provider, base_url) {
            return value;
        }
        value.id = "bedrock-converse-v1".into();
        value.mode_control = ThinkingModeControl::ProviderDefault;
        value.preserve_reasoning_history = true;
        value.replay_policy = ReasoningReplayPolicy::NotRequired;
        value.confidence = CapabilityConfidence::Verified;
        return value;
    }
    if api_style == ReasoningApiStyle::AnthropicMessages {
        let mut value = ReasoningProfile::unsupported(key);
        let is_deepseek_compat = is_deepseek_anthropic_endpoint(provider, base_url);
        if !is_anthropic_public_endpoint(provider, base_url)
            && !is_deepseek_compat
            && !super::provider_boundary::is_vertex_endpoint(provider, base_url, "anthropic")
        {
            return value;
        }
        value.id = if is_deepseek_compat {
            "deepseek-anthropic-signed-thinking-v1"
        } else {
            "anthropic-signed-thinking-v1"
        }
        .to_string();
        value.mode_control = ThinkingModeControl::ThinkingType;
        value.preserve_reasoning_history = true;
        value.replay_policy = ReasoningReplayPolicy::OpaqueSignature;
        value.confidence = CapabilityConfidence::Verified;
        return value;
    }
    if api_style == ReasoningApiStyle::GeminiGenerateContent {
        let mut value = ReasoningProfile::unsupported(key);
        if !is_google_public_endpoint(provider, base_url)
            && !super::provider_boundary::is_vertex_endpoint(provider, base_url, "google")
        {
            return value;
        }
        value.id = "gemini-thought-signature-v1".to_string();
        value.mode_control = ThinkingModeControl::ProviderDefault;
        value.preserve_reasoning_history = true;
        value.replay_policy = ReasoningReplayPolicy::OpaqueSignature;
        value.confidence = CapabilityConfidence::Verified;
        return value;
    }
    if api_style != ReasoningApiStyle::OpenAiChatCompletions {
        return ReasoningProfile::unsupported(key);
    }
    if provider == ProviderType::Strata {
        // /health identifies the model's distinct choices in the picker. All
        // templates accept the same Chat Completions parameter, also for aliases.
        return profile(
            key,
            "strata-chat-v1",
            ThinkingModeControl::ProviderDefault,
            ReasoningEffortField::TopLevel,
            ReasoningEffortMapping::Exact,
            (
                &[
                    ReasoningEffort::None,
                    ReasoningEffort::Minimal,
                    ReasoningEffort::Low,
                    ReasoningEffort::Medium,
                    ReasoningEffort::High,
                    ReasoningEffort::XHigh,
                    ReasoningEffort::Max,
                ],
                None,
            ),
            ReasoningBudgetField::ThinkingBudget,
        );
    }

    let model = model.trim().to_ascii_lowercase();
    if provider == ProviderType::Baichuan
        && key.endpoint_id == "baichuan-public"
        && model == "baichuan4-turbo"
    {
        return chat_tool_profile(key, "baichuan-chat-tools-v1");
    }
    if is_doubao_public_endpoint(provider, base_url) && model == "doubao-seed-character-251128" {
        return chat_tool_profile(key, "ark-character-chat-v1");
    }
    if matches!(provider, ProviderType::OpenAi | ProviderType::Custom) {
        let hosted = match (key.endpoint_id.as_str(), model.as_str()) {
            ("qiniu-ai", "z-ai/glm-5.4") => Some("qiniu-glm54-chat-v1"),
            ("qiniu-ai", "deepseek/deepseek-v4.1-flash-1214") => Some("qiniu-flash-chat-v1"),
            ("zenmux", "minimax/minimax-m4-highspeed") => Some("zenmux-m4-highspeed-chat-v1"),
            ("baseten", "zai-org/glm-5.4") => Some("baseten-glm54-chat-v1"),
            ("verda", "glm-5-4") => Some("verda-glm54-chat-v1"),
            ("friendli", "zai-org/glm-5.4") => Some("friendli-glm54-chat-v1"),
            ("zenmux", "z-ai/glm-5.4") => Some("zenmux-glm54-chat-v1"),
            (
                "tencent-tokenhub-cn"
                | "tencent-tokenhub-cn-sg"
                | "tencent-tokenhub-intl"
                | "tencent-token-plan-cn"
                | "tencent-token-plan-intl",
                "glm-5.4",
            ) => Some("tencent-glm54-chat-v1"),
            ("ark-coding-plan" | "ark-agent-plan", "glm-5.4") => Some("ark-plan-glm54-chat-v1"),
            _ => None,
        };
        if let Some(id) = hosted {
            // Each endpoint retains its own route identity, including subscription plans.
            // Ordinary Chat tools remain usable without guessed provider-specific fields.
            let mut value = chat_tool_profile(key, id);
            match id {
                // The gateways expose different controls from the native APIs.
                "qiniu-flash-chat-v1" => {
                    value.mode_control = ThinkingModeControl::ThinkingType;
                    value.default_enabled = Some(true);
                    value.preserve_reasoning_history = true;
                    value.omit_temperature_when_reasoning = true;
                }
                "zenmux-m4-highspeed-chat-v1" => {
                    value.mode_control = ThinkingModeControl::AlwaysOn;
                    value.preserve_reasoning_history = true;
                    value.use_max_completion_tokens = true;
                }
                "baseten-glm54-chat-v1" => {
                    value.mode_control = ThinkingModeControl::AlwaysOn;
                    value.effort_field = ReasoningEffortField::TopLevel;
                    value.accepted_efforts = vec![
                        ReasoningEffort::Low,
                        ReasoningEffort::High,
                        ReasoningEffort::Max,
                    ];
                    value.default_effort = Some(ReasoningEffort::High);
                }
                "verda-glm54-chat-v1" => {
                    value.mode_control = ThinkingModeControl::AlwaysOn;
                    value.preserve_reasoning_history = true;
                    value.replay_policy = ReasoningReplayPolicy::RequiredOnToolCall;
                }
                "friendli-glm54-chat-v1" => {
                    value.budget_field = ReasoningBudgetField::ReasoningBudget;
                    value.max_budget_tokens = Some(1_048_576);
                    value.preserve_reasoning_history = true;
                }
                "tencent-glm54-chat-v1" | "zenmux-glm54-chat-v1" => {
                    value.preserve_reasoning_history = true
                }
                _ => {}
            }
            return value;
        }
        if let Some(value) = hosted_catalog_profile(&key, base_url, &model) {
            return value;
        }
    }
    if matches!(provider, ProviderType::OpenAi | ProviderType::Custom)
        && key.endpoint_id == "vercel-ai-gateway"
    {
        let preset = find_endpoint_model_preset("open_ai", base_url, &model);
        let reasoning = preset.and_then(|entry| entry.capabilities.as_ref()?.reasoning.as_ref());
        if preset.is_some_and(|entry| {
            entry.status == Some(ModelLifecycleStatus::Removed) || reasoning.is_none()
        }) {
            return ReasoningProfile::unsupported(key);
        }
        let (levels, default, mandatory) = reasoning
            .map(reasoning_effort_policy)
            .unwrap_or_else(|| (GATEWAY_EFFORTS.to_vec(), None, false));
        // Saved Vercel tool turns also use this wire profile ID.
        let mut value = profile(
            key,
            "vercel-glm54-reasoning-v1",
            if mandatory {
                ThinkingModeControl::AlwaysOn
            } else {
                ThinkingModeControl::ProviderDefault
            },
            ReasoningEffortField::NestedReasoning,
            ReasoningEffortMapping::Exact,
            (&levels, default),
            ReasoningBudgetField::None,
        );
        value.default_enabled = reasoning.and_then(|caps| caps.default_enabled);
        if let Some(parameters) = preset.and_then(|entry| entry.supported_parameters.as_ref()) {
            value.omit_temperature_when_reasoning = !parameters.iter().any(|p| p == "temperature");
        }
        // Account-discovered models use the controls selected from the gateway's listing.
        if reasoning.is_none() {
            value.budget_field = ReasoningBudgetField::NestedReasoning;
            value.effort_budget_exclusive = true;
            value.confidence = CapabilityConfidence::CuratedCompatibility;
            value.replay_policy = ReasoningReplayPolicy::Unknown;
        } else if model == "moonshotai/kimi-k3.2-flash" {
            value.replay_policy = ReasoningReplayPolicy::RequiredOnToolCall;
        }
        value.preserve_reasoning_history = true;
        return value;
    }
    if (provider == ProviderType::OpenAi && is_openai_public_endpoint(provider, base_url))
        || (provider == ProviderType::AzureOpenAi && is_azure_openai_endpoint(provider, base_url))
    {
        let always_on_profile = match model.as_str() {
            "gpt-6.3-astra" if provider == ProviderType::OpenAi => Some("openai-gpt63-v1"),
            "gpt-6.2-astra" | "gpt-6.2-sol" if provider == ProviderType::OpenAi => {
                Some("openai-gpt62-v1")
            }
            "gpt-6.1-sol" => Some("openai-gpt61-sol-v1"),
            "gpt-6-astra" => Some("openai-gpt-6-astra-v1"),
            _ => None,
        };
        if let Some(profile_id) = always_on_profile {
            let mut value = profile(
                key,
                profile_id,
                ThinkingModeControl::AlwaysOn,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (
                    &[
                        ReasoningEffort::Low,
                        ReasoningEffort::Medium,
                        ReasoningEffort::High,
                        ReasoningEffort::XHigh,
                        ReasoningEffort::Max,
                    ],
                    Some(ReasoningEffort::Medium),
                ),
                ReasoningBudgetField::None,
            );
            value.omit_temperature_when_reasoning = true;
            value.use_max_completion_tokens = true;
            return value;
        }
        let mut value = profile(
            key,
            "openai-reasoning-v1",
            ThinkingModeControl::ProviderDefault,
            ReasoningEffortField::TopLevel,
            ReasoningEffortMapping::OpenAiCompatible,
            (
                &[
                    ReasoningEffort::None,
                    ReasoningEffort::Minimal,
                    ReasoningEffort::Low,
                    ReasoningEffort::Medium,
                    ReasoningEffort::High,
                    ReasoningEffort::Max,
                    ReasoningEffort::XHigh,
                ],
                None,
            ),
            ReasoningBudgetField::None,
        );
        value.omit_temperature_when_reasoning = true;
        value.use_max_completion_tokens = true;
        if provider == ProviderType::OpenAi && super::openai::openai_pro_preset(&model).is_some() {
            value.mode_control = ThinkingModeControl::AlwaysOn;
        }
        return value;
    }

    if is_xai_public_endpoint(provider, base_url) {
        let model = super::openai::xai_model_id(&model).unwrap_or(&model);
        return match model {
            "grok-4.6" | "grok-4.7" => {
                let mut value = profile(
                    key,
                    if model == "grok-4.7" {
                        "xai-grok-4.7-reasoning-v1"
                    } else {
                        "xai-grok-4.6-reasoning-v1"
                    },
                    ThinkingModeControl::AlwaysOn,
                    ReasoningEffortField::TopLevel,
                    ReasoningEffortMapping::Exact,
                    (
                        &[
                            ReasoningEffort::Low,
                            ReasoningEffort::Medium,
                            ReasoningEffort::High,
                            ReasoningEffort::XHigh,
                        ],
                        Some(ReasoningEffort::High),
                    ),
                    ReasoningBudgetField::None,
                );
                value.omit_stop_when_reasoning = true;
                value
            }
            "grok-4.5" => {
                let mut value = profile(
                    key,
                    "xai-grok-4.5-reasoning-v1",
                    ThinkingModeControl::AlwaysOn,
                    ReasoningEffortField::TopLevel,
                    ReasoningEffortMapping::Exact,
                    (
                        &[
                            ReasoningEffort::Low,
                            ReasoningEffort::Medium,
                            ReasoningEffort::High,
                        ],
                        Some(ReasoningEffort::High),
                    ),
                    ReasoningBudgetField::None,
                );
                value.omit_stop_when_reasoning = true;
                value
            }
            "grok-4.3" => profile(
                key,
                "xai-grok-4.3-reasoning-v1",
                ThinkingModeControl::ProviderDefault,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (
                    &[
                        ReasoningEffort::None,
                        ReasoningEffort::Low,
                        ReasoningEffort::Medium,
                        ReasoningEffort::High,
                    ],
                    Some(ReasoningEffort::Medium),
                ),
                ReasoningBudgetField::None,
            ),
            "grok-build-0.1" | "grok-4.20-0309-reasoning" => profile(
                key,
                "xai-native-reasoning-v1",
                ThinkingModeControl::AlwaysOn,
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::None,
            ),
            // The direct multi-agent model is Responses-only. This Chat
            // Completions adapter must not translate its nested control.
            _ => ReasoningProfile::unsupported(key),
        };
    }

    if is_mimo_public_endpoint(provider, base_url)
        && matches!(
            model.as_str(),
            "mimo-v2.6-pro" | "mimo-v2.6-flash" | "mimo-v2.6-pro-ultraspeed"
        )
    {
        let mut value = profile(
            key,
            "mimo-v2.6-thinking-v1",
            ThinkingModeControl::ThinkingType,
            ReasoningEffortField::None,
            ReasoningEffortMapping::Exact,
            (&[], None),
            ReasoningBudgetField::None,
        );
        value.preserve_reasoning_history = true;
        value.replay_policy = ReasoningReplayPolicy::RequiredOnToolCall;
        value.omit_temperature_when_reasoning = true;
        return value;
    }

    if is_minimax_public_endpoint(provider, base_url)
        && (model.starts_with("minimax-m") || model == "deepseek-flash")
    {
        let m4 = super::provider_boundary::is_minimax_m4_model(&model);
        if key.endpoint_id == "minimax-us" && !m4 {
            return ReasoningProfile::unsupported(key);
        }
        if m4
            || matches!(
                model.as_str(),
                "deepseek-flash" | "minimax-m3.1-flash" | "minimax-m3.1-flash-preview"
            )
        {
            let mut value = profile(
                key,
                "minimax-m31-reasoning-v1",
                ThinkingModeControl::AlwaysOn,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (
                    &[
                        ReasoningEffort::Low,
                        ReasoningEffort::Medium,
                        ReasoningEffort::High,
                        ReasoningEffort::XHigh,
                        ReasoningEffort::Max,
                    ],
                    Some(ReasoningEffort::Max),
                ),
                ReasoningBudgetField::None,
            );
            value.preserve_reasoning_history = true;
            value.replay_policy = ReasoningReplayPolicy::RequiredOnToolCall;
            value.use_max_completion_tokens = true;
            // MiniMax fixes temperature at one. Its hosted DeepSeek route
            // accepts a user temperature only with thinking explicitly off.
            value.omit_temperature_when_reasoning = true;
            if model == "deepseek-flash" {
                value.mode_control = ThinkingModeControl::ThinkingType;
                value.default_enabled = Some(true);
                value.default_effort = Some(ReasoningEffort::High);
            }
            // The API requires the separate reasoning_content field on tool turns.
            return value;
        }
        let mut value = profile(
            key,
            "minimax-native-reasoning-v1",
            if model == "minimax-m3" {
                ThinkingModeControl::AdaptiveThinking
            } else {
                ThinkingModeControl::AlwaysOn
            },
            ReasoningEffortField::None,
            ReasoningEffortMapping::Exact,
            (&[], None),
            ReasoningBudgetField::None,
        );
        value.preserve_reasoning_history = true;
        value.reasoning_history_encoding = ReasoningHistoryEncoding::ThinkTags;
        return value;
    }

    if is_doubao_public_endpoint(provider, base_url)
        && matches!(
            model.as_str(),
            "doubao-seed-2-2-turbo-261215"
                | "coze-2-2-turbo-261215"
                | "doubao-seed-2-1-pro-260915"
                | "doubao-seed-2-1-pro-260628"
                | "doubao-seed-2-1-lite-260915"
                | "doubao-seed-2-1-turbo-260628"
                | "doubao-seed-evolving"
        )
    {
        let mut value = profile(
            key,
            "doubao-seed21-thinking-v1",
            ThinkingModeControl::ThinkingType,
            ReasoningEffortField::TopLevel,
            ReasoningEffortMapping::ArkSeed,
            (
                &[
                    ReasoningEffort::Minimal,
                    ReasoningEffort::Low,
                    ReasoningEffort::Medium,
                    ReasoningEffort::High,
                ],
                Some(ReasoningEffort::High),
            ),
            ReasoningBudgetField::None,
        );
        value.preserve_reasoning_history = true;
        value.reasoning_history_encoding = ReasoningHistoryEncoding::ArkEncryptedContent;
        value.default_enabled = (model == "doubao-seed-2-1-turbo-260628").then_some(true);
        if matches!(
            model.as_str(),
            "doubao-seed-2-2-turbo-261215" | "coze-2-2-turbo-261215"
        ) {
            value.id = "ark-turbo22-thinking-v1".into();
            value.effort_mapping = ReasoningEffortMapping::ArkSeed22;
            value.accepted_efforts = vec![
                ReasoningEffort::Low,
                ReasoningEffort::High,
                ReasoningEffort::Max,
            ];
            value.default_enabled = Some(true);
            value.use_max_completion_tokens = true;
        } else if model == "doubao-seed-evolving" {
            if let Some((levels, default, _)) = catalog_reasoning_effort_policy(provider, &model) {
                value.effort_mapping = ReasoningEffortMapping::Exact;
                value.accepted_efforts = levels;
                value.default_effort = default;
            }
            value.default_enabled = Some(true);
        }
        return value;
    }

    if is_doubao_public_endpoint(provider, base_url)
        && matches!(
            model.as_str(),
            "doubao-seed-2-0-mini-260428" | "doubao-seed-character-260628"
        )
    {
        let mut value = profile(
            key,
            "ark-seed-mini-character-v1",
            ThinkingModeControl::ThinkingType,
            ReasoningEffortField::TopLevel,
            ReasoningEffortMapping::ArkSeed,
            (
                &[
                    ReasoningEffort::Minimal,
                    ReasoningEffort::Low,
                    ReasoningEffort::Medium,
                    ReasoningEffort::High,
                ],
                Some(ReasoningEffort::Medium),
            ),
            ReasoningBudgetField::None,
        );
        value.default_enabled = Some(true);
        value.preserve_reasoning_history = true;
        return value;
    }

    if is_doubao_public_endpoint(provider, base_url)
        && matches!(
            model.as_str(),
            "glm-5-4-261123"
                | "glm-5-3-flash-260828"
                | "kimi-k3-1-pro-261024"
                | "deepseek-v4-1-flash-260910"
                | "deepseek-v4-1-flash-261017"
                | "deepseek-v4-1-flash-economy-261017"
                | "deepseek-v4-1-flash-261214"
                | "deepseek-v4-1-flash-economy-261214"
                | "glm-5-2-260617"
                | "deepseek-v4-pro-ga-260813"
                | "deepseek-v4-flash-ga-260731"
        )
    {
        let glm = matches!(model.as_str(), "glm-5-4-261123" | "glm-5-3-flash-260828");
        let kimi = model == "kimi-k3-1-pro-261024";
        let mandatory = glm || kimi;
        let glm52 = model == "glm-5-2-260617";
        let deepseek4 = matches!(
            model.as_str(),
            "deepseek-v4-pro-ga-260813" | "deepseek-v4-flash-ga-260731"
        );
        let mut value = profile(
            key,
            if kimi {
                "ark-kimi-k31-pro-v1"
            } else if glm52 {
                "ark-glm52-v1"
            } else if deepseek4 {
                "ark-deepseek-v4-v1"
            } else if model == "glm-5-4-261123" {
                "ark-glm54-v1"
            } else if glm {
                "ark-glm53-flash-v1"
            } else {
                "ark-deepseek-v41-flash-v1"
            },
            if mandatory {
                ThinkingModeControl::AlwaysOnThinkingType
            } else {
                ThinkingModeControl::ThinkingType
            },
            ReasoningEffortField::TopLevel,
            if glm52 {
                ReasoningEffortMapping::ArkGlm52
            } else if deepseek4 {
                ReasoningEffortMapping::ArkDeepSeekV4
            } else if mandatory {
                // Ark documents the same low/high/max alias mapping for K3.1
                // and GLM 5.3 Flash / 5.4.
                ReasoningEffortMapping::ArkGlm
            } else {
                ReasoningEffortMapping::ArkDeepSeek
            },
            (
                if glm52 {
                    &[ReasoningEffort::High, ReasoningEffort::Max]
                } else {
                    &[
                        ReasoningEffort::Low,
                        ReasoningEffort::High,
                        ReasoningEffort::Max,
                    ]
                },
                Some(if mandatory {
                    ReasoningEffort::Max
                } else {
                    ReasoningEffort::High
                }),
            ),
            ReasoningBudgetField::None,
        );
        value.default_enabled = Some(true);
        value.preserve_reasoning_history = true;
        value.omit_stop_when_reasoning = glm;
        value.use_max_completion_tokens = model.starts_with("deepseek-v4-1-flash-");
        // These hosted models replay reasoning_content, not Seed ciphertext
        // and not the direct vendor's clear_thinking/preserve_thinking fields.
        return value;
    }

    if is_mistral_public_endpoint(provider, base_url) {
        let canonical = catalog_tool_model("open_ai", base_url, &model)
            .map_or(model.as_str(), |preset| preset.id.as_str());
        let mut value = match canonical {
            "mistral-large-4" => profile(
                key,
                "mistral-large4-reasoning-v1",
                ThinkingModeControl::AlwaysOn,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (
                    &[
                        ReasoningEffort::Low,
                        ReasoningEffort::Medium,
                        ReasoningEffort::High,
                    ],
                    None,
                ),
                ReasoningBudgetField::None,
            ),
            "mistral-5-nano" | "mistral-5-flash" => profile(
                key,
                "mistral-5-reasoning-v1",
                ThinkingModeControl::AlwaysOn,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (
                    &[
                        ReasoningEffort::Low,
                        ReasoningEffort::High,
                        ReasoningEffort::Max,
                    ],
                    None,
                ),
                ReasoningBudgetField::None,
            ),
            "zai-glm-5-3" | "zai-glm-5-3-flash" => profile(
                key,
                "mistral-hosted-glm53-v1",
                ThinkingModeControl::AlwaysOn,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (
                    &[
                        ReasoningEffort::Low,
                        ReasoningEffort::High,
                        ReasoningEffort::Max,
                    ],
                    None,
                ),
                ReasoningBudgetField::None,
            ),
            "zai-glm-5-2" => profile(
                key,
                "mistral-hosted-glm-v1",
                ThinkingModeControl::ProviderDefault,
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::None,
            ),
            "mistral-medium-3-5" | "mistral-small-2603" => profile(
                key,
                "mistral-adjustable-reasoning-v1",
                ThinkingModeControl::ProviderDefault,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (
                    &[ReasoningEffort::None, ReasoningEffort::High],
                    Some(ReasoningEffort::High),
                ),
                ReasoningBudgetField::None,
            ),
            // Mistral advertises reasoning output on GLM 5.4, but only
            // documents explicit GLM effort controls for the 5.3 routes.
            "magistral-medium-2509"
            | "deepseek-v4-1-flash-1017"
            | "deepseek-v4-1-flash-1214"
            | "zai-glm-5-4" => profile(
                key,
                "mistral-native-reasoning-v1",
                ThinkingModeControl::AlwaysOn,
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::None,
            ),
            "mistral-large-2512" | "ministral-14b-2512" | "ministral-8b-2512"
            | "ministral-3b-2512" | "codestral-2508" | "voxtral-small-2507" => {
                return chat_tool_profile(key, "mistral-chat-tools-v1");
            }
            _ => return ReasoningProfile::unsupported(key),
        };
        value.preserve_reasoning_history = true;
        value.reasoning_history_encoding = ReasoningHistoryEncoding::MistralContentChunks;
        return value;
    }

    if is_meta_model_api_model(provider, base_url, &model) {
        let Some((accepted_efforts, default_effort, mandatory)) =
            catalog_reasoning_effort_policy(provider, &model)
        else {
            return ReasoningProfile::unsupported(key);
        };
        let mut value = profile(
            key,
            "meta-muse-reasoning-v1",
            if mandatory {
                ThinkingModeControl::AlwaysOn
            } else {
                ThinkingModeControl::ProviderDefault
            },
            ReasoningEffortField::TopLevel,
            ReasoningEffortMapping::Exact,
            (&accepted_efforts, default_effort),
            ReasoningBudgetField::None,
        );
        // Meta documents `stop` as unsupported while Muse Spark reasons.
        value.omit_stop_when_reasoning = true;
        return value;
    }

    if provider == ProviderType::OpenRouter && is_openrouter_public_endpoint(provider, base_url) {
        let catalog_model = find_provider_preset("openrouter", base_url).and_then(|preset| {
            preset
                .models
                .iter()
                .find(|entry| entry.id.eq_ignore_ascii_case(&model))
        });
        let wire_parameters = catalog_model.and_then(|entry| entry.supported_parameters.as_ref());
        if wire_parameters
            .is_some_and(|parameters| !parameters.iter().any(|value| value == "reasoning"))
        {
            // A known gateway route can return normalized opaque reasoning
            // even without a request-side thinking control (notably Jev's
            // dynamic router). Keep that replay contract separate from the
            // unsupported/unknown-provider policy that refuses tool dispatch.
            let mut value = profile(
                key,
                "openrouter-retained-history-v1",
                ThinkingModeControl::AlwaysOn,
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::None,
            );
            value.preserve_reasoning_history = true;
            value.confidence = CapabilityConfidence::CuratedCompatibility;
            return value;
        }
        let (catalog_efforts, catalog_default, mandatory) =
            catalog_reasoning_effort_policy(provider, &model)
                .unwrap_or_else(|| (Vec::new(), None, false));
        let accepted_efforts = if catalog_efforts.is_empty() && wire_parameters.is_none() {
            GATEWAY_EFFORTS
        } else {
            catalog_efforts.as_slice()
        };
        // Preserve Nexa's established headless default independently of the
        // gateway's advertised default. Explicit effort choices still win.
        let runtime_default =
            if model == "moonshotai/kimi-k3" && accepted_efforts.contains(&ReasoningEffort::Low) {
                Some(ReasoningEffort::Low)
            } else {
                catalog_default
            };
        let mut value = profile(
            key,
            "openrouter-normalized-reasoning-v1",
            if mandatory {
                ThinkingModeControl::AlwaysOn
            } else {
                ThinkingModeControl::ProviderDefault
            },
            ReasoningEffortField::NestedReasoning,
            ReasoningEffortMapping::OpenAiCompatible,
            (accepted_efforts, runtime_default),
            ReasoningBudgetField::NestedReasoning,
        );
        value.effort_budget_exclusive = true;
        value.confidence = CapabilityConfidence::CuratedCompatibility;
        // Live-discovered models can return the same normalized signed details
        // as bundled models, including when the gateway omits control metadata.
        value.preserve_reasoning_history = true;
        value.default_enabled = catalog_model
            .and_then(|entry| entry.capabilities.as_ref())
            .and_then(|caps| caps.reasoning.as_ref())
            .and_then(|reasoning| reasoning.default_enabled);
        if let Some(parameters) = wire_parameters {
            value.omit_temperature_when_reasoning = !parameters.iter().any(|p| p == "temperature");
            value.omit_stop_when_reasoning = !parameters.iter().any(|p| p == "stop");
            if !parameters.iter().any(|value| value == "reasoning_effort") {
                value.effort_field = ReasoningEffortField::None;
            }
            let supports_budget = catalog_model
                .and_then(|entry| entry.capabilities.as_ref())
                .and_then(|caps| caps.reasoning.as_ref())
                .and_then(|reasoning| reasoning.thinking_budget.as_ref())
                .is_some_and(|budget| budget.enabled);
            if !supports_budget {
                value.budget_field = ReasoningBudgetField::None;
            }
        }
        if matches!(
            model.as_str(),
            "openai/gpt-6.1-sol"
                | "openai/gpt-6.1-sol-pro"
                | "z-ai/glm-5.3-prime"
                | "qwen/qwen3.8-max-prime"
                | "fireworks/ember-1"
                | "perceptron/perceptron-mk1.5"
                | "aion-labs/aion-3.5"
                | "aion-labs/aion-3.5-mini"
                | "upstage/solar-mini-4-5"
        ) {
            value.preserve_reasoning_history = true;
            value.budget_field = ReasoningBudgetField::None;
        }
        if matches!(
            model.as_str(),
            "openai/gpt-6.1-sol"
                | "openai/gpt-6.1-sol-pro"
                | "openai/gpt-6.1-terra"
                | "openai/gpt-6.1-terra-pro"
        ) {
            value.budget_field = ReasoningBudgetField::None;
            value.omit_temperature_when_reasoning = true;
            value.preserve_reasoning_history = true;
        }
        if matches!(
            model.as_str(),
            "moonshotai/kimi-k3"
                | "moonshotai/kimi-k3:tee"
                | "~moonshotai/kimi-latest:tee"
                | "moonshotai/kimi-k3.1-pro"
                | "moonshotai/kimi-k3.1-pro:tee"
                | "moonshotai/kimi-k3.2-flash"
                | "~moonshotai/kimi-pro-latest:tee"
        ) {
            value.preserve_reasoning_history = true;
            value.replay_policy = ReasoningReplayPolicy::RequiredOnToolCall;
        }
        return value;
    }

    if provider == ProviderType::DeepSeek && is_deepseek_public_endpoint(provider, base_url) {
        if let Some((accepted_efforts, default_effort, _)) =
            catalog_reasoning_effort_policy(provider, &model)
        {
            let mut value = profile(
                key,
                "deepseek-direct-thinking-v1",
                ThinkingModeControl::ThinkingType,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::DeepSeek,
                (&accepted_efforts, default_effort),
                ReasoningBudgetField::None,
            );
            value.default_enabled = Some(true);
            value.preserve_reasoning_history = true;
            value.replay_policy = ReasoningReplayPolicy::RequiredOnToolCall;
            value.omit_temperature_when_reasoning = true;
            return value;
        }
    }

    if provider == ProviderType::Moonshot && is_moonshot_public_endpoint(provider, base_url) {
        let mut value = match model.as_str() {
            "kimi-k3.1-pro" | "kimi-k3.1-pro-highspeed" | "kimi-k3.2-flash" => {
                let Some((levels, default, _)) = catalog_reasoning_effort_policy(provider, &model)
                else {
                    return ReasoningProfile::unsupported(key);
                };
                let flash = model == "kimi-k3.2-flash";
                let mut value = profile(
                    key,
                    if flash {
                        "moonshot-kimi-k32-flash-v1"
                    } else {
                        "moonshot-kimi-k31-pro-v1"
                    },
                    ThinkingModeControl::AlwaysOn,
                    ReasoningEffortField::TopLevel,
                    ReasoningEffortMapping::Exact,
                    (&levels, default),
                    ReasoningBudgetField::None,
                );
                value.use_max_completion_tokens = true;
                if flash {
                    value.replay_policy = ReasoningReplayPolicy::RequiredOnToolCall;
                }
                value
            }
            "kimi-k3" => profile(
                key,
                "moonshot-kimi-k3-v1",
                ThinkingModeControl::AlwaysOn,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (
                    &[
                        ReasoningEffort::Low,
                        ReasoningEffort::High,
                        ReasoningEffort::Max,
                    ],
                    Some(ReasoningEffort::Low),
                ),
                ReasoningBudgetField::None,
            ),
            "kimi-k2.7-code" | "kimi-k2.7-code-highspeed" => profile(
                key,
                "moonshot-kimi-k2.7-v1",
                ThinkingModeControl::AlwaysOn,
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::None,
            ),
            "kimi-k2.6" => profile(
                key,
                "moonshot-kimi-k2.6-v1",
                ThinkingModeControl::ThinkingTypeWithKeep,
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::None,
            ),
            "kimi-k2.5" => profile(
                key,
                "moonshot-kimi-k2.5-v1",
                ThinkingModeControl::ThinkingType,
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::None,
            ),
            _ => return ReasoningProfile::unsupported(key),
        };
        value.preserve_reasoning_history = true;
        value.omit_temperature_when_reasoning = true;
        return value;
    }

    if is_zhipu_model_api_endpoint(provider, base_url) {
        if !matches!(
            model.as_str(),
            "glm-5.4" | "glm-5.3" | "glm-5.3-flash" | "glm-5.3-flashx" | "glm-5.3-flashx-legal"
        ) {
            // Older GLM models accept plain tool history. A documented model in
            // one region does not grant the same capability on the other host.
            let Some(preset) = catalog_tool_model("zhipu", base_url, &model) else {
                return ReasoningProfile::unsupported(key);
            };
            let Some(reasoning) = preset
                .capabilities
                .as_ref()
                .and_then(|caps| caps.reasoning.as_ref())
            else {
                return chat_tool_profile(key, "zhipu-chat-tools-v1");
            };
            let mut value = chat_tool_profile(key, "zhipu-optional-thinking-v1");
            value.mode_control = ThinkingModeControl::ThinkingType;
            if preset.id == "glm-5.2" {
                let (efforts, default, _) = reasoning_effort_policy(reasoning);
                value.accepted_efforts = efforts;
                value.default_effort = default;
                value.effort_field = ReasoningEffortField::TopLevel;
            }
            return value;
        }
        let mut value = profile(
            key,
            if model == "glm-5.4" {
                "zhipu-glm54-model-api-v1"
            } else {
                "zhipu-glm53-model-api-v1"
            },
            ThinkingModeControl::AlwaysOnThinkingType,
            ReasoningEffortField::TopLevel,
            ReasoningEffortMapping::Exact,
            (
                &[
                    ReasoningEffort::Low,
                    ReasoningEffort::High,
                    ReasoningEffort::Max,
                ],
                Some(ReasoningEffort::Max),
            ),
            ReasoningBudgetField::None,
        );
        value.preserve_reasoning_history = true;
        value.omit_temperature_when_reasoning = model != "glm-5.4";
        return value;
    }

    if is_alibaba_coding_chat_endpoint(provider, base_url) && model == "kimi-k2.5" {
        // Coding Plan documents enable_thinking on its OpenAI-compatible route.
        // Its endpoint/key/limits are separate from the pay-as-you-go service;
        // preserve real reasoning without inventing a numeric budget contract.
        let mut value = profile(
            key,
            "alibaba-coding-kimi-k2.5-v1",
            ThinkingModeControl::EnableThinking,
            ReasoningEffortField::None,
            ReasoningEffortMapping::Exact,
            (&[], None),
            ReasoningBudgetField::None,
        );
        value.preserve_reasoning_history = true;
        value.omit_temperature_when_reasoning = true;
        return value;
    }

    if is_alibaba_chat_endpoint(provider, base_url) {
        let token_plan = provider == ProviderType::Qwen
            && find_provider_preset("qwen", base_url).is_some_and(|preset| {
                matches!(
                    preset.id.as_str(),
                    "qwen-token-plan-cn" | "qwen-token-plan-global"
                )
            });
        if token_plan && model == "auto" {
            let mut value = profile(
                key,
                "alibaba-token-plan-auto-replay-v1",
                ThinkingModeControl::AlwaysOn,
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::None,
            );
            // The router owns thinking configuration. Its selected model can
            // still return reasoning_content alongside ordinary tool calls.
            value.preserve_reasoning_history = true;
            return value;
        }
        if token_plan
            && matches!(
                model.as_str(),
                "glm-5.4"
                    | "glm-5.3"
                    | "glm-5.2"
                    | "glm-5.1"
                    | "glm-5"
                    | "deepseek-v4.1-flash"
                    | "deepseek-v4.1-flash-1017"
                    | "deepseek-v4.1-flash-1214"
                    | "deepseek-v4-pro"
                    | "deepseek-v4-pro-0813"
                    | "deepseek-v4-flash-0731"
            )
        {
            let mandatory = matches!(model.as_str(), "glm-5.4" | "glm-5.3");
            let efforts = if matches!(
                model.as_str(),
                "deepseek-v4-pro" | "glm-5.2" | "glm-5.1" | "glm-5"
            ) {
                vec![ReasoningEffort::High, ReasoningEffort::Max]
            } else {
                vec![
                    ReasoningEffort::Low,
                    ReasoningEffort::High,
                    ReasoningEffort::Max,
                ]
            };
            let mut value = profile(
                key,
                "alibaba-token-plan-thinking-v1",
                if mandatory {
                    ThinkingModeControl::AlwaysOnEnableThinking
                } else {
                    ThinkingModeControl::EnableThinking
                },
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (
                    &efforts,
                    match model.as_str() {
                        "glm-5.4" => None,
                        "glm-5.3" => Some(ReasoningEffort::Max),
                        _ => Some(ReasoningEffort::High),
                    },
                ),
                ReasoningBudgetField::None,
            );
            value.preserve_reasoning_history = true;
            value.send_clear_thinking = model.starts_with("glm-");
            value.omit_temperature_when_reasoning = true;
            return value;
        }
        let qwen_payg = provider == ProviderType::AlibabaModelStudio
            && find_provider_preset("alibaba_model_studio", base_url).is_some_and(|preset| {
                matches!(
                    preset.id.as_str(),
                    "alibaba-model-studio" | "qwen-cloud-intl"
                )
            });
        let beijing_payg = is_alibaba_model_studio_payg_endpoint(provider, base_url);
        if qwen_payg && !beijing_payg && model.starts_with("mindlab/macaron-") {
            let Some(reasoning) = catalog_tool_model("alibaba_model_studio", base_url, &model)
                .and_then(|preset| preset.capabilities.as_ref()?.reasoning.as_ref())
            else {
                return ReasoningProfile::unsupported(key);
            };
            let (efforts, default, _) = reasoning_effort_policy(reasoning);
            let mut value = profile(
                key,
                "alibaba-macaron-v1",
                ThinkingModeControl::EnableThinking,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (&efforts, default),
                ReasoningBudgetField::ThinkingBudget,
            );
            value.max_budget_tokens = reasoning
                .thinking_budget
                .as_ref()
                .and_then(|b| b.max_tokens);
            value.effort_budget_exclusive = true;
            value.preserve_reasoning_history = true;
            value.send_preserve_thinking = true;
            return value;
        }
        if beijing_payg
            && matches!(
                model.as_str(),
                "stepfun/step-5" | "stepfun/step-5-preview" | "stepfun/step-3.7-flash"
            )
        {
            // Model Studio's direct Step routes require reasoning_content
            // on every assistant turn and reject the normal Qwen switches.
            let mut value = profile(
                key,
                "alibaba-step-direct-v1",
                ThinkingModeControl::AlwaysOn,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (
                    &[
                        ReasoningEffort::Low,
                        ReasoningEffort::Medium,
                        ReasoningEffort::High,
                    ],
                    None,
                ),
                ReasoningBudgetField::None,
            );
            value.preserve_reasoning_history = true;
            value.replay_policy = ReasoningReplayPolicy::RequiredAlways;
            return value;
        }
        if (beijing_payg && matches!(model.as_str(), "minimax/minimax-m2.7" | "qwen3-coder-flash"))
            || ((beijing_payg || token_plan) && model == "minimax-m2.5")
        {
            let mut value = chat_tool_profile(key, "alibaba-catalog-chat-v1");
            value.preserve_reasoning_history = model != "qwen3-coder-flash";
            return value;
        }
        if beijing_payg && model == "xing/xing4.1-preview" {
            let mut value = profile(
                key,
                "alibaba-xing41-preview-v1",
                ThinkingModeControl::EnableThinking,
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::None,
            );
            value.default_enabled = Some(true);
            return value;
        }
        if beijing_payg
            && matches!(
                model.as_str(),
                "antdigital/ling-3.1-flash" | "antdigital/ling-3.2-air"
            )
        {
            let mut value = profile(
                key,
                "alibaba-antdigital-ling-v1",
                ThinkingModeControl::EnableThinking,
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::None,
            );
            value.default_enabled = Some(true);
            value.preserve_reasoning_history = true;
            value.send_preserve_thinking = true;
            return value;
        }
        if (beijing_payg
            && matches!(
                model.as_str(),
                "zhipu/glm-5.3-flash"
                    | "zhipu/glm-5.3-flashx"
                    | "vanchin/deepseek-v4.1-flash"
                    | "vanchin/deepseek-v4.1-flash-1214"
            ))
            || (qwen_payg
                && matches!(
                    model.as_str(),
                    "deepseek-v4.1-flash"
                        | "deepseek-v4.1-flash-1017"
                        | "deepseek-v4.1-flash-1214"
                        | "deepseek-v4-pro-0813"
                ))
        {
            let mandatory = model.starts_with("zhipu/");
            let efforts = [
                ReasoningEffort::Low,
                ReasoningEffort::High,
                ReasoningEffort::Max,
            ];
            let mut value = profile(
                key,
                "alibaba-hosted-september26-v1",
                if mandatory {
                    ThinkingModeControl::AlwaysOnEnableThinking
                } else {
                    ThinkingModeControl::EnableThinking
                },
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (
                    &efforts,
                    if mandatory {
                        Some(ReasoningEffort::Max)
                    } else if matches!(
                        model.as_str(),
                        "deepseek-v4.1-flash"
                            | "deepseek-v4.1-flash-1017"
                            | "deepseek-v4.1-flash-1214"
                            | "deepseek-v4-pro-0813"
                            | "vanchin/deepseek-v4.1-flash"
                            | "vanchin/deepseek-v4.1-flash-1214"
                    ) {
                        Some(ReasoningEffort::High)
                    } else {
                        None
                    },
                ),
                ReasoningBudgetField::None,
            );
            value.preserve_reasoning_history = true;
            value.omit_temperature_when_reasoning = true;
            return value;
        }
        if beijing_payg && model == "xiaomi/mimo-v2.6-pro-ultraspeed" {
            // Bailian documents reasoning_content replay but does not publish
            // an effort/toggle contract for this workspace-hosted route.
            let mut value = profile(
                key,
                "alibaba-mimo-v26-replay-v1",
                ThinkingModeControl::ProviderDefault,
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::None,
            );
            value.preserve_reasoning_history = true;
            return value;
        }
        if model == "qwen3.8-omni-flash" && qwen_payg {
            let mut value = profile(
                key,
                "alibaba-qwen3.8-omni-chat-v1",
                ThinkingModeControl::ProviderDefault,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Qwen38Chat,
                (
                    &[
                        ReasoningEffort::None,
                        ReasoningEffort::Low,
                        ReasoningEffort::Medium,
                        ReasoningEffort::XHigh,
                    ],
                    Some(ReasoningEffort::Low),
                ),
                // The official Omni contract documents effort controls but
                // does not publish a numeric thinking-budget range.
                ReasoningBudgetField::None,
            );
            value.effort_budget_exclusive = true;
            value.preserve_reasoning_history = true;
            value.send_preserve_thinking = true;
            return value;
        }

        let hosted_glm =
            qwen_payg && matches!(model.as_str(), "glm-5.4" | "glm-5.3" | "glm-5.3-prime");
        if hosted_glm
            || (matches!(model.as_str(), "zhipu/glm-5.3" | "zhipu/glm-5.4") && beijing_payg)
        {
            let mut value = profile(
                key,
                if model == "glm-5.4" {
                    "alibaba-hosted-glm54-v1"
                } else if hosted_glm {
                    "alibaba-hosted-glm53-v1"
                } else if model == "zhipu/glm-5.4" {
                    "alibaba-zhipu-glm54-v1"
                } else {
                    "alibaba-zhipu-glm53-v1"
                },
                if hosted_glm {
                    ThinkingModeControl::AlwaysOnEnableThinking
                } else {
                    ThinkingModeControl::AlwaysOnThinkingType
                },
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (
                    &[
                        ReasoningEffort::Low,
                        ReasoningEffort::High,
                        ReasoningEffort::Max,
                    ],
                    (model != "glm-5.4").then_some(ReasoningEffort::Max),
                ),
                ReasoningBudgetField::None,
            );
            value.preserve_reasoning_history = true;
            value.send_clear_thinking = hosted_glm;
            value.omit_temperature_when_reasoning = model != "zhipu/glm-5.4";
            return value;
        }

        if (qwen_payg || token_plan) && matches!(model.as_str(), "qwen4-max" | "qwen4-35b-a3b") {
            let mut value = profile(
                key,
                "alibaba-qwen4-max-chat-v1",
                ThinkingModeControl::EnableThinking,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Qwen4Max,
                (
                    &[
                        ReasoningEffort::Low,
                        ReasoningEffort::High,
                        ReasoningEffort::XHigh,
                    ],
                    Some(ReasoningEffort::High),
                ),
                ReasoningBudgetField::ThinkingBudget,
            );
            value.default_enabled = Some(true);
            value.max_budget_tokens = Some(262_144);
            value.use_max_completion_tokens = true;
            value.effort_budget_exclusive = true;
            // Only the Max model documents preserve_thinking on these routes.
            value.preserve_reasoning_history = model == "qwen4-max";
            value.send_preserve_thinking = model == "qwen4-max";
            return value;
        }
        let qwen4_token_plan =
            token_plan && matches!(model.as_str(), "qwen4-max-preview" | "qwen4.0-max-preview");
        if qwen4_token_plan
            || matches!(
                model.as_str(),
                "qwen3.8-max" | "qwen3.8-max-preview" | "qwen3.8-flash"
            )
            || (qwen_payg
                && matches!(
                    model.as_str(),
                    "qwen3.8-max-0902" | "qwen3.8-max-2026-09-02"
                ))
        {
            let mode_control = if model == "qwen3.8-max-preview" {
                ThinkingModeControl::AlwaysOn
            } else {
                ThinkingModeControl::EnableThinking
            };
            let mut value = profile(
                key,
                "alibaba-qwen3.8-chat-v1",
                mode_control,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Qwen38Chat,
                (
                    &[
                        ReasoningEffort::Low,
                        ReasoningEffort::Medium,
                        ReasoningEffort::XHigh,
                    ],
                    Some(if qwen4_token_plan {
                        ReasoningEffort::XHigh
                    } else {
                        ReasoningEffort::Low
                    }),
                ),
                ReasoningBudgetField::ThinkingBudget,
            );
            value.use_max_completion_tokens = qwen4_token_plan;
            value.min_budget_tokens = Some(0);
            value.max_budget_tokens = Some(262_144);
            value.effort_budget_exclusive = true;
            value.preserve_reasoning_history = true;
            return value;
        }

        if matches!(model.as_str(), "qwen3.8-2.4t-a95b" | "qwen3.8-27b") {
            let mut value = profile(
                key,
                "alibaba-qwen3.8-open-hybrid-v1",
                ThinkingModeControl::EnableThinking,
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::ThinkingBudget,
            );
            value.max_budget_tokens = Some(if model == "qwen3.8-2.4t-a95b" {
                131_072
            } else {
                262_144
            });
            value.preserve_reasoning_history = true;
            return value;
        }

        if model.starts_with("qwen3.5-")
            || model.starts_with("qwen3.6-")
            || model.starts_with("qwen3.7-")
        {
            let mut value = profile(
                key,
                "alibaba-qwen-hybrid-chat-v1",
                ThinkingModeControl::EnableThinking,
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::ThinkingBudget,
            );
            value.preserve_reasoning_history = true;
            value.send_preserve_thinking = matches!(
                model.as_str(),
                "qwen3.7-max" | "qwen3.7-plus" | "qwen3.6-flash"
            );
            return value;
        }

        if (qwen_payg && matches!(model.as_str(), "kimi-k3" | "kimi-k3.1-pro-prime"))
            || ((qwen_payg || token_plan) && model == "kimi-k3.1-pro")
        {
            let efforts: &[_] = if model != "kimi-k3" {
                &[
                    ReasoningEffort::Low,
                    ReasoningEffort::Medium,
                    ReasoningEffort::High,
                    ReasoningEffort::Max,
                ]
            } else {
                &[
                    ReasoningEffort::Low,
                    ReasoningEffort::High,
                    ReasoningEffort::Max,
                ]
            };
            let mut value = profile(
                key,
                "alibaba-hosted-kimi-k3-v2",
                ThinkingModeControl::EnableThinking,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (efforts, Some(ReasoningEffort::Max)),
                ReasoningBudgetField::None,
            );
            value.preserve_reasoning_history = true;
            // Team accepts the prior assistant turn. Only Model Studio's
            // pay-as-you-go contract documents this extra request switch.
            value.send_preserve_thinking = qwen_payg;
            value.omit_temperature_when_reasoning = true;
            return value;
        }

        if beijing_payg
            && matches!(
                model.as_str(),
                "kimi/kimi-k3.1-pro" | "kimi/kimi-k3.1-pro-highspeed"
            )
        {
            let mut value = profile(
                key,
                "alibaba-moonshot-kimi-k31-pro-v1",
                ThinkingModeControl::AlwaysOn,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (&[ReasoningEffort::Max], Some(ReasoningEffort::Max)),
                ReasoningBudgetField::None,
            );
            value.preserve_reasoning_history = true;
            value.send_preserve_thinking = true;
            value.omit_temperature_when_reasoning = true;
            return value;
        }

        if model == "kimi/kimi-k3" {
            let mut value = profile(
                key,
                "alibaba-moonshot-kimi-k3-v1",
                ThinkingModeControl::AlwaysOn,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (&[ReasoningEffort::Max], Some(ReasoningEffort::Max)),
                ReasoningBudgetField::None,
            );
            value.preserve_reasoning_history = true;
            value.send_preserve_thinking = true;
            value.omit_temperature_when_reasoning = true;
            return value;
        }

        if matches!(
            model.as_str(),
            "kimi/kimi-k2.7-code" | "kimi/kimi-k2.7-code-highspeed" | "kimi-k2.7-code"
        ) {
            let mut value = profile(
                key,
                "alibaba-kimi-k2.7-v1",
                ThinkingModeControl::AlwaysOn,
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::None,
            );
            value.preserve_reasoning_history = true;
            value.send_preserve_thinking = model.contains('/');
            value.omit_temperature_when_reasoning = true;
            return value;
        }

        if matches!(model.as_str(), "kimi/kimi-k2.6" | "kimi/kimi-k2.5") {
            let mut value = profile(
                key,
                "alibaba-moonshot-kimi-hybrid-v1",
                ThinkingModeControl::EnableThinking,
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::None,
            );
            value.preserve_reasoning_history = true;
            value.send_preserve_thinking = model.ends_with("k2.6");
            value.omit_temperature_when_reasoning = true;
            value.confidence = CapabilityConfidence::ConflictingDocs;
            return value;
        }

        if matches!(model.as_str(), "kimi-k2.6" | "kimi-k2.5") {
            let mut value = profile(
                key,
                "alibaba-hosted-kimi-hybrid-v1",
                ThinkingModeControl::EnableThinking,
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::ThinkingBudget,
            );
            value.preserve_reasoning_history = true;
            value.omit_temperature_when_reasoning = true;
            return value;
        }

        if matches!(model.as_str(), "deepseek-v4-pro" | "deepseek-v4-flash") {
            let mut value = profile(
                key,
                "alibaba-deepseek-v4-v1",
                ThinkingModeControl::EnableThinking,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (
                    &[
                        ReasoningEffort::Low,
                        ReasoningEffort::Medium,
                        ReasoningEffort::High,
                        ReasoningEffort::XHigh,
                        ReasoningEffort::Max,
                    ],
                    Some(ReasoningEffort::High),
                ),
                ReasoningBudgetField::None,
            );
            value.preserve_reasoning_history = true;
            value.omit_temperature_when_reasoning = true;
            return value;
        }

        if matches!(
            model.as_str(),
            "glm-5.2" | "glm-5.2-fast-preview" | "glm-5.1" | "glm-5"
        ) {
            let efforts = if matches!(model.as_str(), "glm-5.2" | "glm-5.2-fast-preview") {
                vec![
                    ReasoningEffort::Minimal,
                    ReasoningEffort::Low,
                    ReasoningEffort::Medium,
                    ReasoningEffort::High,
                    ReasoningEffort::XHigh,
                    ReasoningEffort::Max,
                ]
            } else {
                vec![
                    ReasoningEffort::Minimal,
                    ReasoningEffort::Low,
                    ReasoningEffort::Medium,
                    ReasoningEffort::High,
                    ReasoningEffort::XHigh,
                ]
            };
            let mut value = profile(
                key,
                "alibaba-glm-effort-v1",
                ThinkingModeControl::EnableThinking,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (&efforts, None),
                ReasoningBudgetField::None,
            );
            value.preserve_reasoning_history = true;
            value.omit_temperature_when_reasoning = true;
            return value;
        }

        if beijing_payg
            && matches!(
                model.as_str(),
                "minimax/minimax-m3.1-flash" | "minimax/minimax-m4"
            )
        {
            let mut value = profile(
                key,
                "alibaba-minimax-m31-flash-v1",
                ThinkingModeControl::AlwaysOn,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::Exact,
                (
                    &[
                        ReasoningEffort::Low,
                        ReasoningEffort::Medium,
                        ReasoningEffort::High,
                        ReasoningEffort::XHigh,
                        ReasoningEffort::Max,
                    ],
                    Some(ReasoningEffort::Max),
                ),
                ReasoningBudgetField::None,
            );
            value.preserve_reasoning_history = true;
            value.omit_temperature_when_reasoning = true;
            value.omit_stop_when_reasoning = true;
            value.use_max_completion_tokens = model == "minimax/minimax-m4";
            return value;
        }
        if model == "minimax/minimax-m3" {
            let mut value = profile(
                key,
                "alibaba-minimax-m3-adaptive-v1",
                ThinkingModeControl::AdaptiveThinking,
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::None,
            );
            value.preserve_reasoning_history = true;
            value.omit_temperature_when_reasoning = true;
            return value;
        }
    }

    if provider == ProviderType::SiliconFlow && is_siliconflow_public_endpoint(provider, base_url) {
        if key.endpoint_id == "siliconflow-international" {
            let Some(preset) = catalog_tool_model("siliconflow", base_url, &model) else {
                return ReasoningProfile::unsupported(key);
            };
            let mut value = chat_tool_profile(key, "siliconflow-international-chat-v1");
            let Some(reasoning) = preset
                .capabilities
                .as_ref()
                .and_then(|caps| caps.reasoning.as_ref())
            else {
                return value;
            };
            let (levels, default, mandatory) = reasoning_effort_policy(reasoning);
            value.mode_control = if mandatory {
                ThinkingModeControl::AlwaysOn
            } else {
                ThinkingModeControl::EnableThinking
            };
            value.default_enabled = reasoning.default_enabled;
            if !levels.is_empty() {
                value.effort_field = ReasoningEffortField::TopLevel;
                value.accepted_efforts = levels;
                value.default_effort = default;
            }
            if let Some(budget) = reasoning.thinking_budget.as_ref().filter(|b| b.enabled) {
                value.budget_field = ReasoningBudgetField::ThinkingBudget;
                value.min_budget_tokens = budget.min_tokens;
                value.max_budget_tokens = budget.max_tokens;
            }
            return value;
        }
        if model == "deepseek-ai/deepseek-v4-flash" {
            return profile(
                key,
                "siliconflow-deepseek-v4-flash-v1",
                ThinkingModeControl::EnableThinking,
                ReasoningEffortField::TopLevel,
                ReasoningEffortMapping::SiliconFlowDeepSeekFlash,
                (
                    &[ReasoningEffort::High, ReasoningEffort::Max],
                    Some(ReasoningEffort::High),
                ),
                ReasoningBudgetField::None,
            );
        }
        if matches!(
            model.as_str(),
            "tencent/hy4-preview"
                | "deepseek-ai/deepseek-v4.1-flash"
                | "zai-org/glm-5.3"
                | "zai-org/glm-5.3-flash"
                | "zai-org/glm-5.2"
                | "moonshotai/kimi-k2.7-code"
                | "qwen/qwen3.8-27b"
                | "qwen/qwen3.6-35b-a3b"
                | "qwen/qwen3.6-27b"
                | "xingchenagi/xing4.0-29b"
                | "xingchenagi/xing4.1-preview"
                | "meituan-longcat/longcat-2.0"
        ) {
            let mut value = profile(
                key,
                "siliconflow-model-defaults-v1",
                if model == "moonshotai/kimi-k2.7-code" {
                    ThinkingModeControl::AlwaysOn
                } else {
                    ThinkingModeControl::ProviderDefault
                },
                ReasoningEffortField::None,
                ReasoningEffortMapping::Exact,
                (&[], None),
                ReasoningBudgetField::None,
            );
            // The Xing preview card documents reasoning output but no replay contract.
            value.preserve_reasoning_history = model != "xingchenagi/xing4.1-preview";
            return value;
        }
        let mut value = profile(
            key,
            "siliconflow-compatible-budget-v1",
            ThinkingModeControl::EnableThinking,
            ReasoningEffortField::None,
            ReasoningEffortMapping::Exact,
            (&[], None),
            ReasoningBudgetField::ThinkingBudget,
        );
        value.confidence = CapabilityConfidence::CuratedCompatibility;
        value.min_budget_tokens = Some(128);
        value.max_budget_tokens = Some(32768);
        return value;
    }

    ReasoningProfile::unsupported(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ark_native_additions_keep_endpoint_specific_effort_and_replay() {
        let resolve = |model| {
            resolve_reasoning_profile(
                ProviderType::Doubao,
                Some("https://ark.cn-beijing.volces.com/api/v3"),
                ReasoningApiStyle::OpenAiChatCompletions,
                model,
            )
        };
        let glm = resolve("glm-5-2-260617");
        assert_eq!(
            glm.wire_effort(Some(&ReasoningEffort::Low)).as_deref(),
            Some("high")
        );
        assert_eq!(
            glm.wire_effort(Some(&ReasoningEffort::XHigh)).as_deref(),
            Some("max")
        );
        let deepseek = resolve("deepseek-v4-pro-ga-260813");
        assert_eq!(
            deepseek
                .wire_effort(Some(&ReasoningEffort::Medium))
                .as_deref(),
            Some("low")
        );
        assert_eq!(
            deepseek
                .wire_effort(Some(&ReasoningEffort::XHigh))
                .as_deref(),
            Some("high")
        );
        let pro = resolve("doubao-seed-2-1-pro-260628");
        assert_eq!(
            pro.reasoning_history_encoding,
            ReasoningHistoryEncoding::ArkEncryptedContent
        );
        let mini = resolve("doubao-seed-2-0-mini-260428");
        assert_ne!(
            mini.reasoning_history_encoding,
            ReasoningHistoryEncoding::ArkEncryptedContent
        );
        let kimi = resolve("kimi-k3-1-pro-261024");
        assert_eq!(kimi.id, "ark-kimi-k31-pro-v1");
        assert_eq!(kimi.mode_control, ThinkingModeControl::AlwaysOnThinkingType);
        assert_eq!(
            kimi.wire_effort(Some(&ReasoningEffort::None)).as_deref(),
            Some("low")
        );
        assert_eq!(
            kimi.wire_effort(Some(&ReasoningEffort::Medium)).as_deref(),
            Some("high")
        );
        assert_eq!(
            kimi.wire_effort(Some(&ReasoningEffort::XHigh)).as_deref(),
            Some("max")
        );
        assert!(kimi.preserve_reasoning_history);
        assert!(!kimi.use_max_completion_tokens);
    }

    #[test]
    fn endpoint_model_matrix_does_not_leak_reasoning_encoders() {
        let direct = resolve_reasoning_profile(
            ProviderType::Moonshot,
            Some("https://api.moonshot.ai/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "kimi-k3",
        );
        let routed = resolve_reasoning_profile(
            ProviderType::AlibabaModelStudio,
            Some("https://dashscope.aliyuncs.com/compatible-mode/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "kimi/kimi-k3",
        );
        let unknown = resolve_reasoning_profile(
            ProviderType::AlibabaModelStudio,
            Some("https://example.com/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "kimi/kimi-k3",
        );

        assert_eq!(direct.id, "moonshot-kimi-k3-v1");
        assert_eq!(
            direct.accepted_efforts,
            vec![
                ReasoningEffort::Low,
                ReasoningEffort::High,
                ReasoningEffort::Max
            ]
        );
        assert_eq!(routed.accepted_efforts, vec![ReasoningEffort::Max]);
        assert_eq!(unknown.mode_control, ThinkingModeControl::Unsupported);
    }

    #[test]
    fn qwen38_aliases_and_budget_exclusivity_follow_chat_contract() {
        let value = resolve_reasoning_profile(
            ProviderType::Qwen,
            Some("https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "qwen3.8-max",
        );

        assert_eq!(
            value
                .wire_effort(Some(&ReasoningEffort::Minimal))
                .as_deref(),
            Some("low")
        );
        assert_eq!(
            value.wire_effort(Some(&ReasoningEffort::Max)).as_deref(),
            Some("xhigh")
        );
        assert_eq!(value.wire_budget(Some(300_000), false), Some(262_144));
        assert_eq!(value.wire_budget(Some(16_384), true), None);

        let flash = resolve_reasoning_profile(
            ProviderType::Qwen,
            Some("https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "qwen3.8-flash",
        );
        assert_eq!(flash.id, "alibaba-qwen3.8-chat-v1");
        assert_eq!(
            flash.wire_effort(Some(&ReasoningEffort::High)).as_deref(),
            Some("xhigh")
        );
        assert_eq!(flash.wire_budget(Some(300_000), false), Some(262_144));

        for (model, max_budget) in [("qwen3.8-2.4t-a95b", 131_072), ("qwen3.8-27b", 262_144)] {
            let open = resolve_reasoning_profile(
                ProviderType::AlibabaModelStudio,
                Some("https://dashscope.aliyuncs.com/compatible-mode/v1"),
                ReasoningApiStyle::OpenAiChatCompletions,
                model,
            );
            assert_eq!(open.id, "alibaba-qwen3.8-open-hybrid-v1");
            assert_eq!(open.mode_control, ThinkingModeControl::EnableThinking);
            assert_eq!(open.wire_budget(Some(300_000), false), Some(max_budget));
            assert!(open.preserve_reasoning_history);
        }
    }

    #[test]
    fn non_https_and_non_chat_paths_are_not_trusted() {
        for endpoint in [
            "http://dashscope.aliyuncs.com/compatible-mode/v1",
            "https://dashscope.aliyuncs.com:8443/compatible-mode/v1",
            "https://dashscope.aliyuncs.com/apps/anthropic",
        ] {
            let value = resolve_reasoning_profile(
                ProviderType::AlibabaModelStudio,
                Some(endpoint),
                ReasoningApiStyle::OpenAiChatCompletions,
                "qwen3.8-max",
            );
            assert_eq!(value.mode_control, ThinkingModeControl::Unsupported);
        }
    }

    #[test]
    fn qwen38_september_profiles_do_not_inherit_payg_capabilities_on_other_routes() {
        for (provider, endpoint) in [
            (
                ProviderType::Qwen,
                "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
            ),
            (
                ProviderType::AlibabaModelStudio,
                "https://private.example/v1",
            ),
            (
                ProviderType::AlibabaModelStudio,
                "https://dashscope.aliyuncs.com:8443/compatible-mode/v1",
            ),
            (
                ProviderType::AlibabaModelStudio,
                "https://workspace123.ap-southeast-1.maas.aliyuncs.com/v2",
            ),
        ] {
            for model in [
                "qwen3.8-max-0902",
                "qwen3.8-max-2026-09-02",
                "qwen3.8-omni-flash",
            ] {
                let value = resolve_reasoning_profile(
                    provider,
                    Some(endpoint),
                    ReasoningApiStyle::OpenAiChatCompletions,
                    model,
                );
                assert_eq!(
                    value.mode_control,
                    ThinkingModeControl::Unsupported,
                    "{endpoint}/{model}"
                );
            }
        }
    }

    #[test]
    fn curated_openai_compatible_endpoints_keep_only_their_exact_controls() {
        let grok46 = resolve_reasoning_profile(
            ProviderType::OpenAi,
            Some("https://api.x.ai/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "grok-4.6",
        );
        assert_eq!(grok46.default_effort, Some(ReasoningEffort::High));
        assert_eq!(
            grok46.wire_effort(Some(&ReasoningEffort::XHigh)).as_deref(),
            Some("xhigh")
        );

        let xai = resolve_reasoning_profile(
            ProviderType::OpenAi,
            Some("https://api.x.ai/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "grok-4.3",
        );
        assert_eq!(xai.key.endpoint_id, "xai-public");
        assert_eq!(
            xai.wire_effort(Some(&ReasoningEffort::None)).as_deref(),
            Some("none")
        );

        let minimax = resolve_reasoning_profile(
            ProviderType::OpenAi,
            Some("https://api.minimax.io/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "MiniMax-M3",
        );
        assert_eq!(minimax.mode_control, ThinkingModeControl::AdaptiveThinking);
        for model in ["MiniMax-M3", "DeepSeek-Flash", "MiniMax-M4:free"] {
            let unsupported = resolve_reasoning_profile(
                ProviderType::OpenAi,
                Some("https://api-us.minimax.io/v1"),
                ReasoningApiStyle::OpenAiChatCompletions,
                model,
            );
            assert_eq!(unsupported.mode_control, ThinkingModeControl::Unsupported);
        }
        assert_eq!(
            minimax.reasoning_history_encoding,
            ReasoningHistoryEncoding::ThinkTags
        );

        let mistral = resolve_reasoning_profile(
            ProviderType::OpenAi,
            Some("https://api.mistral.ai/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "mistral-medium-3-5",
        );
        assert_eq!(
            mistral.wire_effort(Some(&ReasoningEffort::High)).as_deref(),
            Some("high")
        );

        for model in ["mistral-5-nano", "mistral-5-0-flash"] {
            let native = resolve_reasoning_profile(
                ProviderType::OpenAi,
                Some("https://api.mistral.ai/v1"),
                ReasoningApiStyle::OpenAiChatCompletions,
                model,
            );
            assert_eq!(native.mode_control, ThinkingModeControl::AlwaysOn);
            assert_eq!(native.effort_field, ReasoningEffortField::TopLevel);
            assert_eq!(native.budget_field, ReasoningBudgetField::None);
            assert_eq!(
                native.wire_effort(Some(&ReasoningEffort::Max)).as_deref(),
                Some("max")
            );
            assert_eq!(native.wire_effort(Some(&ReasoningEffort::None)), None);
            assert_eq!(
                native.reasoning_history_encoding,
                ReasoningHistoryEncoding::MistralContentChunks
            );
        }

        let meta = resolve_reasoning_profile(
            ProviderType::OpenAi,
            Some("https://api.meta.ai/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "muse-spark-1.3",
        );
        for model in ["zai-glm-5-3", "zai-glm-latest", "zai-glm-5-3-flash"] {
            let hosted_glm = resolve_reasoning_profile(
                ProviderType::OpenAi,
                Some("https://api.mistral.ai/v1"),
                ReasoningApiStyle::OpenAiChatCompletions,
                model,
            );
            assert_eq!(
                hosted_glm.reasoning_history_encoding,
                ReasoningHistoryEncoding::MistralContentChunks
            );
            assert_eq!(hosted_glm.effort_field, ReasoningEffortField::TopLevel);
            assert_eq!(
                hosted_glm.accepted_efforts,
                [
                    ReasoningEffort::Low,
                    ReasoningEffort::High,
                    ReasoningEffort::Max
                ]
            );
            assert_eq!(
                hosted_glm
                    .wire_effort(Some(&ReasoningEffort::Max))
                    .as_deref(),
                Some("max")
            );
        }
        assert_eq!(meta.key.endpoint_id, "meta-model-api-public");
        assert_eq!(meta.mode_control, ThinkingModeControl::AlwaysOn);
        assert_eq!(
            meta.wire_effort(Some(&ReasoningEffort::High)).as_deref(),
            Some("high")
        );
        assert_eq!(
            meta.wire_effort(Some(&ReasoningEffort::XHigh)).as_deref(),
            Some("xhigh")
        );
        assert_eq!(
            meta.wire_effort(Some(&ReasoningEffort::Max)).as_deref(),
            Some("max")
        );
        assert!(meta.omit_stop_when_reasoning);
        let contributor = resolve_reasoning_profile(
            ProviderType::OpenAi,
            Some("https://api.meta.ai/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "muse-spark-1.3-contributor",
        );
        assert_eq!(contributor.mode_control, ThinkingModeControl::Unsupported);
        assert!(!contributor.accepted_efforts.contains(&ReasoningEffort::Max));

        for endpoint in [
            "https://api.x.ai/v2",
            "http://api.minimax.io/v1",
            "https://api.mistral.ai:8443/v1",
            "https://api.meta.ai/v2",
        ] {
            let value = resolve_reasoning_profile(
                ProviderType::OpenAi,
                Some(endpoint),
                ReasoningApiStyle::OpenAiChatCompletions,
                "grok-4.3",
            );
            assert_eq!(value.mode_control, ThinkingModeControl::Unsupported);
        }
    }

    #[test]
    fn responses_only_xai_multi_agent_is_not_encoded_as_chat_completions() {
        let value = resolve_reasoning_profile(
            ProviderType::OpenAi,
            Some("https://api.x.ai/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "grok-4.20-multi-agent-0309",
        );
        assert_eq!(value.mode_control, ThinkingModeControl::Unsupported);
        let responses = resolve_reasoning_profile(
            ProviderType::OpenAi,
            Some("https://api.x.ai/v1"),
            ReasoningApiStyle::OpenAiResponses,
            "grok-4.20-multi-agent-latest",
        );
        assert_eq!(responses.mode_control, ThinkingModeControl::AlwaysOn);
        assert_eq!(
            responses.effort_field,
            ReasoningEffortField::NestedReasoning
        );
    }

    #[test]
    fn glm53_model_api_is_always_on_and_endpoint_scoped() {
        for endpoint in [
            "https://open.bigmodel.cn/api/paas/v4",
            "https://api.z.ai/api/paas/v4",
        ] {
            for model in ["glm-5.3", "glm-5.3-flash"] {
                let value = resolve_reasoning_profile(
                    ProviderType::Zhipu,
                    Some(endpoint),
                    ReasoningApiStyle::OpenAiChatCompletions,
                    model,
                );
                assert_eq!(value.id, "zhipu-glm53-model-api-v1");
                assert_eq!(
                    value.mode_control,
                    ThinkingModeControl::AlwaysOnThinkingType
                );
                assert_eq!(value.effort_field, ReasoningEffortField::TopLevel);
                assert_eq!(
                    value.accepted_efforts,
                    [
                        ReasoningEffort::Low,
                        ReasoningEffort::High,
                        ReasoningEffort::Max,
                    ]
                );
                assert_eq!(value.default_effort, Some(ReasoningEffort::Max));
            }
        }
        let china = resolve_reasoning_profile(
            ProviderType::Zhipu,
            Some("https://open.bigmodel.cn/api/paas/v4"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "glm-5.3",
        );
        let international = resolve_reasoning_profile(
            ProviderType::Zhipu,
            Some("https://api.z.ai/api/paas/v4"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "glm-5.3",
        );
        assert_ne!(china.key.endpoint_id, international.key.endpoint_id);

        for model in [
            "glm-4.6v",
            "glm-4.6v-flash",
            "glm-4.6v-flashx",
            "glm-5v-turbo",
        ] {
            let resolve = |base| {
                resolve_reasoning_profile(
                    ProviderType::Zhipu,
                    Some(base),
                    ReasoningApiStyle::OpenAiChatCompletions,
                    model,
                )
            };
            let vision = resolve("https://open.bigmodel.cn/api/paas/v4");
            assert!(vision.replay_policy.authorizes_tool_call(false));
            assert_eq!(vision.mode_control, ThinkingModeControl::ThinkingType);
            assert_eq!(
                resolve("https://api.z.ai/api/paas/v4").replay_policy,
                ReasoningReplayPolicy::Unknown
            );
        }

        for (endpoint, expected) in [
            (
                "https://open.bigmodel.cn/api/paas/v4",
                ThinkingModeControl::ThinkingType,
            ),
            (
                "https://api.z.ai/api/paas/v4",
                ThinkingModeControl::Unsupported,
            ),
        ] {
            let flash = resolve_reasoning_profile(
                ProviderType::Zhipu,
                Some(endpoint),
                ReasoningApiStyle::OpenAiChatCompletions,
                "glm-4.5-flash",
            );
            assert_eq!(flash.mode_control, expected);
            assert_eq!(flash.effort_field, ReasoningEffortField::None);
        }

        for endpoint in [
            "https://open.bigmodel.cn/api/coding/paas/v4",
            "https://open.bigmodel.cn/api/paas/v5",
            "https://api.z.ai:8443/api/paas/v4",
        ] {
            let value = resolve_reasoning_profile(
                ProviderType::Zhipu,
                Some(endpoint),
                ReasoningApiStyle::OpenAiChatCompletions,
                "glm-5.3",
            );
            assert_eq!(value.mode_control, ThinkingModeControl::Unsupported);
        }
    }

    #[test]
    fn glm53_relay_profiles_keep_exact_mandatory_efforts_and_endpoint_scope() {
        for endpoint in [
            "https://dashscope.aliyuncs.com/compatible-mode/v1",
            "https://workspace123.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
        ] {
            let value = resolve_reasoning_profile(
                ProviderType::AlibabaModelStudio,
                Some(endpoint),
                ReasoningApiStyle::OpenAiChatCompletions,
                "ZHIPU/GLM-5.3",
            );
            assert_eq!(value.id, "alibaba-zhipu-glm53-v1");
            assert_eq!(
                value.mode_control,
                ThinkingModeControl::AlwaysOnThinkingType
            );
            assert_eq!(
                value.accepted_efforts,
                [
                    ReasoningEffort::Low,
                    ReasoningEffort::High,
                    ReasoningEffort::Max,
                ]
            );
            assert_eq!(value.default_effort, Some(ReasoningEffort::Max));
        }

        for model in ["z-ai/glm-5.3", "z-ai/glm-5.3-flash"] {
            let value = resolve_reasoning_profile(
                ProviderType::OpenRouter,
                Some("https://openrouter.ai/api/v1"),
                ReasoningApiStyle::OpenAiChatCompletions,
                model,
            );
            assert_eq!(value.id, "openrouter-normalized-reasoning-v1");
            assert_eq!(value.mode_control, ThinkingModeControl::AlwaysOn);
            assert_eq!(
                value.accepted_efforts,
                [
                    ReasoningEffort::Low,
                    ReasoningEffort::High,
                    ReasoningEffort::Max,
                ]
            );
            assert_eq!(value.default_effort, Some(ReasoningEffort::Max));
            assert_eq!(value.requested_mode(Some(false), None, None), Some(true));
            assert_eq!(value.wire_effort(Some(&ReasoningEffort::Medium)), None);
        }

        for (provider, endpoint, model) in [
            (
                ProviderType::AlibabaModelStudio,
                "https://workspace123.cn-beijing.maas.aliyuncs.com.evil.example/compatible-mode/v1",
                "ZHIPU/GLM-5.3",
            ),
            (
                ProviderType::OpenRouter,
                "https://openrouter.example.com/api/v1",
                "z-ai/glm-5.3",
            ),
            (
                ProviderType::Qwen,
                "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
                "ZHIPU/GLM-5.3",
            ),
            (
                ProviderType::AlibabaModelStudio,
                "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
                "ZHIPU/GLM-5.3",
            ),
            (
                ProviderType::AlibabaModelStudio,
                "https://workspace123.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1",
                "ZHIPU/GLM-5.3",
            ),
        ] {
            let value = resolve_reasoning_profile(
                provider,
                Some(endpoint),
                ReasoningApiStyle::OpenAiChatCompletions,
                model,
            );
            assert_eq!(value.mode_control, ThinkingModeControl::Unsupported);
        }
    }

    #[test]
    fn provider_native_replay_codecs_require_exact_official_endpoints() {
        let deepseek_anthropic = resolve_reasoning_profile(
            ProviderType::DeepSeek,
            Some("https://api.deepseek.com/anthropic"),
            ReasoningApiStyle::AnthropicMessages,
            "deepseek-v4",
        );
        assert_eq!(
            deepseek_anthropic.id,
            "deepseek-anthropic-signed-thinking-v1"
        );
        assert_eq!(
            deepseek_anthropic.replay_policy,
            ReasoningReplayPolicy::OpaqueSignature
        );
        assert_eq!(
            deepseek_anthropic.key.endpoint_id,
            "deepseek-anthropic-public"
        );

        let cases = [
            (
                ProviderType::OpenAi,
                ReasoningApiStyle::OpenAiResponses,
                "https://proxy.example.com/v1",
                "gpt-5",
            ),
            (
                ProviderType::Anthropic,
                ReasoningApiStyle::AnthropicMessages,
                "https://api.anthropic.com:8443",
                "claude-sonnet-4-5",
            ),
            (
                ProviderType::Google,
                ReasoningApiStyle::GeminiGenerateContent,
                "http://generativelanguage.googleapis.com/v1beta",
                "gemini-3-flash",
            ),
        ];

        for (provider, api_style, endpoint, model) in cases {
            let profile = resolve_reasoning_profile(provider, Some(endpoint), api_style, model);
            assert_eq!(profile.replay_policy, ReasoningReplayPolicy::Unknown);
            assert_eq!(profile.confidence, CapabilityConfidence::Unknown);
        }
    }

    #[test]
    fn deepseek_replay_requirement_is_scoped_to_the_exact_public_endpoint() {
        let direct = resolve_reasoning_profile(
            ProviderType::DeepSeek,
            Some("https://api.deepseek.com/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "deepseek-v4-pro",
        );
        let custom = resolve_reasoning_profile(
            ProviderType::DeepSeek,
            Some("https://deepseek.example.com/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "deepseek-v4",
        );
        let alibaba = resolve_reasoning_profile(
            ProviderType::AlibabaModelStudio,
            Some("https://dashscope.aliyuncs.com/compatible-mode/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "deepseek-v4-pro",
        );

        assert_eq!(
            direct.replay_policy,
            ReasoningReplayPolicy::RequiredOnToolCall
        );
        assert_eq!(custom.replay_policy, ReasoningReplayPolicy::Unknown);
        assert_eq!(alibaba.replay_policy, ReasoningReplayPolicy::NotRequired);

        for unknown_model in [
            "deepseek-v4",
            "deepseek-v4-pro-preview",
            "deepseek-reasoner",
        ] {
            let unknown = resolve_reasoning_profile(
                ProviderType::DeepSeek,
                Some("https://api.deepseek.com/v1"),
                ReasoningApiStyle::OpenAiChatCompletions,
                unknown_model,
            );
            assert_eq!(unknown.replay_policy, ReasoningReplayPolicy::Unknown);
        }

        let flash = resolve_reasoning_profile(
            ProviderType::DeepSeek,
            Some("https://api.deepseek.com/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "deepseek-v4-flash",
        );
        assert_eq!(
            flash.replay_policy,
            ReasoningReplayPolicy::RequiredOnToolCall
        );
    }
    #[test]
    fn qwen4_ga_resolves_on_both_token_plans_and_payg() {
        for (provider, endpoint) in [
            (
                ProviderType::AlibabaModelStudio,
                "https://dashscope.aliyuncs.com/compatible-mode/v1",
            ),
            (
                ProviderType::Qwen,
                "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
            ),
            (
                ProviderType::Qwen,
                "https://token-plan.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1",
            ),
        ] {
            let profile = resolve_reasoning_profile(
                provider,
                Some(endpoint),
                ReasoningApiStyle::OpenAiChatCompletions,
                "qwen4-max",
            );
            assert_eq!(profile.replay_policy, ReasoningReplayPolicy::NotRequired);
            assert!(profile.preserve_reasoning_history);
            assert_eq!(profile.default_effort, Some(ReasoningEffort::High));
            assert_eq!(
                profile
                    .wire_effort(Some(&ReasoningEffort::Medium))
                    .as_deref(),
                Some("high")
            );
            assert_eq!(
                profile.wire_effort(Some(&ReasoningEffort::Max)).as_deref(),
                Some("xhigh")
            );
            assert_eq!(profile.wire_budget(Some(300_000), false), Some(262_144));
            assert!(profile.use_max_completion_tokens && profile.send_preserve_thinking);
            let compact = resolve_reasoning_profile(
                provider,
                Some(endpoint),
                ReasoningApiStyle::OpenAiChatCompletions,
                "qwen4-35b-a3b",
            );
            assert_eq!(compact.default_effort, Some(ReasoningEffort::High));
            assert_eq!(compact.wire_budget(Some(300_000), false), Some(262_144));
            assert_eq!(compact.wire_budget(Some(16_384), true), None);
            assert_eq!(profile.wire_budget(Some(16_384), true), None);
            assert!(compact.use_max_completion_tokens);
            assert!(!compact.send_preserve_thinking && !compact.preserve_reasoning_history);
            if provider == ProviderType::Qwen {
                let preview_alias = resolve_reasoning_profile(
                    provider,
                    Some(endpoint),
                    ReasoningApiStyle::OpenAiChatCompletions,
                    "qwen4.0-max-preview",
                );
                assert_eq!(preview_alias.default_effort, Some(ReasoningEffort::XHigh));
            }
        }
    }

    #[test]
    fn muse_wonder_reasoning_is_exact_endpoint_scoped_and_has_no_fabricated_default() {
        let ember = resolve_reasoning_profile(
            ProviderType::OpenAi,
            Some("https://api.meta.ai/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "muse-ember-1.1",
        );
        assert_eq!(ember.mode_control, ThinkingModeControl::AlwaysOn);
        assert_eq!(ember.default_effort, Some(ReasoningEffort::Max));
        let value = resolve_reasoning_profile(
            ProviderType::OpenAi,
            Some("https://api.meta.ai/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "muse-wonder-1.0",
        );
        assert_eq!(value.mode_control, ThinkingModeControl::AlwaysOn);
        assert_eq!(value.default_effort, None);
        assert!(!value.accepted_efforts.contains(&ReasoningEffort::None));
        assert_eq!(
            value.wire_effort(Some(&ReasoningEffort::Max)).as_deref(),
            Some("max")
        );
        assert!(value.omit_stop_when_reasoning);
        let private = resolve_reasoning_profile(
            ProviderType::OpenAi,
            Some("https://tenant.example/v1"),
            ReasoningApiStyle::OpenAiChatCompletions,
            "muse-wonder-1.0",
        );
        assert_ne!(private.id, value.id);
    }

    #[test]
    fn native_gpt62_and_gpt63_responses_always_preserve_reasoning_with_endpoint_boundary() {
        for model in ["gpt-6.2-astra", "gpt-6.2-sol", "gpt-6.3-astra"] {
            let value = resolve_reasoning_profile(
                ProviderType::OpenAi,
                Some("https://api.openai.com/v1"),
                ReasoningApiStyle::OpenAiResponses,
                model,
            );
            assert_eq!(value.mode_control, ThinkingModeControl::AlwaysOn);
            assert_eq!(value.replay_policy, ReasoningReplayPolicy::OpaqueSignature);
            assert!(value.preserve_reasoning_history);
            let chat = resolve_reasoning_profile(
                ProviderType::OpenAi,
                Some("https://api.openai.com/v1"),
                ReasoningApiStyle::OpenAiChatCompletions,
                model,
            );
            assert_eq!(chat.mode_control, ThinkingModeControl::AlwaysOn);
            assert_eq!(chat.default_effort, Some(ReasoningEffort::Medium));
            assert_eq!(
                chat.accepted_efforts,
                vec![
                    ReasoningEffort::Low,
                    ReasoningEffort::Medium,
                    ReasoningEffort::High,
                    ReasoningEffort::XHigh,
                    ReasoningEffort::Max,
                ]
            );
            assert!(chat.omit_temperature_when_reasoning);
            assert!(chat.use_max_completion_tokens);
            let private = resolve_reasoning_profile(
                ProviderType::OpenAi,
                Some("https://private.example/v1"),
                ReasoningApiStyle::OpenAiResponses,
                model,
            );
            assert_ne!(private.mode_control, ThinkingModeControl::AlwaysOn);
        }
    }
}
