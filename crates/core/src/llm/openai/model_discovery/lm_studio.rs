use super::*;

#[derive(Deserialize)]
struct Instance {
    id: String,
    #[serde(default)]
    config: serde_json::Value,
}

#[derive(Deserialize)]
struct NativeModel {
    key: String,
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    loaded_instances: Vec<Instance>,
    #[serde(default)]
    capabilities: serde_json::Value,
}

impl NativeModel {
    fn apply(&self, row: &mut ModelEntry) {
        if let Some(capacity) = self.loaded_context(&row.id) {
            row.limit_context(capacity);
        } else {
            row.context_length = None;
        }
        // The native chat endpoint's "reasoning" option is not supported by
        // every Chat Completions runtime. Require its wire declaration as well.
        if row.declares_wire_effort() {
            let native = &self.capabilities["reasoning"];
            if let Some(options) = native["allowed_options"].as_array() {
                let reasoning = row.reasoning.get_or_insert_with(Reasoning::default);
                let levels = reasoning.supported_efforts.get_or_insert_with(|| {
                    options
                        .iter()
                        .filter_map(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_owned)
                        .collect()
                });
                if let Some(default) = native["default"]
                    .as_str()
                    .filter(|v| levels.iter().any(|s| s == v))
                {
                    reasoning
                        .default_effort
                        .get_or_insert_with(|| default.to_owned());
                }
            }
        }
    }

    fn loaded_context(&self, id: &str) -> Option<u64> {
        let capacity = |instance: &Instance| {
            instance.config["context_length"]
                .as_u64()
                .filter(|n| *n > 0)
        };
        // Requests by model key can be dispatched to any of its instances.
        // All candidate instances must have a known allocation.
        if self.key == id {
            return self
                .loaded_instances
                .iter()
                .map(capacity)
                .collect::<Option<Vec<_>>>()?
                .into_iter()
                .min();
        }
        self.loaded_instances
            .iter()
            .find(|instance| instance.id == id)
            .and_then(capacity)
    }
}

impl OpenAiProvider {
    pub(super) async fn lm_studio_models(&self) -> Result<Vec<ModelEntry>, CoreError> {
        #[derive(Deserialize)]
        struct Models {
            #[serde(deserialize_with = "catalog_response::model_rows")]
            models: Vec<NativeModel>,
        }
        let (rows, native) = tokio::join!(
            self.discover_model_entries(),
            self.runtime_property::<Models>("api/v1/models")
        );
        if let Some(native) = native {
            let mut rows = rows.unwrap_or_default();
            for model in native.models.into_iter().filter(|model| {
                model
                    .kind
                    .as_deref()
                    .is_none_or(|kind| matches!(kind, "llm" | "vlm"))
            }) {
                for id in std::iter::once(&model.key)
                    .chain(model.loaded_instances.iter().map(|instance| &instance.id))
                {
                    if let Some(row) = rows.iter_mut().find(|row| &row.id == id) {
                        model.apply(row);
                    } else if model.loaded_context(id).is_some() {
                        let mut row = RawModelEntry {
                            id: id.clone(),
                            fields: Default::default(),
                        }
                        .into_model(None);
                        model.apply(&mut row);
                        rows.push(row);
                    }
                }
            }
            return Ok(rows);
        }
        let mut rows = rows?;
        // Older servers can report the loaded allocation in the v0 catalog.
        // max_context_length on unloaded rows is only the training ceiling.
        if let Some(legacy) = self
            .runtime_property::<ModelsResponse<serde_json::Value>>("api/v0/models")
            .await
        {
            for model in legacy.data {
                if let Some(row) = rows
                    .iter_mut()
                    .find(|r| model["id"].as_str() == Some(&r.id))
                {
                    match model["state"].as_str() {
                        Some("loaded") => {
                            if let Some(capacity) = model["loaded_context_length"].as_u64() {
                                row.limit_context(capacity);
                            }
                        }
                        Some("not-loaded") => row.context_length = None,
                        _ => {}
                    }
                }
            }
        }
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_context_matches_loaded_instances_and_ignores_training_maximum() {
        let model: NativeModel = serde_json::from_value(serde_json::json!({
            "key":"tenant/other-model", "max_context_length":262144,
            "loaded_instances":[
                {"id":"worker-b","config":{"context_length":32768}},
                {"id":"worker-a","config":{"context_length":4096}}
            ]
        }))
        .unwrap();
        assert_eq!(model.loaded_context("worker-b"), Some(32768));
        assert_eq!(model.loaded_context("tenant/other-model"), Some(4096));
        assert_eq!(model.loaded_context("different-model"), None);
    }

    #[tokio::test]
    async fn read_remote_native_or_legacy_metadata_for_the_selected_model_and_wire() {
        use crate::llm::{ProviderConfig, ProviderType};
        use serde_json::json;
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        for legacy in [false, true] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/tenant/v1", listener.local_addr().unwrap());
            let server = tokio::spawn(async move {
                loop {
                    let (mut client, _) = listener.accept().await.unwrap();
                    let mut request = String::new();
                    BufReader::new(&mut client)
                        .read_line(&mut request)
                        .await
                        .unwrap();
                    let (status, response) = match request.split_whitespace().nth(1) {
                        Some("/tenant/v1/models") => (
                            200,
                            json!({"data":[
                                {"id":"model","supported_parameters":["reasoning_effort"],"context_window":65536},
                                {"id":"another","context_length":131072}
                            ]}),
                        ),
                        Some("/tenant/api/v1/models") if legacy => (404, json!({})),
                        Some("/tenant/api/v1/models") => (
                            200,
                            json!({"models":[
                                {"key":"model","type":"llm","loaded_instances":[{"id":"slot","config":{"context_length":4096}}],
                                 "capabilities":{"reasoning":{"allowed_options":["low","high"],"default":"low"}}},
                                {"key":"another","type":"vlm","loaded_instances":[],
                                 "capabilities":{"reasoning":{"allowed_options":["on","off"]}}}
                            ]}),
                        ),
                        Some("/tenant/api/v0/models") if legacy => (
                            200,
                            json!({"data":[
                                {"id":"model","state":"loaded","loaded_context_length":8192,"max_context_length":262144},
                                {"id":"another","state":"not-loaded","max_context_length":131072}
                            ]}),
                        ),
                        path => panic!("unexpected request {path:?}"),
                    };
                    let body = response.to_string();
                    client.write_all(format!("HTTP/1.1 {status} status\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
                }
            });
            let local = OpenAiProvider::new(ProviderConfig {
                provider_type: ProviderType::LmStudio,
                base_url: Some(url),
                api_key: None,
                org_id: None,
                timeout_secs: None,
                streaming: Default::default(),
            })
            .unwrap();
            let rows = local.lm_studio_models().await.unwrap();
            let row = rows.iter().find(|r| r.id == "model").unwrap();
            assert_eq!(row.context_length, Some(if legacy { 8192 } else { 4096 }));
            let other = rows.iter().find(|r| r.id == "another").unwrap();
            assert_eq!(other.context_length, None);
            assert!(other.reasoning.is_none());
            if !legacy {
                assert_eq!(
                    row.reasoning
                        .as_ref()
                        .unwrap()
                        .advertised_effort("high")
                        .as_deref(),
                    Some("high")
                );
                assert_eq!(
                    rows.iter().find(|r| r.id == "slot").unwrap().context_length,
                    Some(4096)
                );
            }
            server.abort();
        }
    }
}
