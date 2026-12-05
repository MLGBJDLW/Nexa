//! Metadata returned by Strata and llama.cpp-compatible runtimes.
use super::{CoreError, ModelEntry, OpenAiProvider, Reasoning};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::Value;
use std::time::Duration;

#[derive(Deserialize)]
pub(super) struct StrataHealth {
    service: String,
    model: String,
    family: Option<String>,
    max_context: Option<u32>,
    #[serde(skip)]
    legacy_template: bool,
}

impl StrataHealth {
    pub(super) fn apply(&self, models: &mut [ModelEntry]) {
        if self.service != "strata" {
            return;
        }
        // These are the distinct template settings, not all the spellings accepted
        // by the HTTP parser. In particular 'medium' equals 'high' on Qwen4.
        let (levels, default): (&[&str], &str) = match self.family.as_deref() {
            None if self.legacy_template => (&["none", "low", "medium", "high"], "high"),
            Some("qwen4") => (&["none", "low", "high", "xhigh"], "high"),
            Some("hy4-flash") => (&["none", "low", "high", "max"], "high"),
            Some("hy4") => (&["none", "high", "max"], "high"),
            Some("inkling2") => (&["none", "minimal", "low", "medium", "high", "max"], "low"),
            Some("ling32") => (&["none", "on"], "on"),
            _ => (&[], ""),
        };
        for model in models {
            if !model.matches_runtime_name(&self.model) {
                continue;
            }
            if let Some(capacity) = self.max_context.filter(|n| *n > 0).map(u64::from) {
                model.context_length =
                    Some(model.context_length.map_or(capacity, |n| n.min(capacity)));
            }
            if levels.is_empty() {
                continue;
            }
            let reasoning = model.reasoning.get_or_insert_with(Reasoning::default);
            reasoning.mandatory.get_or_insert(false);
            if reasoning.supported_efforts.is_none() {
                reasoning.strata_toggle = self.family.as_deref() == Some("ling32");
                reasoning.supported_efforts =
                    Some(levels.iter().map(|s| (*s).to_owned()).collect());
                if self.family.as_deref() != Some("ling32") {
                    reasoning
                        .default_effort
                        .get_or_insert_with(|| default.into());
                }
            }
            reasoning.supports_max_tokens.get_or_insert(true);
        }
    }
}

#[derive(Deserialize)]
struct RuntimeProperties {
    model_alias: String,
    #[serde(default)]
    default_generation_settings: Value,
    #[serde(default)]
    chat_template_caps: Value,
    chat_template: Option<String>,
}

impl RuntimeProperties {
    fn confirms_legacy_template(&self, model: &str) -> bool {
        self.model_alias == model
            && self.chat_template.as_deref().is_some_and(|template| {
                template.contains("resolved_reasoning_effort not in ('xhigh', 'medium', 'low')")
                    && template.contains("enable_thinking is undefined or enable_thinking is true")
            })
    }

    fn apply(&self, models: &mut [ModelEntry]) {
        if self.model_alias.trim().is_empty() {
            return;
        }
        let caps = &self.chat_template_caps;
        let supported = caps["supports_reasoning_effort"].as_bool();
        for model in models
            .iter_mut()
            .filter(|m| m.matches_runtime_name(&self.model_alias))
        {
            if let Some(window) = self.default_generation_settings["n_ctx"]
                .as_u64()
                .filter(|n| *n > 0)
            {
                model.context_length = Some(model.context_length.map_or(window, |n| n.min(window)));
            }
            let levels = caps["reasoning_effort_levels"].as_array();
            if levels.is_none() && supported != Some(false) {
                continue;
            }
            let mut accepted = Vec::new();
            if supported != Some(false) {
                let rejected = caps["reasoning_effort_rejected"].as_array();
                for level in levels.into_iter().flatten().filter_map(Value::as_str) {
                    if !level.trim().is_empty()
                        && !rejected.is_some_and(|r| r.iter().any(|v| v == level))
                        && !accepted.iter().any(|v| v == level)
                    {
                        accepted.push(level.to_owned());
                    }
                }
            }
            let reasoning = model.reasoning.get_or_insert_with(Reasoning::default);
            reasoning.runtime_effort = !accepted.is_empty();
            reasoning.strata_toggle = false;
            reasoning.default_effort = self.default_generation_settings["reasoning_effort"]
                .as_str()
                .or_else(|| self.default_generation_settings["params"]["reasoning_effort"].as_str())
                .or(reasoning.default_effort.as_deref())
                .filter(|v| accepted.iter().any(|s| s == v))
                .map(str::to_owned);
            reasoning.supported_efforts = Some(accepted);
        }
    }
}

impl OpenAiProvider {
    async fn runtime_property<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        let read = async {
            let catalog = self.model_catalog_url().ok()?;
            let directory = if catalog.path().ends_with("/v1/models") {
                "../"
            } else {
                "./"
            };
            let url = catalog.join(directory).ok()?.join(name).ok()?;
            let client = self.transport.for_request().ok()?.client();
            self.fetch_catalog_response(&client, &url)
                .await
                .ok()?
                .error_for_status()
                .ok()?
                .json::<T>()
                .await
                .ok()
        };
        tokio::time::timeout(Duration::from_secs(2), read)
            .await
            .ok()
            .flatten()
    }

    pub(super) async fn strata_picker_models(&self) -> Result<Vec<ModelEntry>, CoreError> {
        let (models, health, props) = tokio::join!(
            self.discover_model_entries(),
            self.runtime_property::<StrataHealth>("health"),
            self.runtime_property::<RuntimeProperties>("props")
        );
        let mut models = models?;
        if let Some(mut health) = health {
            health.legacy_template = props
                .as_ref()
                .is_some_and(|props| props.confirms_legacy_template(&health.model));
            health.apply(&mut models);
        }
        if let Some(props) = props {
            props.apply(&mut models);
        }
        Ok(models)
    }

    pub(super) async fn custom_runtime_models(&self) -> Result<Vec<ModelEntry>, CoreError> {
        let mut models = self.discover_model_entries().await?;
        if models.iter().any(|model| model.llama_runtime) {
            if let Some(props) = self.runtime_property::<RuntimeProperties>("props").await {
                props.apply(&mut models);
            }
        }
        Ok(models)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{
        CompletionRequest, LlmProvider, ProviderConfig, ProviderType, ReasoningEffort,
    };
    use serde_json::json;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    #[test]
    fn runtime_metadata_keeps_catalog_capacity_and_honors_explicitly_disabled_efforts() {
        let row: super::super::RawModelEntry = serde_json::from_value(json!({
            "id":"served", "meta":{"n_ctx":4096,"n_ctx_train":131072},
            "reasoning":{"supported_efforts":["low","high"],"default_effort":"high"}
        }))
        .unwrap();
        let mut model = row.into_model(Some("strata"));
        assert_eq!(model.context_length, Some(4096));
        let props: RuntimeProperties = serde_json::from_value(json!({
            "model_alias":"served", "default_generation_settings":{"n_ctx":0},
            "chat_template_caps":{"supports_reasoning_effort":false,"reasoning_effort_levels":["high"]}
        })).unwrap();
        props.apply(std::slice::from_mut(&mut model));
        assert_eq!(model.context_length, Some(4096));
        let reasoning = model.reasoning.unwrap();
        assert_eq!(reasoning.supported_efforts, Some(Vec::new()));
        assert_eq!(reasoning.default_effort, None);
        assert_eq!(reasoning.advertised_effort("high"), None);
    }

    #[tokio::test]
    async fn llama_runtime_catalog_and_requests_use_the_served_slot_and_template_levels() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/worker/v1", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            loop {
                let (mut client, _) = listener.accept().await.unwrap();
                let mut request = String::new();
                BufReader::new(&mut client)
                    .read_line(&mut request)
                    .await
                    .unwrap();
                let body = match request.split_whitespace().nth(1).unwrap() {
                    "/worker/v1/models" => json!({"data":[
                        {"id":"chat-alias","aliases":["loaded-model"],"meta":{"n_ctx":262144,"n_ctx_train":1048576}},
                        {"id":"other","meta":{"n_ctx_train":1048576}}
                    ]}),
                    "/worker/health" => json!({"status":"ok"}),
                    "/worker/props" => json!({"model_alias":"loaded-model",
                        "default_generation_settings":{"n_ctx":131072},
                        "chat_template_caps":{"supports_reasoning_effort":true,
                            "reasoning_effort_levels":["low","high","xhigh","high","medium"],
                            "reasoning_effort_rejected":["minimal","medium","max"]}}),
                    path => panic!("unexpected request {path}"),
                }.to_string();
                client.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            }
        });
        for provider_type in [ProviderType::Strata, ProviderType::Custom] {
            let local = OpenAiProvider::new(ProviderConfig {
                provider_type,
                base_url: Some(url.clone()),
                api_key: None,
                org_id: None,
                timeout_secs: None,
                streaming: Default::default(),
            })
            .unwrap();
            let catalog = local.discover_picker_catalog(None).await.unwrap().unwrap();
            let loaded = catalog
                .descriptors
                .iter()
                .find(|r| r.id == "chat-alias")
                .unwrap();
            assert_eq!(loaded.limits.context_tokens, Some(131072));
            let reasoning = loaded.capabilities.reasoning.as_ref().unwrap();
            assert_eq!(reasoning.effort_levels, ["low", "high", "xhigh"]);
            assert_eq!(reasoning.default_effort, None);
            let other = catalog
                .descriptors
                .iter()
                .find(|r| r.id == "other")
                .unwrap();
            assert!(other.capabilities.reasoning.is_none());
            assert_eq!(other.limits.context_tokens, None);
            let limits = local
                .model_limits("chat-alias", false)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(limits.limits.context_tokens, Some(131072));
            let request = CompletionRequest {
                model: "chat-alias".into(),
                reasoning_effort: Some(ReasoningEffort::XHigh),
                ..Default::default()
            };
            for streaming in [false, true] {
                let body =
                    serde_json::to_value(local.chat_body(&request, streaming).await.unwrap())
                        .unwrap();
                assert_eq!(body["reasoning_effort"], "xhigh");
            }
            assert_eq!(local.declared_effort("chat-alias", "medium").await, None);
        }
        server.abort();
    }
}
