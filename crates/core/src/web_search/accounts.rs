//! Resolve saved web-search accounts for the selected provider and exact destination.
//! Keep the key in the native credential store until the request or a status check.
use crate::{
    app_settings::{
        WebSearchConfig, WebSearchCustomProviderPreset as Preset, WebSearchProviderMode,
    },
    connection_sync::SharedModelConnection,
    llm::native_search::SearchExecutionMode,
};

pub fn connection_endpoint(preset: Preset, provider: &str, base: Option<&str>) -> Option<String> {
    if !matches!(preset, Preset::Deepseek | Preset::Bailian)
        || crate::provider_registry::provider_type_from_key(provider).is_none()
        || crate::external_agent::is_agent_runtime(provider)
        || matches!(provider, "bedrock" | "vertex" | "github_copilot_api")
    {
        return None;
    }
    crate::provider_credentials::feature_endpoint(
        provider,
        base,
        "webSearch",
        preset.as_str(),
        &preset.default_base_url()?,
    )
}

pub(crate) fn bind_connection(
    config: &mut WebSearchConfig,
    preset: Preset,
    id: &str,
    endpoint: String,
) {
    let mut provider = config
        .custom_providers
        .iter()
        .find(|p| p.preset == preset)
        .cloned()
        .unwrap_or_else(|| {
            WebSearchConfig::default()
                .custom_providers
                .into_iter()
                .find(|p| p.preset == preset)
                .expect("bundled web search preset")
        });
    provider.connection_id = Some(id.into());
    provider.api_key.clear();
    provider.base_url = Some(endpoint);
    provider.enabled = true;
    provider.priority = 0;
    config.custom_providers.retain(|p| p.preset != preset);
    config.custom_providers.insert(0, provider);
    config.provider_mode = WebSearchProviderMode::CustomFirst;
    config.execution_mode = SearchExecutionMode::NexaRouter;
}

/// Phone hosts resolve the ID through AndroidKeyStore, including when the
/// scheduler runs without an Activity. Desktop uses the database by default.
#[async_trait::async_trait]
pub trait AccountKeys: Send + Sync {
    async fn get_connection(&self, id: &str) -> Option<SharedModelConnection>;
}

pub async fn resolve_bound_keys(
    config: &mut WebSearchConfig,
    db: &crate::db::Database,
    phone: Option<&dyn AccountKeys>,
) {
    for p in &mut config.custom_providers {
        let Some(id) = &p.connection_id else { continue };
        p.api_key.clear();
        let Some(endpoint) = p.effective_base_url() else {
            continue;
        };
        let matches = |account_id: &str, provider: &str, base: Option<&str>| {
            account_id == id
                && connection_endpoint(p.preset, provider, base).as_deref()
                    == Some(endpoint.as_str())
        };
        let key = match phone {
            Some(store) => store
                .get_connection(id)
                .await
                .filter(|a| matches(&a.id, &a.provider, a.base_url.as_deref()))
                .map(|a| a.api_key),
            None => db
                .get_agent_config(id)
                .ok()
                .filter(|a| matches(&a.id, &a.provider, a.base_url.as_deref()))
                .map(|a| a.api_key),
        };
        p.api_key = key.unwrap_or_default();
    }
}
