//! Canonical provider and endpoint identity shared by wire capability compilers.
//!
//! A familiar host is not sufficient to inherit provider behavior. Trusted
//! profiles require HTTPS, the default port, and the documented API base path.

use super::ProviderType;

struct ProviderMetadata {
    id: &'static str,
    default_endpoint: &'static str,
}

fn provider_metadata(provider: ProviderType) -> ProviderMetadata {
    let (id, default_endpoint) = match provider {
        ProviderType::OpenAi => ("openai", "https://api.openai.com/v1"),
        ProviderType::OpenRouter => ("openrouter", "https://openrouter.ai/api/v1"),
        ProviderType::GithubCopilotApi => ("github_copilot_api", super::copilot::DEFAULT_BASE_URL),
        ProviderType::Anthropic => ("anthropic", "https://api.anthropic.com/v1"),
        ProviderType::Google => ("google", "https://generativelanguage.googleapis.com/v1beta"),
        ProviderType::Vertex => ("vertex", super::vertex::DEFAULT_BASE_URL),
        ProviderType::Bedrock => ("bedrock", "https://bedrock-runtime.us-east-1.amazonaws.com"),
        ProviderType::DeepSeek => ("deepseek", "https://api.deepseek.com"),
        ProviderType::Ollama => ("ollama", ""),
        ProviderType::LmStudio => ("lmStudio", ""),
        ProviderType::Strata => ("strata", ""),
        ProviderType::AzureOpenAi => ("azureOpenAi", ""),
        ProviderType::Zhipu => ("zhipu", super::transport::default_endpoint(provider)),
        ProviderType::Moonshot => ("moonshot", "https://api.moonshot.ai/v1"),
        ProviderType::Qwen => ("qwen", "https://dashscope.aliyuncs.com/compatible-mode/v1"),
        ProviderType::AlibabaModelStudio => (
            "alibabaModelStudio",
            "https://dashscope.aliyuncs.com/compatible-mode/v1",
        ),
        ProviderType::SiliconFlow => ("siliconFlow", "https://api.siliconflow.cn/v1"),
        ProviderType::Doubao => ("doubao", ""),
        ProviderType::Yi => ("yi", ""),
        ProviderType::Baichuan => ("baichuan", ""),
        ProviderType::Custom => ("custom", ""),
    };
    ProviderMetadata {
        id,
        default_endpoint,
    }
}

pub(super) fn provider_id(provider: ProviderType) -> &'static str {
    provider_metadata(provider).id
}

fn default_endpoint(provider: ProviderType) -> &'static str {
    provider_metadata(provider).default_endpoint
}

pub(super) fn trusted_url(provider: ProviderType, base_url: Option<&str>) -> Option<reqwest::Url> {
    let endpoint = base_url.unwrap_or_else(|| default_endpoint(provider));
    let url = reqwest::Url::parse(endpoint).ok()?;
    (url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none())
    .then_some(url)
}

fn path_is(url: &reqwest::Url, expected: &[&str]) -> bool {
    let path = url.path().trim_end_matches('/');
    expected.contains(&path)
}

fn endpoint_matches(
    provider: ProviderType,
    base_url: Option<&str>,
    hosts: &[&str],
    paths: &[&str],
) -> bool {
    let Some(url) = trusted_url(provider, base_url) else {
        return false;
    };
    hosts.contains(&url.host_str().unwrap_or_default()) && path_is(&url, paths)
}

pub(super) fn is_copilot_endpoint(base_url: Option<&str>) -> bool {
    endpoint_matches(
        ProviderType::GithubCopilotApi,
        base_url,
        &[
            "api.githubcopilot.com",
            "api.individual.githubcopilot.com",
            "api.business.githubcopilot.com",
            "api.enterprise.githubcopilot.com",
        ],
        &[""],
    )
}

pub(crate) fn is_openai_public_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    endpoint_matches(provider, base_url, &["api.openai.com"], &["/v1"])
}

pub(crate) fn is_step_voice_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    matches!(provider, ProviderType::OpenAi | ProviderType::Custom)
        && endpoint_matches(
            provider,
            base_url,
            &["api.stepfun.com", "api.stepfun.ai"],
            &["/v1"],
        )
}

pub(crate) fn is_xai_public_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    provider == ProviderType::OpenAi
        && endpoint_matches(provider, base_url, &["api.x.ai", "api.grok.com"], &["/v1"])
}

pub(super) fn is_minimax_public_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    provider == ProviderType::OpenAi
        && endpoint_matches(
            provider,
            base_url,
            &["api.minimax.io", "api-us.minimax.io"],
            &["/v1"],
        )
}

pub(super) fn is_minimax_m4_model(model: &str) -> bool {
    model.eq_ignore_ascii_case("MiniMax-M4") || model.eq_ignore_ascii_case("MiniMax-M4-Highspeed")
}

pub(super) fn is_doubao_public_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    provider == ProviderType::Doubao
        && endpoint_matches(
            provider,
            base_url,
            &["ark.cn-beijing.volces.com"],
            &["/api/v3"],
        )
}

pub(super) fn is_mimo_public_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    provider == ProviderType::OpenAi
        && endpoint_matches(provider, base_url, &["api.xiaomimimo.com"], &["/v1"])
}

pub(super) fn is_mistral_public_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    provider == ProviderType::OpenAi
        && endpoint_matches(provider, base_url, &["api.mistral.ai"], &["/v1"])
}

pub(super) fn is_meta_model_api_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    provider == ProviderType::OpenAi
        && endpoint_matches(provider, base_url, &["api.meta.ai"], &["/v1"])
}

pub(super) fn is_meta_model_api_model(
    provider: ProviderType,
    base_url: Option<&str>,
    model: &str,
) -> bool {
    is_meta_model_api_endpoint(provider, base_url)
        && crate::provider_catalog::find_provider_preset("open_ai", base_url).is_some_and(
            |preset| {
                preset.id == "meta-model-api"
                    && preset.models.iter().any(|candidate| {
                        candidate.id.eq_ignore_ascii_case(model.trim())
                            && candidate.status
                                != Some(crate::provider_catalog::ModelLifecycleStatus::Removed)
                    })
            },
        )
}

pub(crate) fn is_openrouter_public_endpoint(
    provider: ProviderType,
    base_url: Option<&str>,
) -> bool {
    endpoint_matches(provider, base_url, &["openrouter.ai"], &["/api/v1"])
}

pub(super) fn is_deepseek_public_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    endpoint_matches(provider, base_url, &["api.deepseek.com"], &["", "/v1"])
}

pub(super) fn is_deepseek_anthropic_endpoint(
    provider: ProviderType,
    base_url: Option<&str>,
) -> bool {
    provider == ProviderType::DeepSeek
        && endpoint_matches(provider, base_url, &["api.deepseek.com"], &["/anthropic"])
}

pub(super) fn is_moonshot_public_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    endpoint_matches(
        provider,
        base_url,
        &["api.moonshot.ai", "api.moonshot.cn"],
        &["/v1"],
    )
}

pub(super) fn is_anthropic_public_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    endpoint_matches(provider, base_url, &["api.anthropic.com"], &["/v1"])
}

pub(crate) fn is_google_public_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    provider == ProviderType::Google
        && endpoint_matches(
            provider,
            base_url,
            &["generativelanguage.googleapis.com"],
            &["/v1beta"],
        )
}

/// Google issues the same Gemini key for its native and OpenAI-compatible
/// chat routes. An explicit first-party route can be saved under either label.
pub(crate) fn is_gemini_live_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    let base_url = base_url.map(str::trim).filter(|url| !url.is_empty());
    if is_google_public_endpoint(provider, base_url) {
        return true;
    }
    base_url.is_some()
        && matches!(
            provider,
            ProviderType::Google | ProviderType::OpenAi | ProviderType::Custom
        )
        && endpoint_matches(
            provider,
            base_url,
            &["generativelanguage.googleapis.com"],
            &["", "/v1", "/v1beta", "/v1beta/openai"],
        )
}

pub(crate) fn is_bedrock_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    if provider != ProviderType::Bedrock {
        return false;
    }
    let Some(url) = trusted_url(provider, base_url) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default();
    let region = host.strip_prefix("bedrock-runtime.").and_then(|host| {
        host.strip_suffix(".amazonaws.com")
            .or_else(|| host.strip_suffix(".amazonaws.com.cn"))
    });
    region.is_some_and(|region| {
        !region.is_empty()
            && region
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    }) && url.path().trim_end_matches('/').is_empty()
}

pub(crate) fn is_vertex_endpoint(
    provider: ProviderType,
    base_url: Option<&str>,
    publisher: &str,
) -> bool {
    if provider != ProviderType::Vertex {
        return false;
    }
    let Some(url) = trusted_url(provider, base_url) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default();
    let multi_region = match host {
        "aiplatform.us.rep.googleapis.com" => Some("us"),
        "aiplatform.eu.rep.googleapis.com" => Some("eu"),
        _ => None,
    };
    if multi_region.is_none()
        && host != "aiplatform.googleapis.com"
        && !host.ends_with("-aiplatform.googleapis.com")
    {
        return false;
    }
    let path = url.path().trim_end_matches('/');
    if multi_region.is_none() && publisher == "google" && path == "/v1/publishers/google" {
        return true;
    }
    let parts: Vec<_> = path.split('/').collect();
    parts.len() == 8
        && parts[1] == "v1"
        && parts[2] == "projects"
        && !parts[3].is_empty()
        && parts[4] == "locations"
        && !parts[5].is_empty()
        && parts[6] == "publishers"
        && parts[7] == publisher
        && multi_region.is_none_or(|region| parts[5] == region)
}

pub(super) fn is_siliconflow_public_endpoint(
    provider: ProviderType,
    base_url: Option<&str>,
) -> bool {
    endpoint_matches(
        provider,
        base_url,
        &["api.siliconflow.cn", "api.siliconflow.com"],
        &["/v1"],
    )
}

pub(super) fn is_zhipu_model_api_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    provider == ProviderType::Zhipu
        && endpoint_matches(
            provider,
            base_url,
            &["open.bigmodel.cn", "api.z.ai"],
            &["/api/paas/v4"],
        )
}

pub(super) fn is_azure_openai_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    let Some(url) = trusted_url(provider, base_url) else {
        return false;
    };
    url.host_str()
        .is_some_and(|host| host.ends_with(".openai.azure.com"))
        && url.path().starts_with("/openai/")
}

pub(super) fn is_alibaba_chat_endpoint(provider: ProviderType, base_url: Option<&str>) -> bool {
    if !matches!(
        provider,
        ProviderType::Qwen | ProviderType::AlibabaModelStudio
    ) {
        return false;
    }
    let Some(url) = trusted_url(provider, base_url) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default();
    path_is(&url, &["/compatible-mode/v1"])
        && (matches!(
            host,
            "dashscope.aliyuncs.com"
                | "dashscope-intl.aliyuncs.com"
                | "dashscope-us.aliyuncs.com"
                | "token-plan.cn-beijing.maas.aliyuncs.com"
                | "token-plan.ap-southeast-1.maas.aliyuncs.com"
        ) || host.ends_with(".maas.aliyuncs.com"))
}

pub(super) fn is_alibaba_coding_chat_endpoint(
    provider: ProviderType,
    base_url: Option<&str>,
) -> bool {
    endpoint_matches(
        provider,
        base_url,
        &[
            "coding.dashscope.aliyuncs.com",
            "coding-intl.dashscope.aliyuncs.com",
        ],
        &["/v1"],
    )
}

pub(super) fn endpoint_id(provider: ProviderType, base_url: Option<&str>) -> String {
    let endpoint = base_url.unwrap_or_else(|| default_endpoint(provider));
    // Local servers can sit behind case-sensitive reverse-proxy paths.
    if matches!(provider, ProviderType::Strata | ProviderType::Ollama) {
        return custom_endpoint_id(endpoint.trim().trim_end_matches('/'));
    }
    let normalized = endpoint.trim().trim_end_matches('/').to_ascii_lowercase();
    if normalized.is_empty() {
        return format!("{}-default", provider_id(provider));
    }
    let Some(url) = trusted_url(provider, base_url) else {
        return custom_endpoint_id(&normalized);
    };
    let host = url.host_str().unwrap_or_default();
    let known = match host {
        "api.openai.com" if path_is(&url, &["/v1"]) => Some("openai-public"),
        "api.x.ai" if path_is(&url, &["/v1"]) => Some("xai-public"),
        "api.grok.com" if path_is(&url, &["/v1"]) => Some("grok-public"),
        "api.minimax.io" if path_is(&url, &["/v1"]) => Some("minimax-public"),
        "api-us.minimax.io" if path_is(&url, &["/v1"]) => Some("minimax-us"),
        "api.xiaomimimo.com" if path_is(&url, &["/v1"]) => Some("mimo-public"),
        "api.mistral.ai" if path_is(&url, &["/v1"]) => Some("mistral-public"),
        "api.baichuan-ai.com" if path_is(&url, &["/v1"]) => Some("baichuan-public"),
        "api.meta.ai" if path_is(&url, &["/v1"]) => Some("meta-model-api-public"),
        "openrouter.ai" if path_is(&url, &["/api/v1"]) => Some("openrouter-public"),
        "ai-gateway.vercel.sh" if path_is(&url, &["/v1"]) => Some("vercel-ai-gateway"),
        "api.qnaigc.com" if path_is(&url, &["/v1"]) => Some("qiniu-ai"),
        "inference.baseten.co" if path_is(&url, &["/v1"]) => Some("baseten"),
        "inference.verda.com" if path_is(&url, &["/v1"]) => Some("verda"),
        "api.friendli.ai" if path_is(&url, &["/serverless/v1"]) => Some("friendli"),
        "zenmux.ai" if path_is(&url, &["/api/v1"]) => Some("zenmux"),
        "tokenhub.tencentmaas.com" if path_is(&url, &["/v1"]) => Some("tencent-tokenhub-cn"),
        "tokenhub-intl.tencentmaas.com" if path_is(&url, &["/v1"]) => {
            Some("tencent-tokenhub-cn-sg")
        }
        "tokenhub-intl.tencentcloudmaas.com" if path_is(&url, &["/v1"]) => {
            Some("tencent-tokenhub-intl")
        }
        "tokenhub.tencentmaas.com" if path_is(&url, &["/plan/v3"]) => Some("tencent-token-plan-cn"),
        "tokenhub-intl.tencentcloudmaas.com" if path_is(&url, &["/plan/v3"]) => {
            Some("tencent-token-plan-intl")
        }
        "ark.cn-beijing.volces.com" if path_is(&url, &["/api/coding/v3"]) => {
            Some("ark-coding-plan")
        }
        "ark.cn-beijing.volces.com" if path_is(&url, &["/api/plan/v3"]) => Some("ark-agent-plan"),
        "api.deepseek.com" if path_is(&url, &["", "/v1"]) => Some("deepseek-public"),
        "api.deepseek.com" if path_is(&url, &["/anthropic"]) => Some("deepseek-anthropic-public"),
        "api.moonshot.ai" | "api.moonshot.cn" if path_is(&url, &["/v1"]) => Some("moonshot-public"),
        "api.anthropic.com" if path_is(&url, &["/v1"]) => Some("anthropic-public"),
        "generativelanguage.googleapis.com" if path_is(&url, &["/v1beta"]) => Some("google-public"),
        "token-plan.cn-beijing.maas.aliyuncs.com" if path_is(&url, &["/compatible-mode/v1"]) => {
            Some("token-plan-cn")
        }
        "token-plan.ap-southeast-1.maas.aliyuncs.com"
            if path_is(&url, &["/compatible-mode/v1"]) =>
        {
            Some("token-plan-global")
        }
        "dashscope.aliyuncs.com" if path_is(&url, &["/compatible-mode/v1"]) => {
            Some("alibaba-cn-beijing")
        }
        "dashscope-intl.aliyuncs.com" if path_is(&url, &["/compatible-mode/v1"]) => {
            Some("qwencloud-global")
        }
        "dashscope-us.aliyuncs.com" if path_is(&url, &["/compatible-mode/v1"]) => {
            Some("alibaba-us-virginia")
        }
        "api.siliconflow.cn" if path_is(&url, &["/v1"]) => Some("siliconflow-public"),
        "api.siliconflow.com" if path_is(&url, &["/v1"]) => Some("siliconflow-international"),
        _ => None,
    };
    if let Some(known) = known {
        return known.to_string();
    }
    if host.ends_with(".maas.aliyuncs.com") && path_is(&url, &["/compatible-mode/v1"]) {
        let digest = blake3::hash(host.as_bytes()).to_hex();
        return format!("alibaba-workspace-{}", &digest[..12]);
    }
    custom_endpoint_id(&normalized)
}

fn custom_endpoint_id(normalized: &str) -> String {
    let digest = blake3::hash(normalized.as_bytes()).to_hex();
    format!("custom-{}", &digest[..16])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_identity_requires_the_canonical_security_boundary() {
        assert_eq!(
            endpoint_id(
                ProviderType::DeepSeek,
                Some("https://api.deepseek.com/anthropic")
            ),
            "deepseek-anthropic-public"
        );
        assert!(is_deepseek_anthropic_endpoint(
            ProviderType::DeepSeek,
            Some("https://api.deepseek.com/anthropic")
        ));
        assert_eq!(
            endpoint_id(ProviderType::OpenAi, Some("https://api.meta.ai/v1/")),
            "meta-model-api-public"
        );
        assert!(is_meta_model_api_endpoint(
            ProviderType::OpenAi,
            Some("https://api.meta.ai/v1")
        ));
        let us = Some("https://api-us.minimax.io/v1/");
        assert_eq!(endpoint_id(ProviderType::OpenAi, us), "minimax-us");
        assert_ne!(
            crate::provider_credentials::scope("open_ai", us),
            crate::provider_credentials::scope("open_ai", Some("https://api.minimax.io/v1"))
        );
        let grok = Some("https://api.grok.com/v1/");
        let legacy = Some("https://api.x.ai/v1");
        assert!(is_xai_public_endpoint(ProviderType::OpenAi, grok));
        assert_ne!(
            endpoint_id(ProviderType::OpenAi, grok),
            endpoint_id(ProviderType::OpenAi, legacy)
        );
        assert_ne!(
            crate::provider_credentials::scope("open_ai", grok),
            crate::provider_credentials::scope("open_ai", legacy)
        );
        assert_eq!(
            endpoint_id(
                ProviderType::Qwen,
                Some("https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1")
            ),
            "token-plan-cn"
        );
        assert_eq!(
            endpoint_id(
                ProviderType::Qwen,
                Some("https://token-plan.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1")
            ),
            "token-plan-global"
        );
        for endpoint in [
            "https://open.bigmodel.cn/api/paas/v4",
            "https://api.z.ai/api/paas/v4",
        ] {
            assert!(is_zhipu_model_api_endpoint(
                ProviderType::Zhipu,
                Some(endpoint)
            ));
        }
        for endpoint in [
            "http://dashscope.aliyuncs.com/compatible-mode/v1",
            "https://dashscope.aliyuncs.com:8443/compatible-mode/v1",
            "https://dashscope.aliyuncs.com/apps/anthropic",
        ] {
            assert!(
                endpoint_id(ProviderType::AlibabaModelStudio, Some(endpoint))
                    .starts_with("custom-")
            );
            assert!(!is_alibaba_chat_endpoint(
                ProviderType::AlibabaModelStudio,
                Some(endpoint)
            ));
        }
    }

    #[test]
    fn public_profiles_reject_familiar_hosts_with_modified_boundaries() {
        let cases: &[(ProviderType, &str, fn(ProviderType, Option<&str>) -> bool)] = &[
            (
                ProviderType::OpenAi,
                "https://api.openai.com/internal",
                is_openai_public_endpoint,
            ),
            (
                ProviderType::OpenAi,
                "https://api.x.ai/v2",
                is_xai_public_endpoint,
            ),
            (
                ProviderType::OpenAi,
                "https://api.grok.com/v1?tenant=other",
                is_xai_public_endpoint,
            ),
            (
                ProviderType::OpenAi,
                "http://api.minimax.io/v1",
                is_minimax_public_endpoint,
            ),
            (
                ProviderType::OpenAi,
                "https://api-us.minimax.io/anthropic",
                is_minimax_public_endpoint,
            ),
            (
                ProviderType::OpenAi,
                "https://api.mistral.ai:8443/v1",
                is_mistral_public_endpoint,
            ),
            (
                ProviderType::OpenAi,
                "https://api.meta.ai/v2",
                is_meta_model_api_endpoint,
            ),
            (
                ProviderType::OpenRouter,
                "https://openrouter.ai/v2",
                is_openrouter_public_endpoint,
            ),
            (
                ProviderType::DeepSeek,
                "https://api.deepseek.com:8443/v1",
                is_deepseek_public_endpoint,
            ),
            (
                ProviderType::DeepSeek,
                "http://api.deepseek.com/anthropic",
                is_deepseek_anthropic_endpoint,
            ),
            (
                ProviderType::Moonshot,
                "http://api.moonshot.ai/v1",
                is_moonshot_public_endpoint,
            ),
            (
                ProviderType::Anthropic,
                "https://api.anthropic.com/v2",
                is_anthropic_public_endpoint,
            ),
            (
                ProviderType::Google,
                "https://generativelanguage.googleapis.com:8443/v1beta",
                is_google_public_endpoint,
            ),
            (
                ProviderType::SiliconFlow,
                "https://api.siliconflow.cn/compatible-mode/v1",
                is_siliconflow_public_endpoint,
            ),
        ];
        for (provider, endpoint, predicate) in cases {
            assert!(!predicate(*provider, Some(endpoint)), "accepted {endpoint}");
            assert!(endpoint_id(*provider, Some(endpoint)).starts_with("custom-"));
        }
    }
}
