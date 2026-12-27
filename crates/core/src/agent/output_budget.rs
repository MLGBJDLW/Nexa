//! Provider-aware per-sample output budgeting with explicit provenance.

use super::*;

pub(super) const FALLBACK_AGENT_RESPONSE_TOKENS: u32 = 16_384;
pub(super) const FALLBACK_DEEPSEEK_RESPONSE_TOKENS: u32 = 32_768;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OutputBudgetAuthority {
    SavedExplicitOverride,
    VerifiedCatalogCapability,
    LocalContextCapacity,
    AutomaticFallbackReserve,
}

impl OutputBudgetAuthority {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::SavedExplicitOverride => "saved explicit per-request setting",
            Self::VerifiedCatalogCapability => "verified model catalog capability",
            Self::LocalContextCapacity => "local model context headroom",
            Self::AutomaticFallbackReserve => "unknown-model automatic fallback reserve",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct OutputBudgetPlan {
    pub(super) requested_tokens: u32,
    pub(super) effective_tokens: u32,
    pub(super) authority: OutputBudgetAuthority,
    pub(super) catalog_cap: Option<u32>,
    pub(super) context_cap: Option<u32>,
}

impl OutputBudgetPlan {
    /// The internal reserve is always concrete so context trimming can remain
    /// deterministic. Explicit limits, advertised output limits and the
    /// remaining space on a self-hosted route can constrain the wire request.
    pub(super) fn wire_max_tokens(self) -> Option<u32> {
        match self.authority {
            OutputBudgetAuthority::AutomaticFallbackReserve => None,
            OutputBudgetAuthority::SavedExplicitOverride
            | OutputBudgetAuthority::LocalContextCapacity
            | OutputBudgetAuthority::VerifiedCatalogCapability => Some(
                self.catalog_cap
                    .into_iter()
                    .chain(self.context_cap)
                    .fold(self.requested_tokens, u32::min),
            ),
        }
    }

    pub(super) fn wire_max_tokens_for_prompt(self, prompt_tokens: u32) -> Option<u32> {
        self.wire_max_tokens().map(|limit| {
            self.context_cap.map_or(limit, |capacity| {
                limit.min(
                    capacity
                        .saturating_sub(prompt_tokens)
                        .saturating_sub(crate::conversation::memory::context_safety_buffer(
                            capacity,
                        ))
                        .max(1),
                )
            })
        })
    }

    /// A short action can lower an automatic wire ceiling, never create one
    /// or change the reserve used to admit the prompt and the final answer.
    pub(super) fn wire_max_tokens_for_step(
        self,
        prompt_tokens: u32,
        tool_limit: Option<u32>,
    ) -> Option<u32> {
        let wire = self.wire_max_tokens_for_prompt(prompt_tokens);
        match (self.authority, wire, tool_limit) {
            (OutputBudgetAuthority::VerifiedCatalogCapability, Some(max), Some(limit)) => {
                Some(max.min(limit))
            }
            _ => wire,
        }
    }

    pub(super) fn diagnostic(self) -> String {
        format!(
            "per-request output budget: requested={}, effective_reserve={}, wire_max={:?}, authority={}, catalog_cap={:?}, context_cap={:?}",
            self.requested_tokens,
            self.effective_tokens,
            self.wire_max_tokens(),
            self.authority.label(),
            self.catalog_cap,
            self.context_cap,
        )
    }
}

fn is_deepseek_model_family(model: &str) -> bool {
    model.trim().to_ascii_lowercase().split('/').any(|segment| {
        segment == "deepseek"
            || segment.starts_with("deepseek-")
            || segment.starts_with("deepseek_")
            || segment.starts_with("deepseek.")
    })
}

impl AgentConfig {
    pub(crate) fn apply_live_model_limits(
        &mut self,
        limits: crate::llm::model_contract::ResolvedCatalogLimits,
    ) {
        if let Some(resolution) = limits.context_window(self.context_window) {
            self.context_window_resolution = Some(resolution);
        }
        self.resolved_catalog_limits = Some(limits);
        self.catalog_limits_authoritative = Some(true);
    }

    /// Resolve one physical provider sample. This is not a turn, tool-round,
    /// continuation, or cumulative run budget. Explicit saved configuration
    /// remains authoritative; automatic reserves are model-aware and every
    /// result is clamped only by verified catalog/context capacity.
    pub(super) fn resolved_output_budget(&self, model: &str) -> OutputBudgetPlan {
        // A familiar model alias is not sufficient authority on an edited or
        // private endpoint. The host deliberately marks those routes as
        // provider-managed; borrowing the public catalog's output/context
        // limits could make the custom server reject the request outright.
        // `None` retains the legacy in-process/test path where no endpoint
        // resolution was supplied, while a resolved route must be catalog
        // authoritative before global catalog limits participate.
        let catalog_is_route_authoritative =
            self.catalog_limits_authoritative.unwrap_or_else(|| {
                self.context_window_resolution.is_none_or(|resolution| {
                    resolution.authority
                        == crate::conversation::memory::ContextWindowAuthority::Catalog
                })
            });
        let catalog_limits = catalog_is_route_authoritative
            .then(|| {
                self.resolved_catalog_limits
                    .as_ref()
                    .filter(|limits| limits.matches(self.provider_type, model))
                    .map(|limits| limits.limits.clone())
                    .or_else(|| {
                        self.provider_type.and_then(|provider| {
                            crate::provider_catalog::model_limits_from_catalog(provider, model)
                        })
                    })
            })
            .flatten();
        let catalog_cap = catalog_limits
            .as_ref()
            .and_then(|limits| limits.max_output_tokens)
            .and_then(|tokens| u32::try_from(tokens).ok());
        let context_cap = self
            .context_window_resolution
            .and_then(|resolution| resolution.capacity_tokens)
            .or(self.context_window)
            .or_else(|| {
                catalog_limits
                    .as_ref()
                    .and_then(|limits| limits.context_tokens)
                    .and_then(|tokens| u32::try_from(tokens).ok())
            })
            .map(|capacity| capacity.max(1));
        self.output_budget_for_limits(model, catalog_cap, context_cap)
    }

    pub(super) fn output_budget_for_limits(
        &self,
        model: &str,
        catalog_cap: Option<u32>,
        context_cap: Option<u32>,
    ) -> OutputBudgetPlan {
        let automatic = self.max_tokens.is_none();
        let fallback = if self.provider_type == Some(ProviderType::DeepSeek)
            || is_deepseek_model_family(model)
        {
            FALLBACK_DEEPSEEK_RESPONSE_TOKENS
        } else {
            FALLBACK_AGENT_RESPONSE_TOKENS
        };
        let local = self
            .provider_type
            .is_some_and(|kind| kind.is_local_runtime() || kind == ProviderType::Custom);
        let (requested_tokens, authority) = match (self.max_tokens, catalog_cap, context_cap) {
            (Some(explicit), _, _) => (explicit, OutputBudgetAuthority::SavedExplicitOverride),
            (None, Some(catalog), _) => (catalog, OutputBudgetAuthority::VerifiedCatalogCapability),
            (None, None, Some(capacity)) if local => {
                (capacity, OutputBudgetAuthority::LocalContextCapacity)
            }
            _ => (fallback, OutputBudgetAuthority::AutomaticFallbackReserve),
        };
        // Reserve space before prompt construction without turning the local
        // input/output allocation into a provider output ceiling. The wire
        // limit uses the actual prompt headroom once that prompt exists.
        let reserve_cap = context_cap.map(|capacity| {
            if automatic {
                capacity.saturating_div(2).max(1)
            } else {
                capacity
            }
        });
        // Catalog output capacity is a ceiling, not space every ordinary
        // agent step will consume. Reserving all 384K/1M output tokens here
        // would compact a million-token conversation around its midpoint.
        // Keep the full verified wire ceiling, then clamp it to the actual
        // prompt headroom at dispatch. Explicit user budgets still reserve
        // the requested output in full.
        let reserve_target = if automatic {
            fallback.min(requested_tokens)
        } else {
            requested_tokens
        };
        let effective_tokens = catalog_cap
            .into_iter()
            .chain(reserve_cap)
            .fold(reserve_target, u32::min);

        OutputBudgetPlan {
            requested_tokens,
            effective_tokens,
            authority,
            catalog_cap,
            context_cap,
        }
    }

    pub fn resolved_max_response_tokens(&self, model: &str) -> u32 {
        self.resolved_output_budget(model).effective_tokens
    }

    pub fn resolved_response_token_limit(&self, model: &str) -> u32 {
        let plan = self.resolved_output_budget(model);
        plan.wire_max_tokens().unwrap_or(plan.effective_tokens)
    }
}

#[cfg(test)]
mod route_limit_tests {
    use super::*;

    #[test]
    fn account_catalog_limits_drive_budgeting_and_preserve_explicit_context() {
        let provider = crate::llm::create_provider(crate::llm::ProviderConfig {
            provider_type: ProviderType::GithubCopilotApi,
            api_key: Some("fixture-account".into()),
            base_url: None,
            org_id: None,
            timeout_secs: None,
            streaming: Default::default(),
        })
        .unwrap();
        let mut executor = AgentExecutor::new(
            provider,
            ToolRegistry::new(),
            AgentConfig {
                provider_type: Some(ProviderType::GithubCopilotApi),
                model: Some("account-model".into()),
                catalog_limits_authoritative: Some(false),
                ..Default::default()
            },
        );
        let limits = crate::llm::model_contract::ResolvedCatalogLimits {
            model_id: "account-model".into(),
            provider_type: ProviderType::GithubCopilotApi,
            endpoint_id: "account-endpoint".into(),
            limits: crate::model_catalog::ModelLimits {
                context_tokens: Some(200_000),
                max_output_tokens: Some(64_000),
                ..Default::default()
            },
        };
        executor.config.apply_live_model_limits(limits.clone());
        assert_eq!(
            executor
                .context_window_resolution()
                .unwrap()
                .capacity_tokens,
            Some(200_000)
        );
        let plan = executor.resolved_output_budget("account-model");
        assert_eq!(plan.catalog_cap, Some(64_000));
        assert_eq!(plan.wire_max_tokens_for_prompt(170_000), Some(22_000));
        executor.config.context_window = Some(100_000);
        executor.config.apply_live_model_limits(limits);
        assert_eq!(
            executor
                .context_window_resolution()
                .unwrap()
                .capacity_tokens,
            Some(100_000)
        );
        assert_eq!(
            executor.resolved_output_budget("account-model").context_cap,
            Some(100_000)
        );
    }

    #[test]
    fn changing_model_or_provider_does_not_reuse_cached_route_limits() {
        let mut config = AgentConfig {
            provider_type: Some(ProviderType::Moonshot),
            catalog_limits_authoritative: Some(true),
            resolved_catalog_limits: Some(crate::llm::model_contract::ResolvedCatalogLimits {
                model_id: "fixture-original".into(),
                provider_type: ProviderType::Moonshot,
                endpoint_id: "fixture-endpoint".into(),
                limits: crate::model_catalog::ModelLimits {
                    max_output_tokens: Some(7),
                    ..Default::default()
                },
            }),
            ..Default::default()
        };
        assert_eq!(
            config
                .resolved_output_budget("fixture-original")
                .catalog_cap,
            Some(7)
        );
        assert_eq!(
            config.resolved_output_budget("fixture-next").catalog_cap,
            None
        );
        config.provider_type = Some(ProviderType::OpenAi);
        assert_eq!(
            config
                .resolved_output_budget("fixture-original")
                .catalog_cap,
            None
        );
    }
}
