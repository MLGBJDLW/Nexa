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
}

impl NativeModel {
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
            models: Vec<NativeModel>,
        }
        let native = async {
            let url = self.model_catalog_url().ok()?;
            let path = if url.path().ends_with("/v1/models") {
                "../api/v1/models"
            } else {
                "api/v1/models"
            };
            let url = url.join(path).ok()?;
            let client = self.transport.for_request().ok()?.client();
            self.fetch_catalog_response(&client, &url)
                .await
                .ok()?
                .error_for_status()
                .ok()?
                .json::<Models>()
                .await
                .ok()
        };
        let (rows, native) = tokio::join!(
            self.discover_model_entries(),
            tokio::time::timeout(Duration::from_secs(2), native)
        );
        let mut rows = rows?;
        if let Ok(Some(native)) = native {
            for model in native
                .models
                .into_iter()
                .filter(|model| model.kind.as_deref().is_none_or(|kind| kind == "llm"))
            {
                for id in std::iter::once(&model.key)
                    .chain(model.loaded_instances.iter().map(|instance| &instance.id))
                {
                    if let Some(row) = rows.iter_mut().find(|row| &row.id == id) {
                        row.context_length = model.loaded_context(id);
                    } else if let Some(capacity) = model.loaded_context(id) {
                        let mut row = RawModelEntry {
                            id: id.clone(),
                            fields: Default::default(),
                        }
                        .into_model(None);
                        row.context_length = Some(capacity);
                        rows.push(row);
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
}
