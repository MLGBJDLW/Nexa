//! User context preferences, scoped to the exact provider endpoint and model.
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::{db::Database, error::CoreError};

pub const DEFAULT_COMPACT_PERCENT: u8 = 90;
pub const SEAMLESS_COMPACT_PERCENT: u8 = 80;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModelContextPolicy {
    pub context_window: Option<u32>,
    pub auto_compact_percent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_reasoning_effort: Option<String>,
}

impl ModelContextPolicy {
    pub fn reasoning_fallback(
        &self,
        provider: crate::llm::ProviderType,
        base_url: Option<&str>,
        model: &str,
    ) -> Option<crate::llm::ReasoningEffort> {
        let value = self.manual_reasoning_effort.as_ref()?;
        provider
            .accepts_native_efforts()
            .then(|| crate::llm::ReasoningEffort::Manual {
                provider,
                endpoint_id: crate::model_catalog::resolve_or_derive_endpoint_id(
                    "text",
                    crate::provider_registry::canonical_provider_key(provider),
                    base_url,
                ),
                model: model.to_owned(),
                value: value.clone(),
            })
    }

    pub fn compact_percent(&self) -> u8 {
        self.auto_compact_percent
            .unwrap_or(DEFAULT_COMPACT_PERCENT)
            .clamp(60, 95)
    }

    pub fn validate(&self, model_limit: Option<u32>) -> Result<(), CoreError> {
        if self.manual_reasoning_effort.as_ref().is_some_and(|v| {
            v.trim().is_empty() || v.len() > 512 || v.chars().any(char::is_control)
        }) {
            return Err(CoreError::InvalidInput(
                "Enter a nonempty thinking setting of at most 512 bytes.".into(),
            ));
        }
        if self
            .context_tier
            .as_deref()
            .is_some_and(|tier| !matches!(tier, "default" | "long_context"))
        {
            return Err(CoreError::InvalidInput(
                "Unknown native context tier".into(),
            ));
        }
        if self.context_tier.is_some()
            && (self.context_window.is_some() || self.auto_compact_percent.is_some())
        {
            return Err(CoreError::InvalidInput(
                "Native context tiers cannot be combined with a local compaction policy".into(),
            ));
        }
        if self
            .auto_compact_percent
            .is_some_and(|value| !(60..=95).contains(&value))
        {
            return Err(CoreError::InvalidInput(
                "Auto-compaction must be between 60% and 95% of the input budget".into(),
            ));
        }
        if let Some(window) = self.context_window {
            if !(1_024..=16_777_216).contains(&window)
                || model_limit.is_some_and(|limit| window > limit)
            {
                return Err(CoreError::InvalidInput("Enter a context budget between 1024 tokens and the verified model limit (up to 16777216 tokens).".into()));
            }
        }
        Ok(())
    }
}

fn legacy_policy_key(provider: &str, base_url: Option<&str>, model: &str) -> String {
    let endpoint = crate::model_catalog::resolve_or_derive_endpoint_id("text", provider, base_url);
    format!(
        "model_context_policy_v1:{}",
        serde_json::json!([endpoint, model.trim().to_lowercase()])
    )
}

fn policy_key(provider: &str, base_url: Option<&str>, model: &str) -> String {
    if crate::provider_registry::provider_type_for_parts(provider, base_url)
        .accepts_native_efforts()
    {
        let endpoint =
            crate::model_catalog::resolve_or_derive_endpoint_id("text", provider, base_url);
        return format!(
            "model_context_policy_v2:{}",
            serde_json::json!([endpoint, model.trim()])
        );
    }
    legacy_policy_key(provider, base_url, model)
}

impl Database {
    pub fn load_model_context_policy(
        &self,
        provider: &str,
        base_url: Option<&str>,
        model: &str,
    ) -> Result<Option<ModelContextPolicy>, CoreError> {
        let conn = self.conn();
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='app_config')",
            [],
            |row| row.get(0),
        )?;
        if !exists {
            return Ok(None);
        }
        let value: Option<String> = conn
            .query_row(
                "SELECT value FROM app_config WHERE key IN (?1, ?2) ORDER BY key = ?1 DESC LIMIT 1",
                [
                    policy_key(provider, base_url, model),
                    legacy_policy_key(provider, base_url, model),
                ],
                |row| row.get(0),
            )
            .optional()?;
        value
            .map(|json| serde_json::from_str(&json).map_err(CoreError::from))
            .transpose()
    }

    pub fn save_model_context_policy(
        &self,
        provider: &str,
        base_url: Option<&str>,
        model: &str,
        policy: &ModelContextPolicy,
    ) -> Result<(), CoreError> {
        if model.trim().is_empty() {
            return Err(CoreError::InvalidInput("Select a model first".into()));
        }
        if policy.manual_reasoning_effort.is_some()
            && !crate::provider_registry::provider_type_for_parts(provider, base_url)
                .accepts_native_efforts()
        {
            return Err(CoreError::InvalidInput(
                "Manual thinking settings require a local or custom model connection.".into(),
            ));
        }
        if crate::external_agent::is_agent_runtime(provider) {
            if provider != "github_copilot"
                || policy.context_window.is_some()
                || policy.auto_compact_percent.is_some()
            {
                return Err(CoreError::InvalidInput("This runtime owns context and compaction; only Copilot's advertised context tiers can be selected".into()));
            }
        } else if policy.context_tier.is_some() {
            return Err(CoreError::InvalidInput(
                "Context tiers require the Copilot runtime".into(),
            ));
        }
        let model_limit = crate::provider_catalog::resolve_endpoint_model_context_window(
            provider, base_url, model, None,
        )
        .capacity_tokens;
        policy.validate(model_limit)?;
        let conn = self.conn();
        conn.execute_batch("CREATE TABLE IF NOT EXISTS app_config (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL, updated_at TEXT NOT NULL DEFAULT (datetime('now')))")?;
        conn.execute("INSERT INTO app_config (key,value,updated_at) VALUES (?1,?2,datetime('now')) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=excluded.updated_at", params![policy_key(provider, base_url, model), serde_json::to_string(policy)?])?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelContextPolicySnapshot {
    pub model: String,
    pub policy: ModelContextPolicy,
    pub model_limit: Option<u32>,
    pub effective_context_window: Option<u32>,
    pub context_authority: crate::conversation::memory::ContextWindowAuthority,
    pub response_token_limit: u32,
    pub response_reserve_target: u32,
    pub response_reserve_is_automatic: bool,
    pub response_reserve: u32,
    pub default_compact_percent: u8,
    pub max_compact_percent: u8,
    pub safety_reserve: u32,
    pub prompt_budget: Option<u32>,
    pub trigger_tokens: Option<u32>,
    pub managed_by_provider: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context_tiers: Vec<NativeContextTier>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeContextTier {
    pub id: String,
    pub prompt_token_limit: Option<u32>,
}

impl ModelContextPolicySnapshot {
    pub fn with_mode(mut self, mode: crate::context_history::ContextManagementMode) -> Self {
        if mode == crate::context_history::ContextManagementMode::Seamless {
            self.default_compact_percent = SEAMLESS_COMPACT_PERCENT;
            self.max_compact_percent = SEAMLESS_COMPACT_PERCENT;
            let percent = self.policy.compact_percent().min(SEAMLESS_COMPACT_PERCENT);
            self.trigger_tokens = self
                .prompt_budget
                .map(|budget| (u64::from(budget) * u64::from(percent) / 100) as u32);
        }
        self
    }
}

pub fn policy_snapshot(
    db: &Database,
    config: &crate::conversation::AgentConfig,
) -> Result<ModelContextPolicySnapshot, CoreError> {
    let policy = db
        .load_model_context_policy(&config.provider, config.base_url.as_deref(), &config.model)?
        .unwrap_or(ModelContextPolicy {
            context_window: config
                .context_window
                .and_then(|value| u32::try_from(value).ok()),
            auto_compact_percent: None,
            context_tier: None,
            manual_reasoning_effort: None,
        });
    Ok(project_policy(config, policy, None))
}

pub fn project_policy(
    config: &crate::conversation::AgentConfig,
    policy: ModelContextPolicy,
    live: Option<crate::llm::model_contract::ResolvedCatalogLimits>,
) -> ModelContextPolicySnapshot {
    project_route_policy(
        &config.provider,
        config.base_url.as_deref(),
        &config.model,
        policy,
        live,
    )
}

pub fn project_route_policy(
    provider: &str,
    base_url: Option<&str>,
    model: &str,
    policy: ModelContextPolicy,
    live: Option<crate::llm::model_contract::ResolvedCatalogLimits>,
) -> ModelContextPolicySnapshot {
    let provider_type = crate::provider_registry::provider_type_for_parts(provider, base_url);
    let live = live.filter(|limits| {
        limits.matches(Some(provider_type), model)
            && limits.endpoint_id
                == crate::model_catalog::resolve_or_derive_endpoint_id(
                    "text",
                    crate::provider_registry::canonical_provider_key(provider_type),
                    base_url,
                )
    });
    let natural = live
        .as_ref()
        .and_then(|limits| limits.context_window(None))
        .unwrap_or_else(|| {
            crate::provider_catalog::resolve_endpoint_model_context_window(
                provider, base_url, model, None,
            )
        });
    let resolved = live
        .as_ref()
        .and_then(|limits| limits.context_window(policy.context_window))
        .unwrap_or_else(|| {
            crate::provider_catalog::resolve_endpoint_model_context_window(
                provider,
                base_url,
                model,
                policy.context_window,
            )
        });
    let mut agent = crate::agent::AgentConfig {
        // Chat/Plan retired saved per-request output caps. The UI projection
        // must use the same automatic reserve as the desktop executor, even
        // when an older profile still contains a non-null legacy value.
        max_tokens: None,
        provider_type: Some(provider_type),
        context_window_resolution: Some(natural),
        catalog_limits_authoritative: Some(
            crate::provider_catalog::endpoint_model_catalog_limits_are_authoritative(
                provider, base_url, model,
            ),
        ),
        resolved_catalog_limits: crate::llm::model_contract::resolve_configured_model_contract(
            provider_type,
            base_url,
            model,
        )
        .catalog_limits(),
        ..Default::default()
    };
    if let Some(limits) = live {
        agent.apply_live_model_limits(limits);
    }
    let response_token_limit = agent.resolved_response_token_limit(model);
    let response_reserve_target = agent.resolved_max_response_tokens(model);
    agent.context_window_resolution = Some(resolved);
    let response_reserve = agent.resolved_max_response_tokens(model);
    let safety_reserve = resolved
        .capacity_tokens
        .map(crate::conversation::memory::context_safety_buffer)
        .unwrap_or(0);
    let prompt_budget = resolved.capacity_tokens.map(|capacity| {
        capacity
            .saturating_sub(response_reserve)
            .saturating_sub(safety_reserve)
    });
    ModelContextPolicySnapshot {
        model: model.to_owned(),
        model_limit: natural.capacity_tokens,
        effective_context_window: resolved.capacity_tokens,
        context_authority: resolved.authority,
        response_token_limit,
        response_reserve_target,
        response_reserve_is_automatic: agent.max_tokens.is_none(),
        response_reserve,
        default_compact_percent: DEFAULT_COMPACT_PERCENT,
        max_compact_percent: 95,
        safety_reserve,
        prompt_budget,
        trigger_tokens: prompt_budget
            .map(|budget| (u64::from(budget) * u64::from(policy.compact_percent()) / 100) as u32),
        managed_by_provider: crate::external_agent::is_agent_runtime(provider),
        context_tiers: Vec::new(),
        policy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_distinguishes_output_capacity_from_planning_reserve() {
        let db = Database::open_memory().unwrap();
        let mut config: crate::conversation::AgentConfig =
            serde_json::from_value(serde_json::json!({
                "id":"test", "name":"DeepSeek", "provider":"deep_seek", "apiKey":"",
                "baseUrl":"https://api.deepseek.com", "model":"deepseek-flash", "isDefault":true,
                "createdAt":"", "updatedAt":""
            }))
            .unwrap();
        let automatic = policy_snapshot(&db, &config).unwrap();
        assert_eq!(automatic.model_limit, Some(1_048_576));
        assert_eq!(automatic.response_token_limit, 393_216);
        assert_eq!(automatic.response_reserve, 32_768);
        assert_eq!(automatic.trigger_tokens, Some(906_854));
        assert!(automatic.response_reserve_is_automatic);

        config.max_tokens = Some(120_000);
        let legacy = policy_snapshot(&db, &config).unwrap();
        assert_eq!(legacy.response_token_limit, automatic.response_token_limit);
        assert_eq!(legacy.response_reserve, automatic.response_reserve);
        assert!(legacy.response_reserve_is_automatic);
        assert_eq!(legacy.trigger_tokens, automatic.trigger_tokens);
    }

    #[test]
    fn model_policies_survive_reopen_and_never_cross_endpoints_or_models() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("context.db");
        let policy = ModelContextPolicy {
            context_window: Some(128_000),
            auto_compact_percent: Some(65),
            context_tier: None,
            manual_reasoning_effort: None,
        };
        {
            let db = Database::new(&path).unwrap();
            db.save_model_context_policy(
                "open_ai",
                Some("https://api.openai.com/v1"),
                "gpt-6-sol",
                &policy,
            )
            .unwrap();
        }
        let db = Database::new(&path).unwrap();
        assert_eq!(
            db.load_model_context_policy(
                "open_ai",
                Some("https://api.openai.com/v1/"),
                "gpt-6-sol"
            )
            .unwrap(),
            Some(policy)
        );
        assert!(db
            .load_model_context_policy("open_ai", Some("https://private.example/v1"), "gpt-6-sol")
            .unwrap()
            .is_none());
        assert!(db
            .load_model_context_policy("open_ai", None, "gpt-6-luna")
            .unwrap()
            .is_none());
        db.save_model_context_policy(
            "open_ai",
            Some("https://api.openai.com/v1"),
            "gpt-6-sol",
            &ModelContextPolicy::default(),
        )
        .unwrap();
        assert_eq!(
            db.load_model_context_policy("open_ai", Some("https://api.openai.com/v1"), "gpt-6-sol")
                .unwrap(),
            Some(ModelContextPolicy::default())
        );
    }

    #[test]
    fn local_context_policy_matches_the_exact_route_and_clamps_after_an_instance_reload() {
        use crate::llm::{model_contract::ResolvedCatalogLimits, ProviderType};
        let db = Database::open_memory().unwrap();
        let config: crate::conversation::AgentConfig = serde_json::from_value(serde_json::json!({
            "id":"case", "name":"remote", "provider":"ollama", "apiKey":"",
            "baseUrl":"https://models.example.test/team", "model":"Team/Assistant",
            "isDefault":true, "createdAt":"", "updatedAt":""
        }))
        .unwrap();
        let policy = ModelContextPolicy {
            context_window: Some(8192),
            manual_reasoning_effort: Some("Deep".into()),
            ..Default::default()
        };
        let url = config.base_url.as_deref();
        db.save_model_context_policy("ollama", url, &config.model, &policy)
            .unwrap();
        assert_eq!(
            db.load_model_context_policy("ollama", url, "team/assistant")
                .unwrap(),
            None
        );
        assert_eq!(
            db.load_model_context_policy("ollama", url, &config.model)
                .unwrap(),
            Some(policy.clone())
        );
        let mut limits = ResolvedCatalogLimits {
            provider_type: ProviderType::Ollama,
            model_id: config.model.clone(),
            endpoint_id: crate::model_catalog::resolve_or_derive_endpoint_id("text", "ollama", url),
            limits: crate::model_catalog::ModelLimits {
                context_tokens: Some(4096),
                ..Default::default()
            },
        };
        let snapshot = project_policy(&config, policy.clone(), Some(limits.clone()));
        assert_eq!(snapshot.effective_context_window, Some(4096));
        assert_eq!(snapshot.trigger_tokens, Some(1612));
        assert_eq!(
            snapshot.context_authority,
            crate::conversation::memory::ContextWindowAuthority::Catalog
        );
        let seamless = snapshot.with_mode(crate::context_history::ContextManagementMode::Seamless);
        assert_eq!(seamless.default_compact_percent, 80);
        assert_eq!(seamless.trigger_tokens, Some(1433));
        limits.endpoint_id = "other".into();
        let other = project_policy(&config, policy, Some(limits));
        assert_eq!(other.model_limit, None);
        assert_eq!(other.effective_context_window, Some(8192));
    }

    #[test]
    fn rejects_impossible_capacity_and_unsafe_thresholds() {
        assert!(ModelContextPolicy {
            context_window: Some(256_000),
            auto_compact_percent: None,
            context_tier: None,
            manual_reasoning_effort: None,
        }
        .validate(Some(128_000))
        .is_err());
        for percent in [0, 55, 59, 96, 100] {
            assert!(ModelContextPolicy {
                context_window: None,
                auto_compact_percent: Some(percent),
                context_tier: None,
                manual_reasoning_effort: None,
            }
            .validate(None)
            .is_err());
        }
    }
}
