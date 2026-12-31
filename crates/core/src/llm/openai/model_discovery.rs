//! Account-scoped metadata for OpenAI-compatible model catalogs.

mod alibaba;
mod lm_studio;
mod strata;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::error::CoreError;
use crate::llm::catalog_response::{self, CatalogBudget};
use crate::model_catalog::{
    ModelLifecycle, ModelModality, ReasoningCapability, ThinkingBudgetCapability,
};
use crate::provider_catalog::{
    build_effective_model_catalog, find_provider_preset, ModelLifecycleStatus,
    ProviderModelCatalogSnapshot,
};

use super::{is_openrouter_config, OpenAiProvider};

const CATALOG_TTL: Duration = Duration::from_secs(300);
const CATALOG_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CACHED_ACCOUNTS: usize = 32;
const UPSTAGE_CONTRIBUTOR_MODEL_ID: &str = "upstage/solar-pro-4-contributor";

#[derive(Clone, Copy, PartialEq, Eq)]
enum LocalServer {
    LlamaCpp,
    Ollama,
    TextGenerationInference,
    Other,
}

#[derive(Clone, Deserialize)]
#[serde(from = "RawModelEntry")]
pub(super) struct ModelEntry {
    pub id: String,
    alias_of: Option<String>,
    aliases: Vec<String>,
    local_server: Option<LocalServer>,
    name: Option<String>,
    supported_parameters: Option<Vec<String>>,
    functionality: Option<FriendliFunctionality>,
    architecture: Option<Architecture>,
    context_length: Option<u64>,
    max_output_tokens: Option<u64>,
    reasoning: Option<Reasoning>,
    endpoints: Option<Vec<String>>,
    operation: Option<String>,
    completion_chat: Option<bool>,
    pub(super) shutdown_date: Option<chrono::NaiveDate>,
}

#[derive(Deserialize)]
struct RawModelEntry {
    id: String,
    #[serde(flatten)]
    fields: serde_json::Map<String, serde_json::Value>,
}

impl From<RawModelEntry> for ModelEntry {
    fn from(raw: RawModelEntry) -> Self {
        raw.into_model(None)
    }
}

impl RawModelEntry {
    fn available_for_gateway_chat(&self, preset_id: Option<&str>) -> bool {
        match preset_id {
            Some("vercel-ai-gateway") => {
                // The gateway requires a separate asynchronous API for these IDs.
                self.fields.get("type").and_then(|v| v.as_str()) == Some("language")
                    && !self.id.trim().to_ascii_lowercase().ends_with("-batch")
            }
            Some("qiniu-ai") => {
                self.fields.get("service_status").and_then(|v| v.as_str()) == Some("available")
            }
            Some("friendli") => self.fields.get("mode").and_then(|v| v.as_str()) == Some("chat"),
            Some("minimax-us") => super::super::provider_boundary::is_minimax_m4_model(&self.id),
            Some("zenmux") => self
                .fields
                .get("output_modalities")
                .and_then(|v| v.as_array())
                .is_some_and(|outputs| outputs.iter().any(|v| v.as_str() == Some("text"))),
            Some("tencent-tokenhub-cn" | "tencent-tokenhub-cn-sg" | "tencent-tokenhub-intl") => {
                self.fields.get("status").and_then(|v| v.as_str()) == Some("online")
            }
            _ => true,
        }
    }

    fn into_model(mut self, preset_id: Option<&str>) -> ModelEntry {
        fn take<T: serde::de::DeserializeOwned>(
            fields: &mut serde_json::Map<String, serde_json::Value>,
            key: &str,
        ) -> Option<T> {
            serde_json::from_value(fields.remove(key)?).ok()
        }
        // OpenAI-compatible vendors add differently shaped optional metadata.
        // Keep valid IDs when an optional field uses an unfamiliar schema.
        let fields = &mut self.fields;
        let context_key = match preset_id {
            Some("deepseek" | "vercel-ai-gateway") => "context_window",
            _ => "context_length",
        };
        let max_output_tokens = match preset_id {
            Some("deepseek") => take(fields, "max_output_tokens"),
            Some("vercel-ai-gateway" | "qiniu-ai" | "zenmux") => take(fields, "max_tokens"),
            Some("friendli") => take(fields, "max_completion_tokens"),
            Some("strata") => fields
                .get("limit")
                .and_then(|limit| limit.get("output"))
                .and_then(serde_json::Value::as_u64),
            Some("custom") => take(fields, "max_output_tokens").or_else(|| {
                take::<TopProvider>(fields, "top_provider")
                    .and_then(|top| top.max_completion_tokens)
            }),
            _ => take::<TopProvider>(fields, "top_provider")
                .and_then(|top| top.max_completion_tokens),
        };
        let reasoning = match preset_id {
            Some("deepseek") => take::<DeepSeekEffort>(fields, "effort").map(|effort| Reasoning {
                supported_efforts: effort.supported_levels,
                default_effort: effort.default_level,
                ..Reasoning::default()
            }),
            Some("vercel-ai-gateway") => {
                take(fields, "reasoning_options").map(Reasoning::from_vercel)
            }
            _ => take(fields, "reasoning"),
        };
        let architecture_key = if preset_id == Some("vercel-ai-gateway") {
            "modalities"
        } else {
            "architecture"
        };
        let name_key = if preset_id == Some("zenmux") {
            "display_name"
        } else {
            "name"
        };
        let local = matches!(preset_id, Some("strata" | "custom" | "lmstudio"));
        let meta = fields.get("meta");
        let owner = fields.get("owned_by").and_then(|v| v.as_str());
        let local_server = if !local {
            None
        } else if matches!(owner, Some("llamacpp" | "llama.cpp"))
            || meta.is_some_and(|v| v["n_ctx"].is_u64() || v["n_ctx_train"].is_u64())
        {
            Some(LocalServer::LlamaCpp)
        } else if owner == Some(&self.id)
            && fields.get("created").and_then(|v| v.as_u64()) == Some(0)
            && fields.get("object").and_then(|v| v.as_str()) == Some("model")
        {
            Some(LocalServer::TextGenerationInference)
        } else if owner == Some("ollama") || (owner == Some("library") && self.id.contains(':')) {
            Some(LocalServer::Ollama)
        } else if fields.get("max_model_len").is_some_and(|v| v.is_u64())
            || matches!(owner, Some("vllm" | "sglang" | "lmstudio"))
        {
            Some(LocalServer::Other)
        } else {
            None
        };
        let context_length = if local {
            // A gateway may return both its model's advertised capacity and a smaller slot.
            [
                fields.get("context_length"),
                fields.get("max_model_len"),
                fields.get("context_window"),
                meta.and_then(|m| m.get("n_ctx")),
                fields.get("limit").and_then(|v| v.get("context")),
            ]
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_u64())
            .filter(|n| *n > 0)
            .min()
        } else {
            take::<u64>(fields, context_key).filter(|n| *n > 0)
        };
        ModelEntry {
            id: self.id,
            alias_of: take(fields, "alias_of"),
            aliases: take(fields, "aliases").unwrap_or_default(),
            local_server,
            name: take(fields, name_key),
            supported_parameters: take(fields, "supported_parameters"),
            functionality: (preset_id == Some("friendli"))
                .then(|| take(fields, "functionality"))
                .flatten(),
            architecture: take(fields, architecture_key).or_else(|| {
                Some(Architecture {
                    input_modalities: take(fields, "input_modalities"),
                    output_modalities: take(fields, "output_modalities"),
                })
            }),
            context_length,
            max_output_tokens,
            reasoning,
            endpoints: take(fields, "endpoints"),
            operation: take(fields, "type"),
            shutdown_date: take(fields, "shutdown_date"),
            completion_chat: fields
                .get("capabilities")
                .and_then(|caps| caps.get("completion_chat"))
                .and_then(|chat| chat.as_bool()),
        }
    }
}

#[derive(Clone, Deserialize)]
struct FriendliFunctionality {
    tool_call: Option<bool>,
    structured_output: Option<bool>,
}

#[derive(Clone, Deserialize)]
struct Architecture {
    #[serde(alias = "input")]
    input_modalities: Option<Vec<String>>,
    #[serde(alias = "output")]
    output_modalities: Option<Vec<String>>,
}

fn known_modalities(values: &[String]) -> Vec<ModelModality> {
    values
        .iter()
        .filter_map(|value| serde_json::from_value(serde_json::Value::String(value.clone())).ok())
        .collect()
}

#[derive(Deserialize)]
struct TopProvider {
    max_completion_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct DeepSeekEffort {
    supported_levels: Option<Vec<String>>,
    default_level: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum VercelReasoningOption {
    Toggle,
    Effort {
        values: Vec<String>,
    },
    BudgetTokens {
        min: Option<u32>,
        max: Option<u32>,
    },
    #[serde(other)]
    Other,
}

#[derive(Clone, Default, Deserialize)]
struct Reasoning {
    mandatory: Option<bool>,
    default_enabled: Option<bool>,
    supported_efforts: Option<Vec<String>>,
    default_effort: Option<String>,
    supports_max_tokens: Option<bool>,
    min_budget_tokens: Option<u32>,
    max_budget_tokens: Option<u32>,
    #[serde(skip)]
    strata_toggle: bool,
    #[serde(skip)]
    runtime_effort: bool,
}

impl Reasoning {
    fn advertised_effort(&self, value: &str) -> Option<String> {
        if value == "none" && self.mandatory == Some(true) {
            return None;
        }
        self.supported_efforts
            .as_ref()?
            .iter()
            .find(|level| *level == value)
            .map(|level| {
                if self.strata_toggle && level == "on" {
                    "high".into()
                } else {
                    level.clone()
                }
            })
    }

    fn from_vercel(options: Vec<VercelReasoningOption>) -> Self {
        let mut reasoning = Self::default();
        for option in options {
            match option {
                VercelReasoningOption::Toggle => reasoning.mandatory = Some(false),
                VercelReasoningOption::Effort { values } => {
                    reasoning.supported_efforts = Some(values)
                }
                VercelReasoningOption::BudgetTokens { min, max } => {
                    reasoning.supports_max_tokens = Some(true);
                    reasoning.min_budget_tokens = min;
                    reasoning.max_budget_tokens = max;
                }
                VercelReasoningOption::Other => {}
            }
        }
        reasoning
    }
}

type ModelsResponse<T = ModelEntry> = CatalogPage<Vec<T>>;

#[derive(Deserialize)]
struct CatalogPage<T> {
    data: T,
    #[serde(default)]
    links: Links,
    total_count: Option<usize>,
}

#[derive(Default, Deserialize)]
struct Links {
    next: Option<String>,
}

async fn local_catalog_page(
    response: reqwest::Response,
    budget: &mut CatalogBudget,
    received: usize,
) -> Result<ModelsResponse<RawModelEntry>, CoreError> {
    #[derive(Deserialize)]
    struct Rows(#[serde(deserialize_with = "catalog_response::model_rows")] Vec<RawModelEntry>);
    let CatalogPage {
        data: Rows(data),
        links,
        total_count,
    } = budget.json(response).await?;
    if data.len() + received > catalog_response::MAX_MODELS {
        return Err(CoreError::Llm(
            "Model descriptors exceed the discovery memory budget. Narrow the endpoint's model list.".into()
        ));
    }
    if data.is_empty() && links.next.as_ref().is_some_and(|s| !s.is_empty()) {
        return Err(CoreError::Llm(
            "Empty model catalog page with a continuation link".into(),
        ));
    }
    Ok(CatalogPage {
        data,
        links,
        total_count,
    })
}

#[derive(Default)]
struct CachedDiscovery {
    checked_at: Option<Instant>,
    models: Option<Arc<Vec<ModelEntry>>>,
    refreshed_at: Option<String>,
    refresh_succeeded: bool,
}

type AccountCache = VecDeque<(String, Arc<tokio::sync::Mutex<CachedDiscovery>>)>;
static ACCOUNT_CACHE: OnceLock<Mutex<AccountCache>> = OnceLock::new();

fn account_cache_key(provider: &OpenAiProvider) -> String {
    // Hash the complete identity without retaining credentials in cache keys.
    let mut hasher = blake3::Hasher::new();
    hasher.update(
        crate::provider_registry::canonical_provider_key(provider.config.provider_type).as_bytes(),
    );
    hasher.update(&[0]);
    hasher.update(
        provider
            .config
            .org_id
            .as_deref()
            .unwrap_or_default()
            .as_bytes(),
    );
    hasher.update(&[0]);
    hasher.update(provider.base_url().as_bytes());
    hasher.update(&[0]);
    hasher.update(
        provider
            .config
            .api_key
            .as_deref()
            .unwrap_or_default()
            .as_bytes(),
    );
    hasher.finalize().to_hex().to_string()
}

fn account_cache(provider: &OpenAiProvider) -> Arc<tokio::sync::Mutex<CachedDiscovery>> {
    let key = account_cache_key(provider);
    let mut cache = ACCOUNT_CACHE
        .get_or_init(|| Mutex::new(VecDeque::new()))
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(index) = cache.iter().position(|(candidate, _)| candidate == &key) {
        let entry = cache.remove(index).expect("index came from cache");
        let value = Arc::clone(&entry.1);
        cache.push_back(entry);
        return value;
    }
    let value = Arc::new(tokio::sync::Mutex::new(CachedDiscovery::default()));
    cache.push_back((key, Arc::clone(&value)));
    while cache.len() > MAX_CACHED_ACCOUNTS {
        cache.pop_front();
    }
    value
}

/// Only consult an existing gateway inventory. A turn without a picker lookup
/// must not start discovery, evict another account or wait for a network read.
fn fresh_gateway_models(provider: &OpenAiProvider) -> Option<Arc<Vec<ModelEntry>>> {
    let key = account_cache_key(provider);
    let account = ACCOUNT_CACHE
        .get()?
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .iter()
        .find(|(candidate, _)| candidate == &key)
        .map(|(_, account)| Arc::clone(account))?;
    let cached = account.try_lock().ok()?;
    if !cached.refresh_succeeded || cached.checked_at?.elapsed() >= CATALOG_TTL {
        return None;
    }
    cached.models.clone()
}

impl ModelEntry {
    fn limit_context(&mut self, capacity: u64) {
        if capacity > 0 {
            self.context_length = Some(
                self.context_length
                    .map_or(capacity, |old| old.min(capacity)),
            );
        }
    }

    fn matches_runtime_name(&self, name: &str) -> bool {
        self.id == name
            || self.alias_of.as_deref() == Some(name)
            || self.aliases.iter().any(|alias| alias == name)
    }

    fn declares_wire_effort(&self) -> bool {
        self.supported_parameters.as_ref().map_or_else(
            || self.reasoning.as_ref().is_some_and(|r| r.runtime_effort),
            |params| params.iter().any(|p| p == "reasoning_effort"),
        )
    }

    fn supports_chat(&self, allow_responses: bool) -> bool {
        !self.id.trim().is_empty()
            && self.completion_chat != Some(false)
            && !crate::provider_catalog::is_dedicated_model_id(&self.id)
            && !matches!(
                self.operation.as_deref(),
                Some(
                    "transcription"
                        | "audio-transcription"
                        | "automatic-speech-recognition"
                        | "speech"
                        | "text-to-speech"
                        | "embedding"
                        | "embeddings"
                        | "rerank"
                        | "reranker"
                        | "image"
                        | "text-to-image"
                        | "video"
                        | "moderation"
                )
            )
            && self.endpoints.as_ref().is_none_or(|endpoints| {
                endpoints.iter().any(|endpoint| {
                    endpoint
                        .trim_end_matches('/')
                        .ends_with("/chat/completions")
                        || (allow_responses
                            && endpoint.trim_end_matches('/').ends_with("/responses"))
                })
            })
            && self
                .architecture
                .as_ref()
                .and_then(|a| a.input_modalities.as_ref())
                .is_none_or(|inputs| inputs.iter().any(|m| m == "text"))
            && self
                .architecture
                .as_ref()
                .and_then(|architecture| architecture.output_modalities.as_ref())
                .is_none_or(|modalities| modalities.iter().any(|modality| modality == "text"))
    }
}

impl OpenAiProvider {
    pub(super) fn catalog_preset_id(&self) -> Option<&'static str> {
        if self.config.provider_type == super::super::ProviderType::Custom
            && self
                .config
                .provider_type
                .is_vercel_gateway(self.config.base_url.as_deref())
        {
            return Some("vercel-ai-gateway");
        }
        if self.config.provider_type == super::super::ProviderType::Strata {
            return Some("strata");
        }
        if self.config.provider_type == super::super::ProviderType::LmStudio {
            return Some("lmstudio");
        }
        if self.config.provider_type == super::super::ProviderType::DeepSeek {
            return self.uses_native_deepseek_catalog().then_some("deepseek");
        }
        find_provider_preset(
            crate::provider_registry::canonical_provider_key(self.config.provider_type),
            self.config.base_url.as_deref(),
        )
        .map(|preset| preset.id.as_str())
        .or_else(|| {
            (self.config.provider_type == super::super::ProviderType::Custom).then_some("custom")
        })
    }

    pub(super) fn uses_gateway_picker_catalog(&self) -> bool {
        matches!(
            self.catalog_preset_id(),
            Some("vercel-ai-gateway" | "qiniu-ai" | "friendli" | "zenmux")
        )
    }

    // Both gateways advertise the combined long-decode window. A chat request
    // can only consume one segment, subject to any smaller account ceiling.
    fn uses_gateway_segment_limit(&self, model: &str) -> bool {
        model == "google/gemini-helium"
            && matches!(
                self.catalog_preset_id(),
                Some("vercel-ai-gateway" | "zenmux")
            )
    }

    pub(super) fn gateway_segment_limits(
        &self,
        model: &str,
    ) -> Option<crate::llm::model_contract::ResolvedCatalogLimits> {
        if !self.uses_gateway_segment_limit(model) {
            return None;
        }
        let mut route = crate::llm::model_contract::resolve_configured_model_contract(
            self.config.provider_type,
            self.config.base_url.as_deref(),
            model,
        )
        .catalog_limits()?;
        if let Some(account_limit) = fresh_gateway_models(self).and_then(|models| {
            models
                .iter()
                .filter(|row| row.id == model)
                .filter_map(|row| row.max_output_tokens.filter(|tokens| *tokens > 0))
                .min()
        }) {
            route.limits.max_output_tokens =
                Some(route.limits.max_output_tokens?.min(account_limit));
        }
        Some(route)
    }

    fn uses_native_deepseek_catalog(&self) -> bool {
        self.config.provider_type == super::super::ProviderType::DeepSeek
            && super::super::provider_boundary::is_deepseek_public_endpoint(
                self.config.provider_type,
                self.config.base_url.as_deref(),
            )
    }

    pub(super) fn uses_custom_efforts(&self) -> bool {
        self.config.provider_type == super::super::ProviderType::LmStudio
            || (self.config.provider_type == super::super::ProviderType::Custom
                && matches!(self.catalog_preset_id(), None | Some("custom")))
    }

    // The picker and context planner discover the account before chat. Keep tool
    // serialization off the network for custom gateways that do not list models.
    pub(super) async fn has_discovered_local_runtime(&self, model: &str) -> bool {
        let cache = account_cache(self);
        let cached = cache.lock().await;
        cached.refresh_succeeded
            && cached.models.as_deref().is_some_and(|rows| {
                rows.iter()
                    .any(|r| r.id == model && r.local_server.is_some())
            })
    }

    pub(super) async fn vercel_reasoning(
        &self,
        request: &super::CompletionRequest,
        curated: Option<super::OaiReasoning>,
    ) -> Result<Option<super::OaiReasoning>, CoreError> {
        // Answer-only recovery requests disable thinking without selecting an effort.
        let recovery_off = request.reasoning_enabled == Some(false)
            && request.reasoning_effort.is_none()
            && request.thinking_budget.is_none_or(|tokens| tokens == 0);
        if !recovery_off && request.reasoning_effort.is_none() && request.thinking_budget.is_none()
        {
            return Ok(None);
        }
        let unavailable = || {
            match request.reasoning_effort.as_ref() {
            Some(effort) => effort.unavailable(&request.model),
            None => CoreError::InvalidInput(format!("The current model catalog does not confirm a thinking budget for '{}'. Refresh the model list or choose Default.", request.model)),
        }
        };
        let (models, _, fresh) = self.cached_models(false).await;
        let row = models
            .as_deref()
            .and_then(|rows| rows.iter().find(|row| row.id == request.model));
        let Some(row) = row else {
            if recovery_off {
                return Ok(None);
            }
            // Only exact curated models retain a fallback during an outage.
            let supported = !fresh
                && crate::provider_catalog::find_endpoint_model_preset(
                    "open_ai",
                    self.config.base_url.as_deref(),
                    &request.model,
                )
                .and_then(|m| m.capabilities.as_ref()?.reasoning.as_ref())
                .is_some_and(|capability| {
                    match request.reasoning_effort.as_ref() {
                        Some(effort) => capability.effort_levels.contains(&effort.to_string()),
                        None => capability
                            .thinking_budget
                            .as_ref()
                            .is_some_and(|budget| budget.enabled),
                    }
                });
            return curated
                .filter(|_| supported)
                .map(Some)
                .ok_or_else(unavailable);
        };
        let options = row.reasoning.as_ref();
        let levels = options.and_then(|r| r.supported_efforts.as_ref());
        let toggle = options.is_some_and(|r| r.mandatory == Some(false));
        let budget = options.is_some_and(|r| r.supports_max_tokens == Some(true));
        if recovery_off {
            let off = levels.is_some_and(|values| values.iter().any(|value| value == "none"));
            return Ok((toggle || off).then(|| super::OaiReasoning {
                enabled: toggle.then_some(false),
                effort: (!toggle && off).then(|| "none".into()),
                max_tokens: None,
            }));
        }
        if request.reasoning_effort.is_none() && !budget {
            return Err(unavailable());
        }
        let effort = if let Some(selected) = &request.reasoning_effort {
            let value = selected.to_string();
            if toggle
                && (value == "on"
                    || (value == "none" && !levels.is_some_and(|v| v.contains(&value))))
            {
                return Ok(Some(super::OaiReasoning {
                    enabled: Some(value == "on"),
                    effort: None,
                    max_tokens: None,
                }));
            }
            if !levels.is_some_and(|v| v.contains(&value)) {
                return Err(selected.unavailable(&request.model));
            }
            Some(value)
        } else {
            None
        };
        let max_tokens = (budget && effort.is_none())
            .then_some(request.thinking_budget)
            .flatten();
        let enabled = (toggle
            && effort.as_deref() != Some("none")
            && (effort.is_some() || max_tokens.is_some()))
        .then_some(true);
        Ok(
            (enabled.is_some() || effort.is_some() || max_tokens.is_some()).then_some(
                super::OaiReasoning {
                    enabled,
                    effort,
                    max_tokens,
                },
            ),
        )
    }

    pub(super) async fn declared_effort(&self, model: &str, effort: &str) -> Option<String> {
        let (models, _, fresh) = self.cached_models(false).await;
        if self.config.provider_type == super::super::ProviderType::Strata && !fresh {
            return None;
        }
        let row = models
            .as_deref()
            .and_then(|rows| rows.iter().find(|row| row.id == model));
        if let Some(row) = row {
            if self.uses_custom_efforts() && !row.declares_wire_effort() {
                return None;
            }
            if let Some(reasoning) = &row.reasoning {
                if reasoning.supported_efforts.is_some()
                    || (effort == "none" && reasoning.mandatory == Some(true))
                {
                    return reasoning.advertised_effort(effort);
                }
            }
        }
        // Some gateway rows carry only a parameter list. An exact curated route
        // can still supply a verified native effort when the gateway omits details.
        if self.catalog_preset_id() == Some("openrouter") && (row.is_some() || !fresh) {
            let cap = crate::provider_catalog::model_capabilities_from_catalog(
                self.config.provider_type,
                model,
            )?
            .reasoning?;
            if cap.disabled_mode.as_deref() == Some("effort")
                && cap.mode.as_deref() != Some("always")
                && cap.effort_levels.iter().any(|level| level == effort)
            {
                return Some(effort.into());
            }
        }
        None
    }

    pub(super) async fn manual_effort(&self, model: &str, effort: &str) -> Option<String> {
        let (models, _, fresh) = self.cached_models(false).await;
        let row = models
            .as_deref()
            .and_then(|rows| rows.iter().find(|row| row.id == model));
        if let Some(row) = row.filter(|_| fresh) {
            let excludes_effort = row
                .supported_parameters
                .as_ref()
                .is_some_and(|params| !params.iter().any(|p| p == "reasoning_effort"));
            if self.uses_custom_efforts() && excludes_effort {
                return None;
            }
            if let Some(reasoning) = &row.reasoning {
                if reasoning.supported_efforts.is_some()
                    || (effort == "none" && reasoning.mandatory == Some(true))
                {
                    return reasoning.advertised_effort(effort);
                }
            }
            if excludes_effort {
                return None;
            }
        }
        Some(effort.to_owned())
    }

    pub(super) fn uses_live_capability_catalog(&self) -> bool {
        is_openrouter_config(&self.config) || self.uses_native_deepseek_catalog()
    }

    pub(super) fn uses_native_openai_catalog(&self) -> bool {
        self.config.provider_type == super::super::ProviderType::OpenAi
            && super::super::provider_boundary::is_openai_public_endpoint(
                self.config.provider_type,
                self.config.base_url.as_deref(),
            )
    }

    fn model_catalog_url(&self) -> Result<reqwest::Url, CoreError> {
        let mut url =
            reqwest::Url::parse(&format!("{}/models", self.base_url().trim_end_matches('/')))
                .map_err(|_| CoreError::Llm("Invalid model catalog URL".into()))?;
        if self.config.provider_type == super::super::ProviderType::SiliconFlow
            && super::super::provider_boundary::is_siliconflow_public_endpoint(
                self.config.provider_type,
                self.config.base_url.as_deref(),
            )
        {
            // The unfiltered list includes every operation with only an ID.
            url.query_pairs_mut().append_pair("sub_type", "chat");
        }
        Ok(url)
    }

    async fn fetch_catalog_response(
        &self,
        client: &reqwest::Client,
        url: &reqwest::Url,
    ) -> Result<reqwest::Response, CoreError> {
        let response = self
            .request_headers(client.get(url.clone()), None)?
            .send()
            .await
            .map_err(|error| {
                CoreError::Llm(format!(
                    "Model discovery failed: {}",
                    super::super::transport::describe_http_error(&error)
                ))
            })?;
        if response.url().origin() != url.origin() {
            return Err(CoreError::Llm(
                "Model catalog redirected to another origin".into(),
            ));
        }
        Ok(response)
    }

    async fn decode_catalog_page<T: serde::de::DeserializeOwned>(
        &self,
        response: reqwest::Response,
    ) -> Result<T, CoreError> {
        let response = self.check_response(response).await?;
        response.json().await.map_err(|error| {
            CoreError::Llm(format!(
                "Invalid model catalog: {}",
                super::super::transport::describe_http_error(&error)
            ))
        })
    }

    pub(super) async fn discover_model_entries(&self) -> Result<Vec<ModelEntry>, CoreError> {
        tokio::time::timeout(CATALOG_TIMEOUT, async {
            let transport = self.transport.for_request()?;
            let client = transport.client();
            if let Some(url) = self.alibaba_catalog_url() {
                if let Some(rows) = alibaba::list(self, &client, url).await? {
                    return Ok(rows);
                }
            }
            let initial = self.model_catalog_url()?;
            let mut url = initial.clone();
            let mut seen = HashSet::new();
            let mut rows = Vec::new();
            let mut total = None;
            let preset_id = self.catalog_preset_id();
            let mut received = 0;
            let mut budget = CatalogBudget::default();
            let local = self.config.provider_type.is_local_runtime() || self.uses_custom_efforts();
            loop {
                url.set_fragment(None);
                if url.origin() != initial.origin()
                    || !url.username().is_empty()
                    || url.password().is_some()
                    || !seen.insert(url.to_string())
                {
                    return Err(CoreError::Llm("Invalid model catalog pagination".into()));
                }
                let response = self.fetch_catalog_response(&client, &url).await?;
                let page: ModelsResponse<RawModelEntry> = if local {
                    local_catalog_page(self.check_response(response).await?, &mut budget, received)
                        .await?
                } else {
                    self.decode_catalog_page(response).await?
                };
                received += page.data.len();
                rows.extend(
                    page.data
                        .into_iter()
                        .filter(|row| row.available_for_gateway_chat(preset_id))
                        .map(|row| row.into_model(preset_id)),
                );
                total = page.total_count.or(total);
                let Some(next) = page.links.next.filter(|next| !next.is_empty()) else {
                    break;
                };
                url = url
                    .join(&next)
                    .map_err(|_| CoreError::Llm("Invalid model catalog pagination".into()))?;
            }
            if total.is_some_and(|total| received < total) {
                return Err(CoreError::Llm("Incomplete model catalog".into()));
            }
            rows.retain(|model| {
                model.supports_chat(super::is_direct_openai_responses_model(
                    &self.config,
                    &model.id,
                ))
            });
            Ok(rows)
        })
        .await
        .map_err(|_| CoreError::Llm("Model discovery timed out".into()))?
    }

    // An interactive request for an exact, known cloud model should not
    // block on /models or rebuild the entire picker. Prefer the signed-in
    // account's recent row. Unknown models and mutable local deployments
    // still need their live preflight before any prompt can be sent.
    pub(super) fn known_cloud_preflight(&self, model: &str) -> Option<crate::llm::ModelPreflight> {
        if !self.uses_live_capability_catalog()
            || (!self.uses_native_deepseek_catalog()
                && !crate::llm::provider_boundary::is_openrouter_public_endpoint(
                    self.config.provider_type,
                    self.config.base_url.as_deref(),
                ))
        {
            return None;
        }
        let provider = crate::provider_registry::canonical_provider_key(self.config.provider_type);
        let preset = crate::provider_catalog::find_endpoint_model_preset(
            provider,
            self.config.base_url.as_deref(),
            model,
        )?;
        if preset.id != model
            || preset.context_tokens.is_none()
            || matches!(
                preset.status,
                Some(ModelLifecycleStatus::Removed | ModelLifecycleStatus::Deprecated)
            )
        {
            return None;
        }
        let mut limits = crate::llm::model_contract::resolve_configured_model_contract(
            self.config.provider_type,
            self.config.base_url.as_deref(),
            model,
        )
        .catalog_limits()?;
        let mut native_images = preset.capabilities.as_ref().and_then(|caps| caps.vision);
        if let Some(models) = fresh_gateway_models(self) {
            for row in models.iter().filter(|entry| entry.id == model) {
                if let Some(tokens) = row.context_length.filter(|n| *n > 0) {
                    limits.limits.context_tokens = Some(tokens);
                }
                if let Some(tokens) = row.max_output_tokens.filter(|n| *n > 0) {
                    limits.limits.max_output_tokens = Some(tokens);
                }
                if let Some(inputs) = row
                    .architecture
                    .as_ref()
                    .and_then(|a| a.input_modalities.as_ref())
                {
                    native_images = Some(known_modalities(inputs).contains(&ModelModality::Image));
                }
            }
        }
        Some(crate::llm::ModelPreflight {
            limits: Some(limits),
            native_images,
            requires_remote_policy: false,
        })
    }

    pub(super) async fn live_capability_catalog_snapshot(
        &self,
    ) -> Option<ProviderModelCatalogSnapshot> {
        if self.config.provider_type.is_local_runtime() || self.uses_custom_efforts() {
            let (models, refreshed, fresh) = self.cached_models(false).await;
            // A local alias may now point at a different allocation. A stale
            // picker row is unsuitable for authorizing a chat request.
            return fresh.then(|| {
                snapshot_from_models(
                    self,
                    models.as_deref().map(Vec::as_slice),
                    refreshed.as_deref(),
                    None,
                )
            });
        }
        if !self.uses_live_capability_catalog() {
            return None;
        }
        Some(self.cached_catalog_snapshot(None).await)
    }

    async fn cached_models(
        &self,
        refresh_local: bool,
    ) -> (Option<Arc<Vec<ModelEntry>>>, Option<String>, bool) {
        let cache = account_cache(self);
        // Fit the caller's twelve-second cloud-choice deadline, including lock
        // waiting, parsing and fallback. A rich fallback avoids a second fetch.
        tokio::time::timeout(CATALOG_TIMEOUT + Duration::from_millis(500), async {
            let mut cached = cache.lock().await;
            let strata = self.config.provider_type == super::super::ProviderType::Strata;
            let local = self.config.provider_type.is_local_runtime() || self.uses_custom_efforts();
            // Local servers can replace a model while keeping the same alias and address.
            let ttl = if local {
                Duration::from_secs(10)
            } else {
                CATALOG_TTL
            };
            if cached.checked_at.is_none_or(|checked| {
                checked.elapsed() >= ttl || (local && (refresh_local || checked < self.created_at))
            }) {
                let fetched = if strata {
                    self.strata_picker_models().await
                } else if self.config.provider_type == super::super::ProviderType::LmStudio {
                    self.lm_studio_models().await
                } else if self.uses_custom_efforts() {
                    self.custom_runtime_models().await
                } else {
                    self.discover_model_entries().await
                };
                match fetched {
                    Ok(models) => {
                        cached.models = Some(Arc::new(models));
                        cached.refreshed_at = Some(chrono::Utc::now().to_rfc3339());
                        cached.refresh_succeeded = true;
                    }
                    Err(error) => {
                        cached.refresh_succeeded = false;
                        tracing::warn!(
                            "Model discovery unavailable; preserving last known catalog: {error}"
                        );
                    }
                }
                // Failure cooldown prevents every turn retrying an unavailable API.
                cached.checked_at = Some(Instant::now());
            }
            (
                cached.models.clone(),
                cached.refreshed_at.clone(),
                cached.refresh_succeeded,
            )
        })
        .await
        .unwrap_or_else(|_| {
            cache
                .try_lock()
                .ok()
                .map(|cached| (cached.models.clone(), cached.refreshed_at.clone(), false))
                .unwrap_or_default()
        })
    }

    pub(super) async fn cached_catalog_snapshot(
        &self,
        verified_model: Option<&str>,
    ) -> ProviderModelCatalogSnapshot {
        let (models, refreshed_at, succeeded) = self.cached_models(true).await;
        let mut snapshot = snapshot_from_models(
            self,
            models.as_deref().map(Vec::as_slice),
            refreshed_at.as_deref(),
            verified_model,
        );
        snapshot.live_discovery_succeeded = succeeded;
        snapshot
    }
}

pub(super) fn snapshot_from_models(
    provider: &OpenAiProvider,
    models: Option<&[ModelEntry]>,
    refreshed_at: Option<&str>,
    verified_model: Option<&str>,
) -> ProviderModelCatalogSnapshot {
    let provider_key =
        crate::provider_registry::canonical_provider_key(provider.config.provider_type);
    let mut snapshot = build_effective_model_catalog(
        provider_key,
        provider.config.base_url.as_deref(),
        models.map(|models| models.iter().map(|model| model.id.clone()).collect()),
        verified_model,
        refreshed_at
            .map(str::to_owned)
            .unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
    );
    if provider.uses_native_openai_catalog() {
        apply_openai_shutdowns(
            &mut snapshot,
            models.unwrap_or_default(),
            chrono::Utc::now().date_naive(),
        );
        return snapshot;
    }
    let self_hosted =
        provider.config.provider_type.is_local_runtime() || provider.uses_custom_efforts();
    if self_hosted {
        // A preset or training window cannot establish how much KV cache
        // the selected instance allocated. Only its own row may supply limits.
        for descriptor in &mut snapshot.descriptors {
            descriptor.limits.context_tokens = None;
            descriptor.limits.max_output_tokens = None;
        }
    }
    let Some(models) = models.filter(|rows| !rows.is_empty()) else {
        return snapshot;
    };
    let preset_id = provider.catalog_preset_id();
    let native_openrouter = preset_id == Some("openrouter");
    let custom_efforts = provider.uses_custom_efforts();
    let model_key = |id: &str| {
        if self_hosted {
            id.to_owned()
        } else {
            id.to_ascii_lowercase()
        }
    };
    let mut descriptors: HashMap<_, _> = snapshot
        .descriptors
        .iter_mut()
        .rev()
        .map(|descriptor| (model_key(&descriptor.id), descriptor))
        .collect();
    let mut entries: HashMap<_, _> = snapshot
        .models
        .iter_mut()
        .rev()
        .map(|entry| (model_key(&entry.id), entry))
        .collect();
    for model in models {
        let key = model_key(&model.id);
        let Some(descriptor) = descriptors.get_mut(&key) else {
            continue;
        };
        // The provider's bare name omits the curated data-use warning on this exact route.
        let keep_disclosure = native_openrouter
            && descriptor
                .id
                .eq_ignore_ascii_case(UPSTAGE_CONTRIBUTOR_MODEL_ID);
        // DeepSeek publishes a stable family name on /models. Keep the
        // verified revision in the picker unless a new name supersedes it.
        let unversioned_flash = preset_id == Some("deepseek")
            && key == "deepseek-flash"
            && model.name.as_deref().is_some_and(|name| {
                name.trim().eq_ignore_ascii_case(&key)
                    || descriptor
                        .version
                        .as_deref()
                        .and_then(|version| version.rsplit_once('-'))
                        .is_some_and(|(family, _)| name.trim().eq_ignore_ascii_case(family))
            });
        if let Some(name) = model
            .name
            .as_deref()
            .filter(|name| !name.trim().is_empty() && !keep_disclosure && !unversioned_flash)
        {
            descriptor.display_name = name.to_string();
        }
        if let Some(architecture) = &model.architecture {
            if let Some(inputs) = &architecture.input_modalities {
                descriptor.input_modalities = known_modalities(inputs);
                // Vercel names PDF document input separately in its live catalog.
                if preset_id == Some("vercel-ai-gateway")
                    && inputs.iter().any(|input| input == "pdf")
                    && !descriptor.input_modalities.contains(&ModelModality::File)
                {
                    descriptor.input_modalities.push(ModelModality::File);
                }
                // Nexa's GLM gateway chat adapter accepts text and images.
                // Uploaded video is analyzed locally before the chat turn.
                if matches!(
                    (preset_id, descriptor.id.as_str()),
                    (
                        Some("openrouter"),
                        "z-ai/glm-5.4"
                            | "~z-ai/glm-latest"
                            | "z-ai/glm-5.3-flash:tee"
                            | "~z-ai/glm-flash-latest:tee"
                    ) | (Some("friendli"), "zai-org/GLM-5.4")
                        | (Some("zenmux"), "z-ai/glm-5.4")
                ) {
                    descriptor
                        .input_modalities
                        .retain(|m| matches!(m, ModelModality::Text | ModelModality::Image));
                }
                descriptor.capabilities.vision =
                    descriptor.input_modalities.contains(&ModelModality::Image);
                descriptor.capabilities.audio_input =
                    descriptor.input_modalities.contains(&ModelModality::Audio);
                descriptor.capabilities.video_input =
                    descriptor.input_modalities.contains(&ModelModality::Video);
            }
            if let Some(outputs) = &architecture.output_modalities {
                descriptor.output_modalities = known_modalities(outputs);
            }
        }
        let reasoning_parameters = model.supported_parameters.as_ref().map(|parameters| {
            parameters.iter().any(|parameter| {
                parameter.starts_with("reasoning")
                    || matches!(
                        parameter.as_str(),
                        "include_reasoning" | "thinking" | "thinking_budget"
                    )
            })
        });
        let reasoning_evidence = model.reasoning.as_ref().is_some_and(|reasoning| {
            reasoning.mandatory == Some(true)
                || (preset_id == Some("vercel-ai-gateway") && reasoning.mandatory == Some(false))
                || reasoning.supports_max_tokens == Some(true)
                || reasoning
                    .supported_efforts
                    .as_ref()
                    .is_some_and(|efforts| !efforts.is_empty())
                || (reasoning_parameters.is_none()
                    && (reasoning.default_enabled.is_some() || reasoning.default_effort.is_some()))
        });
        if let Some(functionality) = &model.functionality {
            if let Some(tools) = functionality.tool_call {
                descriptor.capabilities.tool_calling = tools;
            }
            if let Some(structured) = functionality.structured_output {
                descriptor.capabilities.structured_output = structured;
            }
        }
        if let Some(parameters) = &model.supported_parameters {
            descriptor.capabilities.tool_calling =
                parameters.iter().any(|parameter| parameter == "tools");
            // OpenRouter and Vercel advertise JSON mode and JSON Schema independently.
            descriptor.capabilities.structured_output = parameters.iter().any(|parameter| {
                parameter == "structured_outputs"
                    || (!matches!(preset_id, Some("openrouter" | "vercel-ai-gateway"))
                        && parameter == "response_format")
            });
            if reasoning_parameters == Some(false) && !reasoning_evidence {
                descriptor.capabilities.reasoning = None;
            }
        }
        if let Some(context) = model.context_length.filter(|context| *context > 0) {
            descriptor.limits.context_tokens = Some(context);
        }
        if let Some(output) = model.max_output_tokens.filter(|output| *output > 0) {
            let output = if provider.uses_gateway_segment_limit(&model.id) {
                output.min(descriptor.limits.max_output_tokens.unwrap_or(output))
            } else {
                output
            };
            descriptor.limits.max_output_tokens = Some(output);
        }
        let declares_wire_effort = model.declares_wire_effort();
        if let Some(reasoning) = model
            .reasoning
            .as_ref()
            .filter(|_| reasoning_parameters == Some(true) || reasoning_evidence)
            .filter(|r| {
                !custom_efforts
                    || (declares_wire_effort
                        && r.supported_efforts.as_ref().is_some_and(|v| !v.is_empty()))
            })
        {
            let capability = descriptor
                .capabilities
                .reasoning
                .get_or_insert_with(ReasoningCapability::default);
            if let Some(mandatory) = reasoning.mandatory {
                capability.mode = Some(if mandatory { "always" } else { "optional" }.into());
            }
            if (custom_efforts
                || native_openrouter
                || matches!(preset_id, Some("strata" | "vercel-ai-gateway")))
                && reasoning.supported_efforts.is_some()
            {
                capability.disabled_mode = (capability.mode.as_deref() != Some("always")
                    && reasoning
                        .supported_efforts
                        .as_ref()
                        .is_some_and(|levels| levels.iter().any(|v| v == "none")))
                .then(|| "effort".into());
            }
            if let Some(enabled) = reasoning
                .default_enabled
                .or_else(|| (reasoning.mandatory == Some(true)).then_some(true))
            {
                capability.default_enabled = Some(enabled);
            }
            if let Some(efforts) = &reasoning.supported_efforts {
                capability.effort_levels = efforts.clone();
            }
            if preset_id == Some("vercel-ai-gateway") && reasoning.mandatory == Some(false) {
                capability.disabled_mode = Some("effort".into());
                if capability.effort_levels.is_empty() {
                    capability.effort_levels.push("on".into());
                }
                if !capability.effort_levels.iter().any(|v| v == "none") {
                    capability.effort_levels.insert(0, "none".into());
                }
            }
            if let Some(default) = &reasoning.default_effort {
                capability.default_effort = Some(default.clone());
            }
            if let Some(enabled) = reasoning.supports_max_tokens.filter(|_| !custom_efforts) {
                capability.thinking_budget = Some(ThinkingBudgetCapability {
                    enabled,
                    min_tokens: reasoning.min_budget_tokens,
                    max_tokens: reasoning.max_budget_tokens,
                    ..Default::default()
                });
            }
        }
        if let Some(entry) = entries.get_mut(&key) {
            entry.name = descriptor.display_name.clone();
            entry.supports_tools = Some(descriptor.capabilities.tool_calling);
            entry.supports_structured_output = Some(descriptor.capabilities.structured_output);
            entry.modalities = descriptor
                .input_modalities
                .iter()
                .filter_map(|modality| {
                    serde_json::to_value(modality)
                        .ok()?
                        .as_str()
                        .map(str::to_owned)
                })
                .collect();
            entry.reasoning_efforts = descriptor
                .capabilities
                .reasoning
                .as_ref()
                .map(|reasoning| reasoning.effort_levels.clone())
                .unwrap_or_default();
            entry.capabilities = serde_json::from_value(serde_json::json!({ "vision":descriptor.capabilities.vision, "reasoning":descriptor.capabilities.reasoning })).ok();
        }
    }
    snapshot
}

fn apply_openai_shutdowns(
    snapshot: &mut ProviderModelCatalogSnapshot,
    rows: &[ModelEntry],
    today: chrono::NaiveDate,
) {
    // An account can list a dated snapshot and its rolling alias separately.
    // Apply each announcement to its exact wire ID.
    let live: HashMap<_, _> = rows
        .iter()
        .map(|m| (m.id.as_str(), m.shutdown_date))
        .collect();
    let mut dates = HashMap::new();
    for model in &snapshot.descriptors {
        if model.lifecycle == ModelLifecycle::Deprecated {
            if let Some(date) = model
                .deprecation_date
                .as_deref()
                .and_then(|s| s.parse::<chrono::NaiveDate>().ok())
            {
                for id in std::iter::once(&model.id).chain(&model.aliases) {
                    dates.insert(id.clone(), date);
                }
            }
        }
    }
    dates.extend(
        rows.iter()
            .filter_map(|m| Some((m.id.clone(), m.shutdown_date?))),
    );
    let shutdown = |id: &str| dates.get(id).copied();
    let mut aliases = Vec::new();
    for descriptor in &mut snapshot.descriptors {
        let base_date = shutdown(&descriptor.id);
        for alias in std::mem::take(&mut descriptor.aliases) {
            if live.contains_key(alias.as_str()) && shutdown(&alias) != base_date {
                let mut exact = descriptor.clone();
                exact.id = alias;
                exact.aliases.clear();
                exact.recommended = false;
                aliases.push(exact);
            } else if base_date.is_none() || shutdown(&alias) == base_date {
                descriptor.aliases.push(alias);
            }
        }
    }
    snapshot.descriptors.extend(aliases);
    snapshot.descriptors.retain_mut(|descriptor| {
        let Some(date) = shutdown(&descriptor.id) else {
            return true;
        };
        descriptor.deprecation_date = Some(date.to_string());
        descriptor.recommended = false;
        if live
            .get(descriptor.id.as_str())
            .is_some_and(Option::is_some)
        {
            descriptor.last_verified_at = Some(snapshot.refreshed_at.clone());
        }
        if date < today {
            descriptor.lifecycle = ModelLifecycle::Removed;
            descriptor.available_to_credential = Some(false);
            snapshot.tombstones.push(descriptor.clone());
            return false;
        }
        descriptor.lifecycle = ModelLifecycle::Deprecated;
        true
    });
    snapshot.models.retain_mut(|entry| {
        let Some(date) = shutdown(&entry.id) else {
            return true;
        };
        entry.status = ModelLifecycleStatus::Deprecated;
        entry.recommended = false;
        date >= today
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{CompletionRequest, ProviderConfig, ProviderType, ReasoningEffort};

    fn provider() -> OpenAiProvider {
        OpenAiProvider::new(ProviderConfig {
            provider_type: ProviderType::OpenRouter,
            api_key: Some("catalog-test-key".into()),
            base_url: Some("https://openrouter.ai/api/v1".into()),
            org_id: None,
            timeout_secs: None,
            streaming: Default::default(),
        })
        .unwrap()
    }

    #[test]
    fn siliconflow_chat_discovery_scopes_only_the_official_provider_endpoint() {
        let mut provider = provider();
        provider.config.provider_type = ProviderType::SiliconFlow;
        provider.config.base_url = None;
        assert_eq!(
            provider.model_catalog_url().unwrap().as_str(),
            "https://api.siliconflow.cn/v1/models?sub_type=chat"
        );
        provider.config.base_url = Some("https://api.siliconflow.com/v1/".into());
        assert_eq!(
            provider.model_catalog_url().unwrap().as_str(),
            "https://api.siliconflow.com/v1/models?sub_type=chat"
        );
        provider.config.base_url = Some("https://tenant.example/v1".into());
        assert!(provider.model_catalog_url().unwrap().query().is_none());
        provider.config.provider_type = ProviderType::Custom;
        provider.config.base_url = Some("https://api.siliconflow.cn/v1".into());
        assert!(provider.model_catalog_url().unwrap().query().is_none());
    }

    #[test]
    fn custom_local_context_uses_the_served_model_row() {
        let mut provider = provider();
        provider.config.provider_type = ProviderType::Custom;
        provider.config.base_url = Some("https://inference.example.test/cluster/v1".into());
        let raw: Vec<RawModelEntry> = serde_json::from_value(serde_json::json!([
            {"id":"research/Llama", "max_model_len": 12288, "max_output_tokens": 2048},
            {"id":"team/Mistral", "context_window": 4096},
            {"id":"team/Gemma", "max_context_length": 262144}
        ]))
        .unwrap();
        let rows: Vec<_> = raw
            .into_iter()
            .map(|row| row.into_model(provider.catalog_preset_id()))
            .collect();
        let snapshot = snapshot_from_models(&provider, Some(&rows), None, None);
        let limits = |id| {
            crate::llm::model_contract::ResolvedCatalogLimits::from_snapshot(&snapshot, id)
                .unwrap()
                .limits
        };
        assert_eq!(limits("research/Llama").context_tokens, Some(12288));
        assert_eq!(limits("research/Llama").max_output_tokens, Some(2048));
        assert_eq!(limits("team/Mistral").context_tokens, Some(4096));
        assert_eq!(limits("team/Gemma").context_tokens, None);
    }

    #[tokio::test]
    async fn local_model_catalog_rejects_cyclic_or_empty_continuations() {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let local = OpenAiProvider::new(ProviderConfig {
            provider_type: ProviderType::Custom,
            base_url: Some(format!("http://{}/v1", listener.local_addr().unwrap())),
            api_key: None,
            org_id: None,
            timeout_secs: None,
            streaming: Default::default(),
        })
        .unwrap();
        let server = tokio::spawn(async move {
            for body in [
                r##"{"data":[{"id":"first"}],"links":{"next":"#fragment"}}"##,
                r#"{"data":[],"links":{"next":"?offset=2"}}"#,
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                crate::llm::test_http::read_body(&mut socket).await.unwrap();
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            }
        });
        for expected in ["pagination", "Empty model catalog page"] {
            assert!(
                matches!(local.discover_model_entries().await, Err(CoreError::Llm(message)) if message.contains(expected))
            );
        }
        server.await.unwrap();
    }

    #[test]
    fn gateway_listings_only_offer_their_available_chat_models() {
        let rows: Vec<RawModelEntry> = serde_json::from_value(serde_json::json!([
            {"id":"another-chat", "type":"language", "service_status":"available", "status":"online", "mode":"chat", "output_modalities":["text","decisions"]},
            {"id":"offline-chat", "type":"language", "service_status":"unavailable", "status":"offline"},
            {"id":"anthropic/claude-sonnet-5.6-batch", "type":"language"},
            {"id":"quality-evaluation", "type":"evaluation"},
            {"id":"live-audio", "type":"realtime"},
            {"id":"image-ranker", "type":"reranking", "mode":"rerank", "output_modalities":["rerank"]}
        ]))
        .unwrap();
        let ids = |preset| {
            rows.iter()
                .filter(|r| r.available_for_gateway_chat(preset))
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(Some("vercel-ai-gateway")),
            ["another-chat", "offline-chat"]
        );
        assert_eq!(ids(Some("qiniu-ai")), ["another-chat"]);
        for preset in [
            "friendli",
            "zenmux",
            "tencent-tokenhub-cn",
            "tencent-tokenhub-cn-sg",
            "tencent-tokenhub-intl",
        ] {
            assert_eq!(ids(Some(preset)), ["another-chat"], "{preset}");
        }
        assert_eq!(ids(None).len(), rows.len());
        for (id, us_available) in [
            ("MiniMax-M4", true),
            ("MiniMax-M4-Highspeed", true),
            ("MiniMax-M3.1-Flash", false),
            ("DeepSeek-Flash", false),
        ] {
            let row: RawModelEntry = serde_json::from_value(serde_json::json!({"id":id})).unwrap();
            assert_eq!(
                row.available_for_gateway_chat(Some("minimax-us")),
                us_available
            );
            assert!(row.available_for_gateway_chat(Some("minimax")));
        }
    }

    #[tokio::test]
    async fn helium_segment_limits_reach_the_budget_and_wire_without_refreshing_accounts() {
        use crate::llm::LlmProvider;

        let model = "google/gemini-helium";
        for (url, field) in [
            ("https://ai-gateway.vercel.sh/v1", "max_tokens"),
            ("https://zenmux.ai/api/v1", "max_completion_tokens"),
        ] {
            let mut gateway = provider();
            gateway.config.provider_type = ProviderType::OpenAi;
            gateway.config.base_url = Some(url.into());
            gateway.config.org_id = Some("segment-limit-fixture".into());
            let cache = account_cache(&gateway);
            for (advertised, expected) in [(1_048_576, 65_536), (0, 65_536), (8_192, 8_192)] {
                let row: RawModelEntry = serde_json::from_value(serde_json::json!({
                    "id":model, "type":"language", "max_tokens":advertised,
                    "output_modalities":["text"]
                }))
                .unwrap();
                let preset = gateway.catalog_preset_id();
                assert!(row.available_for_gateway_chat(preset));
                let row = row.into_model(preset);
                let picker =
                    snapshot_from_models(&gateway, Some(std::slice::from_ref(&row)), None, None);
                let selected = picker.descriptors.iter().find(|m| m.id == model).unwrap();
                assert_eq!(selected.limits.max_output_tokens, Some(expected), "{url}");
                *cache.lock().await = CachedDiscovery {
                    models: Some(Arc::new(vec![row])),
                    checked_at: Some(Instant::now()),
                    refresh_succeeded: true,
                    ..Default::default()
                };
                let limits = gateway.model_limits(model, true).await.unwrap().unwrap();
                assert_eq!(limits.limits.max_output_tokens, Some(expected), "{url}");
                for (requested, stream) in [(100_000, true), (512, false)] {
                    let request = CompletionRequest {
                        model: model.into(),
                        max_tokens: Some(requested),
                        ..Default::default()
                    };
                    let body = gateway.chat_body(&request, stream).await.unwrap();
                    let wire = serde_json::to_value(body).unwrap();
                    assert_eq!(wire[field], expected.min(u64::from(requested)), "{url}");
                }
            }
            let segment = |gateway: &OpenAiProvider| {
                gateway
                    .gateway_segment_limits(model)
                    .unwrap()
                    .limits
                    .max_output_tokens
            };
            let mut refreshing = cache.lock().await;
            assert_eq!(segment(&gateway), Some(65_536));
            refreshing.refresh_succeeded = false;
            drop(refreshing);
            assert_eq!(segment(&gateway), Some(65_536));
            {
                let mut stale = cache.lock().await;
                stale.refresh_succeeded = true;
                stale.checked_at = Instant::now().checked_sub(CATALOG_TTL);
            }
            assert_eq!(segment(&gateway), Some(65_536));
            cache.lock().await.checked_at = Some(Instant::now());
            assert_eq!(segment(&gateway), Some(8_192));
            gateway.config.api_key = Some("different-fixture-account".into());
            assert_eq!(segment(&gateway), Some(65_536));
            gateway.config.base_url = Some("https://tenant.example/v1".into());
            assert!(gateway.gateway_segment_limits(model).is_none());
        }
    }

    #[tokio::test]
    async fn public_gateway_picker_retains_endpoint_specific_model_metadata() {
        let id = "vendor/new-chat";
        for (url, fields, context, output) in [
            (
                "https://ai-gateway.vercel.sh/v1",
                serde_json::json!({
                    "type":"language", "context_window":1_000_000, "max_tokens":262_144,
                    "modalities":{"input":["text","image","pdf"],"output":["text"]},
                    "supported_parameters":["tools","reasoning","response_format"],
                    "reasoning_options":[{"type":"toggle"},{"type":"effort","values":["low","high"]},
                        {"type":"budget_tokens","min":1,"max":81920}]
                }),
                1_000_000,
                262_144,
            ),
            (
                "https://api.qnaigc.com/v1",
                serde_json::json!({
                    "service_status":"available", "context_length":1_000_000,"max_tokens":128_000
                }),
                1_000_000,
                128_000,
            ),
            (
                "https://api.friendli.ai/serverless/v1",
                serde_json::json!({
                    "mode":"chat", "context_length":1048576, "max_completion_tokens":65536,
                    "functionality":{"tool_call":true,"structured_output":false}
                }),
                1_048_576,
                65_536,
            ),
            (
                "https://zenmux.ai/api/v1",
                serde_json::json!({
                    "display_name":"New model", "context_length":1_000_000,"max_tokens":128_000,
                    "output_modalities":["text"]
                }),
                1_000_000,
                128_000,
            ),
        ] {
            let mut gateway = provider();
            gateway.config.provider_type = ProviderType::OpenAi;
            gateway.config.base_url = Some(url.to_owned());
            assert!(gateway.uses_gateway_picker_catalog());
            let preset_id = gateway.catalog_preset_id();
            let mut raw = fields;
            raw["id"] = serde_json::json!(id);
            let row: RawModelEntry = serde_json::from_value(raw).unwrap();
            assert!(row.available_for_gateway_chat(preset_id));
            let row = row.into_model(preset_id);
            let snapshot =
                snapshot_from_models(&gateway, Some(std::slice::from_ref(&row)), None, None);
            let model = snapshot.descriptors.iter().find(|m| m.id == id).unwrap();
            assert_eq!(model.limits.context_tokens, Some(context), "{url}");
            assert_eq!(model.limits.max_output_tokens, Some(output), "{url}");
            match preset_id {
                Some("vercel-ai-gateway") => {
                    assert!(model.input_modalities.contains(&ModelModality::File));
                    assert!(model.capabilities.vision && model.capabilities.tool_calling);
                    assert!(!model.capabilities.structured_output);
                    let reasoning = model.capabilities.reasoning.as_ref().unwrap();
                    assert_eq!(reasoning.effort_levels, ["none", "low", "high"]);
                    assert_eq!(reasoning.mode.as_deref(), Some("optional"));
                    let budget = reasoning.thinking_budget.as_ref().unwrap();
                    assert!(budget.enabled);
                    assert_eq!(
                        (budget.min_tokens, budget.max_tokens),
                        (Some(1), Some(81920))
                    );
                    let mut request = CompletionRequest {
                        model: id.into(),
                        reasoning_effort: Some(ReasoningEffort::High),
                        thinking_budget: Some(2_048),
                        ..Default::default()
                    };
                    let mut live_rows = vec![row];
                    for (name, options) in [
                        ("alibaba/qwen-3-14b", serde_json::json!([{"type":"toggle"}])),
                        (
                            "alibaba/qwen-3-32b",
                            serde_json::json!([{"type":"toggle"},{"type":"effort","values":["none","low","medium","high"]}]),
                        ),
                    ] {
                        let raw: RawModelEntry = serde_json::from_value(serde_json::json!({"id":name,"type":"language","supported_parameters":["reasoning"],"reasoning_options":options})).unwrap();
                        live_rows.push(raw.into_model(preset_id));
                    }
                    for name in ["openai/gpt-4o", "openai/gpt-4o-mini", "meta/llama-3.3-70b"] {
                        let raw: RawModelEntry = serde_json::from_value(serde_json::json!({"id":name,"type":"language","supported_parameters":["tools"]})).unwrap();
                        live_rows.push(raw.into_model(preset_id));
                    }
                    *account_cache(&gateway).lock().await = CachedDiscovery {
                        models: Some(Arc::new(live_rows)),
                        checked_at: Some(Instant::now()),
                        refresh_succeeded: true,
                        ..Default::default()
                    };
                    let wire = async |request: &CompletionRequest| {
                        serde_json::to_value(gateway.chat_body(request, true).await.unwrap())
                            .unwrap()
                    };
                    for (id, value, expected) in [
                        (
                            "alibaba/qwen-3-14b",
                            "none",
                            serde_json::json!({"enabled":false}),
                        ),
                        (
                            "alibaba/qwen-3-14b",
                            "on",
                            serde_json::json!({"enabled":true}),
                        ),
                        (
                            "alibaba/qwen-3-32b",
                            "none",
                            serde_json::json!({"effort":"none"}),
                        ),
                    ] {
                        let selected = ReasoningEffort::from_provider_wire(
                            ProviderType::OpenAi,
                            gateway.config.base_url.as_deref(),
                            value,
                        );
                        let req = crate::agent::AgentExecutor::normal_request_for_test(
                            Box::new(OpenAiProvider::new(gateway.config.clone()).unwrap()),
                            ProviderType::OpenAi,
                            id,
                            selected,
                        );
                        assert_eq!(wire(&req).await["reasoning"], expected);
                    }
                    assert_eq!(
                        wire(&request).await["reasoning"],
                        serde_json::json!({"enabled":true,"effort":"high"})
                    );
                    request.reasoning_effort = None;
                    assert_eq!(
                        wire(&request).await["reasoning"],
                        serde_json::json!({"enabled":true,"max_tokens":2048})
                    );
                    request.thinking_budget = None;
                    assert!(wire(&request).await.get("reasoning").is_none());
                    let mut recovery = CompletionRequest {
                        model: "alibaba/qwen-3-14b".into(),
                        reasoning_enabled: Some(false),
                        ..Default::default()
                    };
                    assert_eq!(
                        wire(&recovery).await["reasoning"],
                        serde_json::json!({"enabled":false})
                    );
                    recovery.model = "openai/gpt-4o".into();
                    assert!(wire(&recovery).await.get("reasoning").is_none());
                    let mut stale = CompletionRequest {
                        model: "openai/gpt-4o".into(),
                        reasoning_effort: Some(ReasoningEffort::Low),
                        ..Default::default()
                    };
                    assert!(gateway.chat_body(&stale, true).await.is_err());
                    stale.reasoning_effort = None;
                    stale.thinking_budget = Some(2048);
                    assert!(gateway.chat_body(&stale, true).await.is_err());
                    stale.model = "unknown/unlisted".into();
                    account_cache(&gateway).lock().await.refresh_succeeded = false;
                    assert!(gateway.chat_body(&stale, true).await.is_err());
                    stale.thinking_budget = None;
                    assert!(wire(&stale).await.get("reasoning").is_none());
                    for id in [
                        "openai/gpt-4o",
                        "openai/gpt-4o-mini",
                        "meta/llama-3.3-70b",
                        "unlisted",
                    ] {
                        let req = crate::agent::AgentExecutor::normal_request_for_test(
                            Box::new(OpenAiProvider::new(gateway.config.clone()).unwrap()),
                            ProviderType::OpenAi,
                            id,
                            None,
                        );
                        assert_eq!(req.reasoning_enabled, Some(true));
                        assert!(wire(&req).await.get("reasoning").is_none(), "{id}");
                    }
                }
                Some("friendli") => {
                    assert!(model.capabilities.tool_calling);
                    assert!(!model.capabilities.structured_output);
                }
                Some("zenmux") => assert_eq!(model.display_name, "New model"),
                _ => {}
            }
            gateway.config.base_url = Some("https://tenant.example/v1".into());
            assert!(!gateway.uses_gateway_picker_catalog());
        }
    }

    #[tokio::test]
    async fn alibaba_workspace_catalog_pages_keep_regional_models_and_filter_other_operations() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let mut account = provider();
        account.config.provider_type = ProviderType::AlibabaModelStudio;
        for region in [
            "cn-beijing",
            "ap-southeast-1",
            "cn-hongkong",
            "ap-northeast-1",
            "eu-central-1",
        ] {
            let host = format!("https://workspace-example.{region}.maas.aliyuncs.com");
            account.config.base_url = Some(format!("{host}/compatible-mode/v1"));
            assert_eq!(
                account.alibaba_catalog_url().unwrap().as_str(),
                format!("{host}/api/v1/models")
            );
        }
        for host in [
            "dashscope.aliyuncs.com",
            "dashscope-intl.aliyuncs.com",
            "dashscope-us.aliyuncs.com",
        ] {
            account.config.base_url = Some(format!("https://{host}/compatible-mode/v1"));
            assert_eq!(
                account.alibaba_catalog_url().unwrap().as_str(),
                format!("https://{host}/api/v1/models")
            );
        }
        for base in [
            "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
            "https://custom.example/compatible-mode/v1",
            "https://workspace-example.cn-beijing.maas.aliyuncs.com/other",
        ] {
            account.config.base_url = Some(base.into());
            assert!(account.alibaba_catalog_url().is_none());
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = reqwest::Url::parse(&format!(
            "http://{}/api/v1/models",
            listener.local_addr().unwrap()
        ))
        .unwrap();
        let server = tokio::spawn(async move {
            let embedding =
                serde_json::json!({"model":"workspace-embedding","capabilities":["ME"]});
            let chat = serde_json::json!({"model":"Tenant/Chat-Vision","capabilities":["TG","VU","Reasoning"],"features":["function-calling"],"model_info":{"context_window":128000},"inference_metadata":{"request_modality":["Text","Image"],"response_modality":["Text"]}});
            for (page_no, status, models, total) in [
                (1, "200 OK", vec![embedding], 2),
                (2, "200 OK", vec![chat.clone()], 2),
                (1, "403 Forbidden", vec![], 0),
                (1, "200 OK", vec![chat], 2),
                (2, "200 OK", vec![], 2),
                (1, "200 OK", vec![], 0),
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(&mut socket);
                let mut request = String::new();
                while !request.ends_with("\r\n\r\n") {
                    assert_ne!(reader.read_line(&mut request).await.unwrap(), 0);
                }
                let request = request.to_ascii_lowercase();
                assert!(request.contains(&format!("page_no={page_no} ")));
                assert!(request.contains("supports=inference&capabilities=tg"));
                assert!(request.contains("authorization: bearer catalog-test-key"));
                let body = serde_json::json!({"success":true,"output":{"page_no":page_no,"total":total,"models":models}}).to_string();
                let response = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let client = reqwest::Client::new();
        let models = alibaba::list(&account, &client, url.clone())
            .await
            .unwrap()
            .unwrap();
        assert!(alibaba::list(&account, &client, url.clone())
            .await
            .unwrap()
            .is_none());
        assert!(alibaba::list(&account, &client, url.clone()).await.is_err());
        assert!(alibaba::list(&account, &client, url)
            .await
            .unwrap()
            .unwrap()
            .is_empty());
        server.await.unwrap();
        assert_eq!(models.len(), 1);
        account.config.base_url = Some(
            "https://workspace-example.ap-northeast-1.maas.aliyuncs.com/compatible-mode/v1".into(),
        );
        let result = snapshot_from_models(&account, Some(&models), None, None);
        let chat = result
            .descriptors
            .iter()
            .find(|m| m.id == "Tenant/Chat-Vision")
            .unwrap();
        assert!(chat.capabilities.vision && chat.capabilities.tool_calling);
        assert!(chat.capabilities.reasoning.is_some());
        assert_eq!(chat.limits.context_tokens, Some(128000));
        assert_eq!(chat.regions, ["ap-northeast-1"]);
        assert_eq!(result.models[0].regions, ["ap-northeast-1"]);
    }

    #[test]
    fn openrouter_glm_shows_only_uploads_supported_by_chat() {
        let ids = [
            "z-ai/glm-5.4",
            "z-ai/glm-5.3-flash:tee",
            "~z-ai/glm-flash-latest:tee",
        ];
        let rows: Vec<ModelEntry> = ids
            .iter()
            .map(|id| {
                serde_json::from_value(serde_json::json!({
            "id": id, "architecture": {
                "input_modalities":["text","image","video","file"],"output_modalities":["text"]
            }
        })).unwrap()
            })
            .collect();
        let snapshot = snapshot_from_models(&provider(), Some(&rows), None, None);
        for id in ids {
            let model = snapshot.descriptors.iter().find(|m| m.id == id).unwrap();
            assert_eq!(
                model.input_modalities,
                [ModelModality::Text, ModelModality::Image]
            );
            assert!(!model.capabilities.video_input);
        }
    }

    #[test]
    fn openrouter_json_mode_alone_does_not_enable_json_schema() {
        let rows: ModelsResponse = serde_json::from_value(serde_json::json!({"data":[{
            "id":"recursive/flint-v1.1:free", "supported_parameters":["response_format", "tools"]
        }]}))
        .unwrap();
        let snapshot = snapshot_from_models(&provider(), Some(&rows.data), None, None);
        let model = snapshot
            .descriptors
            .iter()
            .find(|m| m.id == "recursive/flint-v1.1:free")
            .unwrap();
        assert!(model.capabilities.tool_calling);
        assert!(!model.capabilities.structured_output);
        assert_eq!(
            snapshot
                .models
                .iter()
                .find(|m| m.id == model.id)
                .unwrap()
                .supports_structured_output,
            Some(false)
        );
    }

    #[test]
    fn openrouter_catalog_preserves_future_model_capabilities_and_limits() {
        let models: ModelsResponse = serde_json::from_value(serde_json::json!({"data":[{
            "id":"google/future-gemini", "name":"Future Gemini", "supported_parameters":["tools","structured_outputs","reasoning"],
            "architecture":{"input_modalities":["text","image","file"],"output_modalities":["text"]},
            "context_length":1048576,"top_provider":{"max_completion_tokens":65536},
            "reasoning":{"mandatory":true,"supported_efforts":["low","high"],"default_effort":"high"}
        }]})).unwrap();
        let snapshot = snapshot_from_models(&provider(), Some(&models.data), None, None);
        let descriptor = snapshot
            .descriptors
            .iter()
            .find(|model| model.id == "google/future-gemini")
            .unwrap();
        assert!(descriptor.capabilities.tool_calling);
        assert!(descriptor.capabilities.vision);
        assert!(descriptor.capabilities.structured_output);
        assert_eq!(descriptor.limits.context_tokens, Some(1048576));
        assert_eq!(descriptor.limits.max_output_tokens, Some(65536));
        let reasoning = descriptor.capabilities.reasoning.as_ref().unwrap();
        assert_eq!(reasoning.mode.as_deref(), Some("always"));
        assert_eq!(reasoning.default_enabled, Some(true));
        assert_eq!(reasoning.effort_levels, ["low", "high"]);
        assert!(
            reasoning.thinking_budget.is_none(),
            "unadvertised controls are not invented"
        );
        let entry = snapshot
            .models
            .iter()
            .find(|entry| entry.id == descriptor.id)
            .unwrap();
        assert_eq!(entry.supports_tools, Some(true));
        assert_eq!(entry.reasoning_efforts, ["low", "high"]);
    }

    #[test]
    fn strata_reads_server_metadata_and_supports_optional_bearer_auth() {
        use crate::provider_registry::provider_type_for_parts;
        let mut config = provider().config;
        config.provider_type = ProviderType::Strata;
        config.base_url = None;
        config.api_key = None;
        let mut local = OpenAiProvider::new(config).unwrap();
        for (key, expected) in [
            (None, None),
            (Some(""), None),
            (Some("instance-key"), Some("Bearer instance-key")),
        ] {
            local.config.api_key = key.map(str::to_owned);
            let get = reqwest::Client::new().get(local.base_url());
            let request = local.request_headers(get, None).unwrap().build().unwrap();
            assert_eq!(
                request
                    .headers()
                    .get("authorization")
                    .map(|value| value.to_str().unwrap()),
                expected
            );
        }
        assert_eq!(
            provider_type_for_parts("custom", Some(local.base_url())),
            ProviderType::Custom
        );
        assert_eq!(
            provider_type_for_parts("strata", Some(local.base_url())),
            ProviderType::Strata
        );
        let raw: RawModelEntry = serde_json::from_value(serde_json::json!({
            "id":"served-alias", "status":{"value":"loaded"}, "context_length":32768,
            "limit":{"context":32768,"output":32760},
            "architecture":{"input_modalities":["text","image"],"output_modalities":["text"]}
        }))
        .unwrap();
        let models = [raw.into_model(local.catalog_preset_id())];
        let snapshot = snapshot_from_models(&local, Some(&models), None, None);
        let model = snapshot.descriptors.first().unwrap();
        assert_eq!(model.id, "served-alias");
        assert_eq!(model.limits.context_tokens, Some(32768));
        assert_eq!(model.limits.max_output_tokens, Some(32760));
        assert!(model.capabilities.vision);
    }

    #[test]
    fn deepseek_catalog_reads_declared_limits_and_effort_on_the_direct_endpoint() {
        let raw = serde_json::json!({
            "id": "deepseek-future", "name": "Future Flash",
            "context_window": 1048576, "max_output_tokens": 393216,
            "input_modalities": ["text", "image"], "output_modalities": ["text"],
            "effort": {"supported_levels": ["low", "high", "max"], "default_level": "high"}
        });
        let mut direct = provider();
        direct.config.provider_type = ProviderType::DeepSeek;
        direct.config.base_url = None;
        assert_eq!(direct.base_url(), "https://api.deepseek.com/v1");
        assert!(direct.uses_live_capability_catalog());
        let decode = |provider: &OpenAiProvider| {
            let row: RawModelEntry = serde_json::from_value(raw.clone()).unwrap();
            row.into_model(provider.catalog_preset_id())
        };
        let flash: RawModelEntry = serde_json::from_value(serde_json::json!({
            "id": "deepseek-flash", "name": "DeepSeek-V4.1-Flash"
        }))
        .unwrap();
        let models = [
            decode(&direct),
            flash.into_model(direct.catalog_preset_id()),
        ];
        let snapshot = snapshot_from_models(&direct, Some(&models), None, None);
        let flash = snapshot
            .descriptors
            .iter()
            .find(|m| m.id == "deepseek-flash")
            .unwrap();
        assert_eq!(flash.display_name, "DeepSeek V4.1 Flash 1214");
        assert!(flash.capabilities.vision && flash.capabilities.parallel_tool_calling);
        let entry = snapshot
            .descriptors
            .iter()
            .find(|m| m.id == "deepseek-future")
            .unwrap();
        assert_eq!(entry.limits.context_tokens, Some(1_048_576));
        assert_eq!(entry.limits.max_output_tokens, Some(393_216));
        assert!(entry.capabilities.vision);
        let effort = entry.capabilities.reasoning.as_ref().unwrap();
        assert_eq!(effort.effort_levels, ["low", "high", "max"]);
        assert_eq!(effort.default_effort.as_deref(), Some("high"));
        assert!(effort.thinking_budget.is_none());

        direct.config.base_url = Some("https://private.example/v1".into());
        assert!(!direct.uses_live_capability_catalog());
        let private = decode(&direct);
        assert!(private.context_length.is_none());
        assert!(private.max_output_tokens.is_none());
        assert!(private.reasoning.is_none());
    }

    #[tokio::test]
    async fn strata_model_aliases_and_confirmed_templates_drive_agent_requests() {
        use crate::llm::LlmProvider;
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let local = OpenAiProvider::new(ProviderConfig {
            provider_type: ProviderType::Strata,
            base_url: Some(format!(
                "http://{}/strata/v1",
                listener.local_addr().unwrap()
            )),
            api_key: Some("catalog-test-key".into()),
            org_id: None,
            timeout_secs: None,
            streaming: Default::default(),
        })
        .unwrap();
        let server = tokio::spawn(async move {
            let mut loaded = "qwen4";
            for _ in 0..7 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(&mut socket);
                let mut first = String::new();
                reader.read_line(&mut first).await.unwrap();
                let mut body_size = 0;
                let mut line = String::new();
                loop {
                    line.clear();
                    assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some((name, value)) = line.split_once(':') {
                        if name.eq_ignore_ascii_case("content-length") {
                            body_size = value.trim().parse::<usize>().unwrap();
                        }
                    }
                }
                reader.read_exact(&mut vec![0; body_size]).await.unwrap();
                let (status, body) = match first
                    .split_whitespace()
                    .take(2)
                    .collect::<Vec<_>>()
                    .as_slice()
                {
                    ["GET", "/strata/v1/models"] => (
                        "200 OK",
                        serde_json::json!({"data":[
                            {"id":"Qwen4-35B-A3B"}, {"id":"my-35b","alias_of":"Qwen4-35B-A3B"}, {"id":"another-loaded-name"}
                        ]}),
                    ),
                    ["GET", "/strata/props"] => ("404 Not Found", serde_json::json!({})),
                    ["GET", "/strata/health"] => (
                        "200 OK",
                        serde_json::json!({"service":"strata","family":loaded,"model":"Qwen4-35B-A3B","max_context":8192}),
                    ),
                    ["POST", "/strata/v1/chat/completions"] => {
                        loaded = "unrecognized-template";
                        (
                            "400 Bad Request",
                            serde_json::json!({"error":{"message":"template rejected reasoning_effort"}}),
                        )
                    }
                    _ => panic!("unexpected request {first}"),
                };
                let body = body.to_string();
                socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            }
        });
        let snapshot = local.discover_picker_catalog(None).await.unwrap().unwrap();
        assert!(snapshot.live_discovery_succeeded);
        for id in ["Qwen4-35B-A3B", "my-35b"] {
            let live = local.model_limits(id, false).await.unwrap().unwrap();
            assert_eq!(live.limits.context_tokens, Some(8192));
            let cap = snapshot
                .descriptors
                .iter()
                .find(|row| row.id == id)
                .unwrap()
                .capabilities
                .reasoning
                .as_ref()
                .unwrap();
            assert_eq!(cap.effort_levels, ["none", "low", "high", "xhigh"]);
            assert_eq!(cap.disabled_mode.as_deref(), Some("effort"));
            assert_eq!(cap.default_effort.as_deref(), Some("high"));
        }
        assert!(snapshot
            .descriptors
            .iter()
            .find(|row| row.id == "another-loaded-name")
            .unwrap()
            .capabilities
            .reasoning
            .is_none());
        assert!(local
            .model_limits("another-loaded-name", false)
            .await
            .unwrap()
            .unwrap()
            .limits
            .context_tokens
            .is_none());
        let request = |effort| {
            crate::agent::AgentExecutor::normal_request_for_test(
                Box::new(OpenAiProvider::new(local.config.clone()).unwrap()),
                ProviderType::Strata,
                "my-35b",
                effort,
            )
        };
        for (effort, level) in [
            (None, None),
            (Some(ReasoningEffort::None), Some("none")),
            (Some(ReasoningEffort::Low), Some("low")),
            (Some(ReasoningEffort::XHigh), Some("xhigh")),
        ] {
            let req = request(effort);
            for stream in [false, true] {
                let body =
                    serde_json::to_value(local.chat_body(&req, stream).await.unwrap()).unwrap();
                assert_eq!(body["reasoning_effort"].as_str(), level);
            }
        }
        let mut continuation = request(None);
        let calls = vec![super::super::ToolCallRequest {
            id: "call_1".into(),
            name: "weather".into(),
            arguments: "{}".into(),
            thought_signature: None,
        }];
        let mut prior = super::super::Message::text(super::super::Role::Assistant, "");
        prior.tool_calls = Some(calls.clone());
        let route = local.route_snapshot(&continuation);
        prior.set_provider_turn(crate::llm::provider_turn::ProviderTurnEnvelope::capture(
            "turn",
            "sample",
            route,
            "",
            Some("need weather"),
            Some("need weather"),
            calls,
            true,
        ));
        continuation.messages.extend([
            prior,
            super::super::Message::text_with_name(super::super::Role::Tool, "sunny", "call_1"),
        ]);
        let resumed =
            serde_json::to_value(local.chat_body(&continuation, false).await.unwrap()).unwrap();
        assert_eq!(resumed["messages"][1]["reasoning_content"], "need weather");
        continuation.model = "another-loaded-name".into();
        let other =
            serde_json::to_value(local.chat_body(&continuation, true).await.unwrap()).unwrap();
        assert!(other["messages"][1].get("reasoning_content").is_none());
        assert!(local
            .chat_body(&request(Some(ReasoningEffort::Medium)), true)
            .await
            .is_err());
        let error = local
            .complete(&request(Some(ReasoningEffort::Low)))
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("template rejected reasoning_effort"),
            "{error}"
        );
        let switched = local.discover_picker_catalog(None).await.unwrap().unwrap();
        assert!(switched
            .descriptors
            .iter()
            .all(|row| row.capabilities.reasoning.is_none()));
        assert!(local
            .chat_body(&request(Some(ReasoningEffort::Low)), false)
            .await
            .is_err());
        server.await.unwrap();

        // Model names are freely chosen on old servers. Even an exact-looking
        // Qwen4 ID must not grant controls unless the served template supports them.
        for family in [None, Some("unknown-family"), Some("legacy-qwen-template")] {
            let health: strata::StrataHealth = serde_json::from_value(
                serde_json::json!({"service":"strata","model":"Qwen4-35B-A3B","family":family}),
            )
            .unwrap();
            let mut models: Vec<ModelEntry> =
                serde_json::from_value(serde_json::json!([{"id":"Qwen4-35B-A3B"}])).unwrap();
            health.apply(&mut models);
            assert!(models[0].reasoning.is_none());
        }
    }

    #[tokio::test]
    async fn declared_gateway_and_custom_efforts_survive_agent_requests() {
        let mut custom = provider();
        custom.config.provider_type = ProviderType::Custom;
        custom.config.base_url = Some("https://private-efforts.example/v1".into());
        let mut router = provider();
        router.config.api_key = Some("gateway-effort-fixture".into());
        for (provider, model, rows) in [
            (
                &custom,
                "private",
                serde_json::json!([
                    {"id":"private","supported_parameters":["reasoning_effort"],"reasoning":{"supported_efforts":["none","Slow"],"mandatory":false}},
                    {"id":"other","reasoning":{"supported_efforts":["none","Slow"]}}
                ]),
            ),
            (
                &router,
                "qwen/qwen4-35b-a3b",
                serde_json::json!([
                    {"id":"qwen/qwen4-35b-a3b","supported_parameters":["reasoning"],"reasoning":{"supported_efforts":["none","low","high","xhigh"],"mandatory":false}}
                ]),
            ),
        ] {
            let cache = account_cache(provider);
            *cache.lock().await = CachedDiscovery {
                models: Some(Arc::new(serde_json::from_value(rows).unwrap())),
                checked_at: Some(Instant::now()),
                refresh_succeeded: true,
                ..Default::default()
            };
            let request = |model: &str, effort| {
                crate::agent::AgentExecutor::normal_request_for_test(
                    Box::new(OpenAiProvider::new(provider.config.clone()).unwrap()),
                    provider.config.provider_type,
                    model,
                    effort,
                )
            };
            for stream in [false, true] {
                let off = request(model, Some(ReasoningEffort::None));
                assert_eq!(off.reasoning_enabled, Some(false));
                let body =
                    serde_json::to_value(provider.chat_body(&off, stream).await.unwrap()).unwrap();
                let default = request(model, None);
                assert_eq!(default.reasoning_enabled, Some(true));
                let default =
                    serde_json::to_value(provider.chat_body(&default, stream).await.unwrap())
                        .unwrap();
                if provider.config.provider_type == ProviderType::OpenRouter {
                    assert_eq!(body["reasoning"], serde_json::json!({"effort":"none"}));
                    assert_ne!(default["reasoning"]["enabled"], false);
                    assert_ne!(default["reasoning"]["effort"], "none");
                } else {
                    assert_eq!(body["reasoning_effort"], "none");
                    assert!(default.get("reasoning_effort").is_none());
                    let native = ReasoningEffort::from_provider_wire(
                        ProviderType::Custom,
                        provider.config.base_url.as_deref(),
                        "Slow",
                    );
                    let body = serde_json::to_value(
                        provider
                            .chat_body(&request(model, native.clone()), stream)
                            .await
                            .unwrap(),
                    )
                    .unwrap();
                    assert_eq!(body["reasoning_effort"], "Slow");
                    assert!(provider
                        .chat_body(&request("other", native), stream)
                        .await
                        .is_err());
                    let manual = |value: &str| {
                        crate::context_policy::ModelContextPolicy {
                            manual_reasoning_effort: Some(value.into()),
                            ..Default::default()
                        }
                        .reasoning_fallback(
                            ProviderType::Custom,
                            provider.config.base_url.as_deref(),
                            "other",
                        )
                    };
                    let body = provider
                        .chat_body(&request("other", manual("Slow")), stream)
                        .await
                        .unwrap();
                    assert_eq!(body.reasoning_effort.as_deref(), Some("Slow"));
                    assert!(provider
                        .chat_body(&request("other", manual("Fast")), stream)
                        .await
                        .is_err());
                }
            }
        }
        let required = crate::agent::AgentExecutor::normal_request_for_test(
            Box::new(router),
            ProviderType::Anthropic,
            "claude-sonnet-5-5",
            Some(ReasoningEffort::None),
        );
        assert_eq!(required.reasoning_enabled, Some(true));
        assert!(required.reasoning_effort.is_none());
    }

    #[test]
    fn compatible_catalogs_use_the_configured_or_provider_owned_address() {
        let mut config = provider().config;
        for (kind, expected) in [
            (ProviderType::OpenAi, "https://api.openai.com/v1"),
            (ProviderType::OpenRouter, "https://openrouter.ai/api/v1"),
            (ProviderType::Moonshot, "https://api.moonshot.ai/v1"),
            (ProviderType::LmStudio, "http://127.0.0.1:1234/v1"),
            (ProviderType::Strata, "http://127.0.0.1:8080/v1"),
        ] {
            config.provider_type = kind;
            config.base_url = None;
            assert_eq!(
                OpenAiProvider::new(config.clone()).unwrap().base_url(),
                expected
            );
        }
        for kind in [ProviderType::Custom, ProviderType::AzureOpenAi] {
            config.provider_type = kind;
            config.base_url = None;
            assert!(
                matches!(OpenAiProvider::new(config.clone()), Err(CoreError::InvalidInput(message)) if message.contains("API base URL"))
            );
            let tenant = "https://tenant.example/v1";
            config.base_url = Some(tenant.into());
            assert_eq!(
                OpenAiProvider::new(config.clone()).unwrap().base_url(),
                tenant
            );
        }
    }

    #[test]
    fn native_shutdown_dates_apply_only_to_the_reporting_account_and_endpoint() {
        let today = chrono::Utc::now().date_naive().to_string();
        let expired = "gpt-5.2-pro-2025-12-11";
        let tombstone = "gpt-4.1-nano";
        let models: ModelsResponse = serde_json::from_value(serde_json::json!({"data":[
            {"id":"gpt-6.2-sol","shutdown_date":today},
            {"id":"gpt-6.2-astra","shutdown_date":"2027-02-31"},
            {"id":"gpt-5.2-pro","shutdown_date":null},
            {"id":expired,"shutdown_date":"2000-01-01"},
            {"id":tombstone,"shutdown_date":today}
        ]}))
        .unwrap();
        let mut direct = provider();
        direct.config.provider_type = ProviderType::OpenAi;
        direct.config.base_url = None;
        let snapshot =
            snapshot_from_models(&direct, Some(&models.data), None, Some("verified-only"));
        assert!(snapshot.capability_probe_succeeded);
        assert!(snapshot.models.iter().any(|m| m.id == "verified-only"));
        let sol = snapshot
            .descriptors
            .iter()
            .find(|m| m.id == "gpt-6.2-sol")
            .unwrap();
        assert_eq!(sol.lifecycle, ModelLifecycle::Deprecated);
        assert_eq!(sol.deprecation_date.as_deref(), Some(today.as_str()));
        for id in [expired, tombstone] {
            assert!(snapshot.models.iter().all(|m| m.id != id));
            assert!(snapshot
                .tombstones
                .iter()
                .any(|m| m.matches_id_or_alias(id) && m.lifecycle == ModelLifecycle::Removed));
        }
        assert!(snapshot.models.iter().any(|m| m.id == "gpt-5.2-pro"));
        assert!(!sol.recommended);
        assert_eq!(
            snapshot
                .models
                .iter()
                .find(|m| m.id == sol.id)
                .unwrap()
                .status,
            ModelLifecycleStatus::Deprecated
        );
        assert_eq!(
            snapshot
                .descriptors
                .iter()
                .find(|m| m.id == "gpt-6.2-astra")
                .unwrap()
                .lifecycle,
            ModelLifecycle::Active
        );
        let cache = account_cache(&direct);
        direct.config.org_id = Some("another-organization".into());
        assert!(!Arc::ptr_eq(&cache, &account_cache(&direct)));
        direct.config.base_url = Some("https://private.example/v1".into());
        assert!(!direct.uses_native_openai_catalog());
        let router = snapshot_from_models(&provider(), Some(&models.data), None, None);
        assert!(router
            .descriptors
            .iter()
            .all(|m| m.id != sol.id || m.deprecation_date.is_none()));
    }

    #[test]
    fn openrouter_live_catalog_retains_the_exact_contributor_disclosure() {
        let models: ModelsResponse = serde_json::from_value(serde_json::json!({"data":[
            {"id":UPSTAGE_CONTRIBUTOR_MODEL_ID,"name":"Upstage: Solar Pro 4 Contributor",
                "context_length":524288},
            {"id":"upstage/solar-mini-4-5","name":"New upstream Solar Mini name"}
        ]}))
        .unwrap();
        let provider = provider();
        let snapshot = snapshot_from_models(&provider, Some(&models.data), None, None);
        let contributor = snapshot
            .descriptors
            .iter()
            .find(|row| row.id == UPSTAGE_CONTRIBUTOR_MODEL_ID)
            .unwrap();
        assert!(contributor
            .display_name
            .contains("Upstage may use prompts and outputs"));
        assert_eq!(contributor.limits.context_tokens, Some(524288));
        assert!(!contributor.recommended);
        assert!(snapshot
            .models
            .iter()
            .any(|row| row.id == contributor.id && row.name == contributor.display_name));
        assert!(snapshot
            .models
            .iter()
            .any(|row| row.id == "upstage/solar-mini-4-5"
                && row.name == "New upstream Solar Mini name"));

        let mut alternate = provider;
        alternate.config.base_url = Some("https://private.example/v1".into());
        let alternate = snapshot_from_models(&alternate, Some(&models.data), None, None);
        assert!(alternate
            .models
            .iter()
            .any(|row| row.id == UPSTAGE_CONTRIBUTOR_MODEL_ID
                && row.name == "Upstage: Solar Pro 4 Contributor"));
    }

    #[test]
    fn openrouter_catalog_filters_batch_and_nonchat_models() {
        let models: ModelsResponse = serde_json::from_value(serde_json::json!({"data":[
            {"id":"chat","endpoints":["/api/v1/chat/completions"]},
            {"id":"batch:batch","endpoints":["/api/v1/batches"]},
            {"id":"responses-only","endpoints":["/api/v1/responses"]},
            {"id":"image","architecture":{"output_modalities":["image"]}},
            {"id":"gpt-4o-mini-transcribe-2025-03-20"},
            {"id":"voxtral-mini-tts-3-0"},
            {"id":"private-transcription","input_modalities":["audio"],"output_modalities":["text"]},
            {"id":"private-reranker","capabilities":{"completion_chat":false}},
            {"id":"Qwen/Qwen3-Reranker-0.6B"},
            {"id":"Qwen/Qwen3-VL-Reranker-8B"},
            {"id":"jina-ai/jina-reranker-v3.5","output_modalities":["text"]},
            {"id":"jina-ai/jina-colbert-v2"},
            {"id":"jina-ai/jina-decision-v1"},
            {"id":"jina-ai/jina-ocr-v1","output_modalities":["text"]},
            {"id":"another-embed","type":"embeddings"},
            {"id":"google/gemini-3.1-flash-image","architecture":{"output_modalities":["text","image"]}},
            {"id":"openai/gpt-audio","architecture":{"input_modalities":["text","audio"],"output_modalities":["text","audio"]}},
            {"id":"openai/gpt-5.4-image-2"}
        ]}))
        .unwrap();
        assert_eq!(
            models
                .data
                .iter()
                .filter(|model| model.supports_chat(false))
                .map(|model| model.id.as_str())
                .collect::<Vec<_>>(),
            [
                "chat",
                "jina-ai/jina-ocr-v1",
                "openai/gpt-audio",
                "openai/gpt-5.4-image-2"
            ]
        );
    }

    #[test]
    fn openrouter_catalog_missing_metadata_preserves_curated_facts() {
        let provider = provider();
        let fallback = snapshot_from_models(&provider, None, None, None);
        let models: ModelsResponse =
            serde_json::from_value(serde_json::json!({"data":[{"id":"google/gemini-4-carbon"}]}))
                .unwrap();
        let live = snapshot_from_models(&provider, Some(&models.data), None, None);
        let previous = fallback
            .descriptors
            .iter()
            .find(|model| model.id == models.data[0].id)
            .unwrap();
        let current = live
            .descriptors
            .iter()
            .find(|model| model.id == models.data[0].id)
            .unwrap();
        assert_eq!(current.capabilities, previous.capabilities);
        assert_eq!(current.limits, previous.limits);
        let withdrawn: ModelsResponse = serde_json::from_value(serde_json::json!({"data":[{"id":"google/gemini-4-carbon","supported_parameters":["tools"]}]})).unwrap();
        let withdrawn = snapshot_from_models(&provider, Some(&withdrawn.data), None, None);
        assert!(withdrawn
            .descriptors
            .iter()
            .find(|model| model.id == "google/gemini-4-carbon")
            .unwrap()
            .capabilities
            .reasoning
            .is_none());
    }

    #[tokio::test]
    async fn cloud_turn_uses_exact_route_without_waiting_for_catalog_and_honors_cached_limits() {
        use crate::llm::LlmProvider;
        let mut direct = provider();
        direct.config.provider_type = ProviderType::DeepSeek;
        direct.config.api_key = Some("preflight-fixture".into());
        direct.config.base_url = Some("https://api.deepseek.com".into());
        let model = "deepseek-flash";
        let cache = account_cache(&direct);
        let mut busy = cache.lock().await;
        let cached = tokio::time::timeout(
            Duration::from_millis(100),
            direct.model_preflight(model, true),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(cached.limits.unwrap().limits.context_tokens.is_some());
        assert!(direct
            .known_cloud_preflight("deepseek-flash:unknown")
            .is_none());
        assert!(direct
            .known_cloud_preflight("different-deployment")
            .is_none());
        let test_row: RawModelEntry = serde_json::from_value(serde_json::json!({
            "id":model,"context_window":64000,"max_output_tokens":4000,
            "architecture":{"input_modalities":["text"]}
        }))
        .unwrap();
        busy.models = Some(Arc::new(vec![test_row.into_model(Some("deepseek"))]));
        busy.checked_at = Some(Instant::now());
        busy.refresh_succeeded = true;
        drop(busy);
        let preflight = direct.model_preflight(model, false).await.unwrap();
        assert!(preflight.limits.is_none());
        assert_eq!(preflight.native_images, Some(false));
        let limits = direct.model_limits(model, true).await.unwrap().unwrap();
        assert_eq!(limits.limits.context_tokens, Some(64000));
        assert_eq!(limits.limits.max_output_tokens, Some(4000));
        direct.config.base_url = Some("https://private.example/v1".into());
        assert!(direct.known_cloud_preflight(model).is_none());
    }

    #[tokio::test]
    async fn openrouter_catalog_coalesces_pages_and_retains_last_good_after_failure() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let mut provider = provider();
        provider.config.base_url = Some(format!("http://{address}/v1"));
        let server = tokio::spawn(async move {
            for attempt in 0..3 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut chunk = [0; 4096];
                while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                    let count = socket.read(&mut chunk).await.unwrap();
                    assert!(count > 0);
                    request.extend_from_slice(&chunk[..count]);
                }
                let (status, body) = match attempt {
                    0 => (
                        "200 OK",
                        serde_json::json!({"data":[{"id":"catalog-page-one","supported_parameters":["tools"]}],"total_count":2,"links":{"next":"/v1/models?offset=1"}}),
                    ),
                    1 => {
                        assert!(String::from_utf8_lossy(&request)
                            .starts_with("GET /v1/models?offset=1 "));
                        (
                            "200 OK",
                            serde_json::json!({"data":[{"id":"catalog-page-two","supported_parameters":["tools"]}],"total_count":2}),
                        )
                    }
                    _ => (
                        "503 Service Unavailable",
                        serde_json::json!({"error":{"message":"catalog temporarily unavailable"}}),
                    ),
                };
                let body = body.to_string();
                socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            }
        });
        let (first, concurrent) = tokio::join!(
            provider.live_capability_catalog_snapshot(),
            provider.live_capability_catalog_snapshot()
        );
        let first = first.unwrap();
        assert!(first.live_discovery_succeeded);
        assert_eq!(first.refreshed_at, concurrent.unwrap().refreshed_at);
        assert!(first
            .descriptors
            .iter()
            .any(|model| model.id == "catalog-page-two" && model.capabilities.tool_calling));
        let cache = account_cache(&provider);
        cache.lock().await.checked_at = Some(Instant::now() - CATALOG_TTL);
        let stale = provider.live_capability_catalog_snapshot().await.unwrap();
        assert!(!stale.live_discovery_succeeded);
        assert_eq!(stale.refreshed_at, first.refreshed_at);
        assert!(stale
            .descriptors
            .iter()
            .any(|model| model.id == "catalog-page-two"));
        let cooldown = provider.live_capability_catalog_snapshot().await.unwrap();
        assert!(!cooldown.live_discovery_succeeded);
        server.await.unwrap();
        provider.config.api_key = Some("different-catalog-account".into());
        assert!(
            !Arc::ptr_eq(&cache, &account_cache(&provider)),
            "credentials isolate catalog caches"
        );
    }
}
