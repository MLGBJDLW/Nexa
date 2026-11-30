//! Provider registry for key parsing and adapter selection.
//!
//! The provider catalog owns model metadata and capabilities. This registry
//! owns stable provider identifiers, aliases, and the adapter implementation
//! each provider should use.

use crate::llm::ProviderType;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderAdapterKind {
    OpenAiCompatible,
    Anthropic,
    Google,
    Bedrock,
    Ollama,
    Copilot,
}

#[derive(Debug, Clone, Copy)]
pub struct ProviderRegistryEntry {
    pub provider_type: ProviderType,
    pub canonical_key: &'static str,
    pub aliases: &'static [&'static str],
    pub adapter: ProviderAdapterKind,
}

const PROVIDER_REGISTRY: &[ProviderRegistryEntry] = &[
    ProviderRegistryEntry {
        provider_type: ProviderType::GithubCopilotApi,
        canonical_key: "github_copilot_api",
        aliases: &["github_copilot_api", "githubcopilotapi"],
        adapter: ProviderAdapterKind::Copilot,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::OpenAi,
        canonical_key: "open_ai",
        aliases: &["openai", "open_ai", "xai"],
        adapter: ProviderAdapterKind::OpenAiCompatible,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::OpenRouter,
        canonical_key: "openrouter",
        aliases: &["openrouter", "open_router"],
        adapter: ProviderAdapterKind::OpenAiCompatible,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::Anthropic,
        canonical_key: "anthropic",
        aliases: &["anthropic"],
        adapter: ProviderAdapterKind::Anthropic,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::Google,
        canonical_key: "google",
        aliases: &["google", "gemini"],
        adapter: ProviderAdapterKind::Google,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::Vertex,
        canonical_key: "vertex",
        aliases: &["vertex", "vertex_ai", "google_vertex"],
        adapter: ProviderAdapterKind::Google,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::Bedrock,
        canonical_key: "bedrock",
        aliases: &["bedrock", "amazon_bedrock", "aws_bedrock"],
        adapter: ProviderAdapterKind::Bedrock,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::DeepSeek,
        canonical_key: "deep_seek",
        aliases: &["deepseek", "deep_seek"],
        adapter: ProviderAdapterKind::OpenAiCompatible,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::Ollama,
        canonical_key: "ollama",
        aliases: &["ollama"],
        adapter: ProviderAdapterKind::Ollama,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::Strata,
        canonical_key: "strata",
        aliases: &[],
        adapter: ProviderAdapterKind::OpenAiCompatible,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::LmStudio,
        canonical_key: "lm_studio",
        aliases: &["lmstudio", "lm_studio"],
        adapter: ProviderAdapterKind::OpenAiCompatible,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::AzureOpenAi,
        canonical_key: "azure_open_ai",
        aliases: &["azure", "azure_openai", "azure_open_ai", "azureopenai"],
        adapter: ProviderAdapterKind::OpenAiCompatible,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::Zhipu,
        canonical_key: "zhipu",
        aliases: &["zhipu", "glm"],
        adapter: ProviderAdapterKind::OpenAiCompatible,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::Moonshot,
        canonical_key: "moonshot",
        aliases: &["moonshot", "kimi"],
        adapter: ProviderAdapterKind::OpenAiCompatible,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::Qwen,
        canonical_key: "qwen",
        aliases: &["qwen", "tongyi"],
        adapter: ProviderAdapterKind::OpenAiCompatible,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::AlibabaModelStudio,
        canonical_key: "alibaba_model_studio",
        aliases: &[
            "alibaba",
            "alibaba_cloud",
            "alibaba_model_studio",
            "dashscope",
        ],
        adapter: ProviderAdapterKind::OpenAiCompatible,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::SiliconFlow,
        canonical_key: "siliconflow",
        aliases: &["siliconflow", "silicon_flow"],
        adapter: ProviderAdapterKind::OpenAiCompatible,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::Doubao,
        canonical_key: "doubao",
        aliases: &["doubao"],
        adapter: ProviderAdapterKind::OpenAiCompatible,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::Yi,
        canonical_key: "yi",
        aliases: &["yi", "lingyiwanwu"],
        adapter: ProviderAdapterKind::OpenAiCompatible,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::Baichuan,
        canonical_key: "baichuan",
        aliases: &["baichuan"],
        adapter: ProviderAdapterKind::OpenAiCompatible,
    },
    ProviderRegistryEntry {
        provider_type: ProviderType::Custom,
        canonical_key: "custom",
        aliases: &["custom"],
        adapter: ProviderAdapterKind::OpenAiCompatible,
    },
];

pub fn provider_registry_entries() -> &'static [ProviderRegistryEntry] {
    PROVIDER_REGISTRY
}

pub fn canonical_provider_key(provider_type: ProviderType) -> &'static str {
    PROVIDER_REGISTRY
        .iter()
        .find(|entry| entry.provider_type == provider_type)
        .map_or("custom", |entry| entry.canonical_key)
}

pub fn provider_type_from_key(key: &str) -> Option<ProviderType> {
    let normalized = normalize_provider_key(key);
    PROVIDER_REGISTRY
        .iter()
        .find(|entry| {
            entry.canonical_key == normalized
                || entry.aliases.iter().any(|alias| *alias == normalized)
        })
        .map(|entry| entry.provider_type)
}

pub fn provider_type_for_parts(provider_key: &str, base_url: Option<&str>) -> ProviderType {
    let normalized_base_url = crate::model_catalog::normalize_endpoint_url(base_url);
    if !normalized_base_url.is_empty() {
        // The preset reader owns exact documented URL aliases as well as
        // defaults. Resolve those aliases before wire capabilities consume the
        // saved type; a custom label does not change a known public route.
        if let Some(provider) = crate::provider_catalog::provider_for_preset_endpoint(base_url)
            .and_then(provider_type_from_key)
        {
            // Port 8080 also serves llama.cpp and other local runtimes. A Strata
            // preset cannot identify which program owns an existing connection.
            if provider == ProviderType::Strata {
                return provider_type_from_key(provider_key).unwrap_or(ProviderType::Custom);
            }
            return provider;
        }
        if let Ok(catalog) = crate::model_catalog::builtin_catalog() {
            let exact_endpoints = catalog
                .endpoints
                .iter()
                .filter(|endpoint| {
                    crate::model_catalog::normalize_endpoint_url(Some(&endpoint.base_url_template))
                        == normalized_base_url
                })
                .collect::<Vec<_>>();
            let matches = exact_endpoints
                .into_iter()
                .filter_map(|endpoint| provider_type_from_key(&endpoint.provider_id))
                .fold(Vec::new(), |mut matches, provider_type| {
                    if !matches.contains(&provider_type) {
                        matches.push(provider_type);
                    }
                    matches
                });
            if matches.len() == 1 {
                return matches[0];
            }
        }
    }
    provider_type_from_key(provider_key).unwrap_or(ProviderType::Custom)
}

pub fn provider_adapter_for_type(provider_type: ProviderType) -> ProviderAdapterKind {
    PROVIDER_REGISTRY
        .iter()
        .find(|entry| entry.provider_type == provider_type)
        .map(|entry| entry.adapter)
        .unwrap_or(ProviderAdapterKind::OpenAiCompatible)
}

fn normalize_provider_key(provider: &str) -> String {
    provider.trim().to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moonshot_public_aliases_resolve_before_wire_capabilities() {
        use crate::llm::reasoning_profile::{resolve_reasoning_profile, ReasoningApiStyle};

        for saved in ["custom", "open_ai", "moonshot"] {
            for endpoint in ["https://api.moonshot.ai/v1", "https://api.moonshot.cn/v1/"] {
                let provider = provider_type_for_parts(saved, Some(endpoint));
                assert_eq!(provider, ProviderType::Moonshot, "{saved}: {endpoint}");
                let profile = resolve_reasoning_profile(
                    provider,
                    Some(endpoint),
                    ReasoningApiStyle::OpenAiChatCompletions,
                    "kimi-k3",
                );
                assert!(profile.preserve_reasoning_history, "{saved}: {endpoint}");
            }
        }
        for endpoint in [
            "http://api.moonshot.cn/v1",
            "https://api.moonshot.cn:8443/v1",
            "https://api.moonshot.cn/v1?tenant=other",
            "https://api.moonshot.cn.evil.example/v1",
            "https://api.moonshot.cn/private/v1",
        ] {
            assert_eq!(
                provider_type_for_parts("custom", Some(endpoint)),
                ProviderType::Custom,
                "{endpoint} is not a public route",
            );
        }
    }

    #[test]
    fn registry_maps_keys_aliases_and_adapters() {
        assert_eq!(
            provider_type_from_key("open_ai"),
            Some(ProviderType::OpenAi)
        );
        assert_eq!(provider_type_from_key("xai"), Some(ProviderType::OpenAi));
        assert_eq!(provider_type_from_key("gemini"), Some(ProviderType::Google));
        assert_eq!(
            provider_type_for_parts("custom", Some("https://api.deepseek.com")),
            ProviderType::DeepSeek
        );
        assert_eq!(
            provider_type_for_parts("open_ai", Some("https://api.deepseek.com")),
            ProviderType::DeepSeek
        );
        assert_eq!(
            provider_type_for_parts("open_ai", Some("https://api.deepseek.com/v1")),
            ProviderType::DeepSeek
        );
        assert_eq!(
            provider_type_from_key("open_router"),
            Some(ProviderType::OpenRouter)
        );
        assert_eq!(
            provider_type_for_parts("custom", Some("https://openrouter.ai/api/v1")),
            ProviderType::OpenRouter
        );
        assert_eq!(
            provider_type_for_parts("open_ai", Some("https://openrouter.ai/api/v1")),
            ProviderType::OpenRouter
        );
        assert_eq!(
            provider_adapter_for_type(ProviderType::Qwen),
            ProviderAdapterKind::OpenAiCompatible
        );
        assert_eq!(
            provider_type_for_parts("custom", Some("https://api.siliconflow.cn/v1")),
            ProviderType::SiliconFlow
        );
        assert_eq!(
            provider_type_for_parts(
                "custom",
                Some("https://dashscope.aliyuncs.com/compatible-mode/v1")
            ),
            ProviderType::AlibabaModelStudio
        );
        assert_eq!(
            provider_type_for_parts(
                "qwen",
                Some("https://dashscope.aliyuncs.com/compatible-mode/v1")
            ),
            ProviderType::AlibabaModelStudio
        );
        assert_eq!(
            provider_type_for_parts(
                "qwen",
                Some("https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1")
            ),
            ProviderType::Qwen
        );
        for endpoint in [
            "http://api.deepseek.com",
            "https://api.deepseek.com:8443",
            "https://api.deepseek.com/v1?tenant=other",
            "https://api.deepseek.com.evil.example/v1",
            "https://api.deepseek.com//v1",
            "https://api.deepseek.com/V1",
        ] {
            assert_eq!(
                provider_type_for_parts("custom", Some(endpoint)),
                ProviderType::Custom,
                "{endpoint} must not inherit a trusted provider adapter"
            );
        }
        assert_eq!(
            provider_adapter_for_type(ProviderType::Anthropic),
            ProviderAdapterKind::Anthropic
        );
    }
}
