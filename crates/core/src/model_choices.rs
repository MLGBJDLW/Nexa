//! Credential-free picker projections for every host; providers own discovery.
use crate::{
    error::CoreError,
    llm::{create_provider, ProviderConfig},
    provider_catalog::{
        build_effective_model_catalog, retired_model_for_endpoint, ProviderModelCatalogSnapshot,
        ReasoningCapability,
    },
};
use serde::Serialize;
use std::time::Duration;

/// Probe the selected model with the same minimal request on every host.
pub fn connection_probe_request(
    model: &str,
    provider: crate::llm::ProviderType,
) -> crate::llm::CompletionRequest {
    use crate::llm::{CompletionRequest, Message, Role};
    CompletionRequest {
        model: model.trim().to_owned(),
        messages: vec![Message::text(Role::User, "Reply with exactly: OK")],
        temperature: Some(0.0),
        max_tokens: Some(8),
        provider_type: Some(provider),
        ..Default::default()
    }
}

/// A completed chat already verifies this model. Listing can be disabled on
/// a proxy independently of inference and of the selected model's access.
pub async fn catalog_after_connection_probe(
    provider: &dyn crate::llm::LlmProvider,
    provider_key: &str,
    base_url: Option<&str>,
    model: &str,
) -> crate::provider_catalog::ProviderModelCatalogSnapshot {
    let now = chrono::Utc::now().to_rfc3339();
    let discovered = match provider.discover_picker_catalog(Some(model)).await {
        Ok(Some(snapshot)) => Ok(Some(snapshot)),
        Ok(None) => provider.list_models().await.map(|ids| {
            Some(build_effective_model_catalog(
                provider_key,
                base_url,
                Some(ids),
                Some(model),
                &now,
            ))
        }),
        Err(error) => Err(error),
    };
    let mut catalog = discovered
        .unwrap_or_else(|error| {
            tracing::warn!(
                "Connection probe succeeded but model discovery failed for {provider_key}: {error}"
            );
            None
        })
        .unwrap_or_else(|| {
            build_effective_model_catalog(provider_key, base_url, None, Some(model), &now)
        });
    if !catalog.models.iter().any(|entry| entry.id == model)
        && !catalog
            .tombstones
            .iter()
            .any(|entry| entry.matches_id_or_alias(model))
    {
        let verified = build_effective_model_catalog(
            provider_key,
            base_url,
            Some(vec![model.into()]),
            Some(model),
            &now,
        );
        catalog.models.extend(
            verified
                .models
                .into_iter()
                .filter(|entry| entry.id == model),
        );
        if !catalog
            .descriptors
            .iter()
            .any(|entry| entry.matches_id_or_alias(model))
        {
            catalog.descriptors.extend(
                verified
                    .descriptors
                    .into_iter()
                    .filter(|entry| entry.matches_id_or_alias(model)),
            );
        }
    }
    if let Some(descriptor) = catalog
        .descriptors
        .iter_mut()
        .find(|row| row.matches_id_or_alias(model))
    {
        descriptor.available_to_credential = Some(true);
    }
    catalog.capability_probe_succeeded = true;
    catalog
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelChoice {
    pub id: String,
    pub name: String,
    pub reasoning: Option<ReasoningCapability>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub service_tiers: Vec<crate::model_catalog::ServiceTier>,
    pub vision: Option<bool>,
    pub available: bool,
    pub replacement_model_id: Option<String>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelChoices {
    pub connection_id: String,
    /// ACP and Ollama may expose controls only for the selected model.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub model_scoped_options: bool,
    pub models: Vec<ModelChoice>,
    pub discovery_succeeded: bool,
    pub error: Option<&'static str>,
}
impl ModelChoices {
    pub fn retain_selected(mut self, provider: &str, base_url: Option<&str>, model: &str) -> Self {
        if !self.models.iter().any(|item| item.id == model) {
            let retired = retired_model_for_endpoint(provider, base_url, model);
            self.models.insert(
                0,
                ModelChoice {
                    id: model.into(),
                    name: model.into(),
                    reasoning: None,
                    service_tiers: Vec::new(),
                    vision: None,
                    available: retired.is_none(),
                    replacement_model_id: retired.and_then(|item| item.replacement_model_id),
                },
            );
        }
        self
    }
}

fn retain_installed_ollama_models(snapshot: &mut ProviderModelCatalogSnapshot) {
    // Settings displays unavailable presets with disabled badges. The chat
    // picker offers only installed tags, plus the saved choice retained below.
    if snapshot.provider != "ollama" || !snapshot.live_discovery_succeeded {
        return;
    }
    let unavailable: std::collections::HashSet<_> = snapshot
        .descriptors
        .iter()
        .filter(|row| row.available_to_credential == Some(false))
        .map(|row| row.id.as_str())
        .collect();
    snapshot
        .models
        .retain(|row| !unavailable.contains(row.id.as_str()));
}

pub async fn cloud_model_choices(
    connection_id: String,
    provider_key: &str,
    selected_model: &str,
    config: ProviderConfig,
) -> Result<ModelChoices, CoreError> {
    let base_url = config.base_url.clone();
    let model_scoped = config.provider_type == crate::llm::ProviderType::Ollama;
    let provider = create_provider(config)?;
    // A rich snapshot already includes discovery: avoid another network request
    // and two consecutive timeout windows on a slow mobile connection.
    let discovered = tokio::time::timeout(Duration::from_secs(12), async {
        if let Some(snapshot) = provider
            .discover_picker_catalog(model_scoped.then_some(selected_model))
            .await?
        {
            return Ok::<_, CoreError>(snapshot);
        }
        let live = provider.list_models().await?;
        Ok(build_effective_model_catalog(
            provider_key,
            base_url.as_deref(),
            Some(live),
            None,
            chrono::Utc::now().to_rfc3339(),
        ))
    })
    .await
    .ok()
    .and_then(Result::ok);
    let succeeded = discovered
        .as_ref()
        .is_some_and(|snapshot| snapshot.live_discovery_succeeded);
    let retirement = crate::provider_catalog::ModelRetirementPolicy::for_endpoint(
        provider_key,
        base_url.as_deref(),
    );
    let mut snapshot = discovered.unwrap_or_else(|| {
        build_effective_model_catalog(
            provider_key,
            base_url.as_deref(),
            None,
            None,
            chrono::Utc::now().to_rfc3339(),
        )
    });
    retain_installed_ollama_models(&mut snapshot);
    let selected_tombstone = snapshot
        .tombstones
        .iter()
        .find(|m| m.matches_id_or_alias(selected_model));
    let mut choices = ModelChoices {
        connection_id,
        model_scoped_options: model_scoped,
        models: snapshot
            .models
            .into_iter()
            .filter(|model| retirement.get(&model.id).is_none())
            .map(|model| ModelChoice {
                service_tiers: crate::provider_catalog::model_service_tiers(
                    provider_key,
                    base_url.as_deref(),
                    &model.id,
                )
                .to_vec(),
                id: model.id,
                name: model.name,
                reasoning: model
                    .capabilities
                    .as_ref()
                    .and_then(|cap| cap.reasoning.clone()),
                vision: model.capabilities.as_ref().and_then(|cap| cap.vision),
                available: true,
                replacement_model_id: None,
            })
            .collect(),
        discovery_succeeded: succeeded,
        error: (!succeeded).then_some("discovery_unavailable"),
    }
    .retain_selected(provider_key, base_url.as_deref(), selected_model);
    if let Some(retired) = selected_tombstone {
        if let Some(selected) = choices.models.iter_mut().find(|m| m.id == selected_model) {
            selected.available = false;
            selected.replacement_model_id = retired.replacement_model_id.clone();
        }
    }
    Ok(choices)
}

#[cfg(test)]
#[test]
fn ollama_picker_filters_offline_suggestions_only_after_successful_discovery() {
    let mut catalog = build_effective_model_catalog(
        "ollama",
        None,
        Some(vec!["qwen3:latest".into(), "team/installed:4b".into()]),
        None,
        "now",
    );
    retain_installed_ollama_models(&mut catalog);
    let ids = catalog
        .models
        .iter()
        .map(|m| m.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(ids, ["qwen3:latest", "team/installed:4b"]);
    let mut offline = build_effective_model_catalog("ollama", None, None, None, "now");
    retain_installed_ollama_models(&mut offline);
    assert!(offline.models.iter().any(|m| m.id == "gemma4:latest"));
}
