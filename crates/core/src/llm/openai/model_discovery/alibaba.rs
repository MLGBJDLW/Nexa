use super::{Architecture, CoreError, ModelEntry, OpenAiProvider, Reasoning};
use crate::llm::ProviderType;
use serde::Deserialize;
use std::collections::HashSet;

impl OpenAiProvider {
    pub(in crate::llm::openai) fn alibaba_catalog_url(&self) -> Option<reqwest::Url> {
        if !matches!(
            self.config.provider_type,
            ProviderType::Qwen | ProviderType::AlibabaModelStudio
        ) {
            return None;
        }
        let base = self.base_url();
        let mut url = reqwest::Url::parse(base).ok()?;
        if crate::provider_catalog::alibaba_workspace_region(base).is_none()
            && url.as_str() != "https://dashscope-us.aliyuncs.com/compatible-mode/v1"
        {
            return None;
        }
        url.set_path("/api/v1/models");
        Some(url)
    }
}

#[derive(Deserialize)]
struct Response {
    success: bool,
    output: Option<Page>,
}

#[derive(Deserialize)]
struct Page {
    page_no: usize,
    total: usize,
    models: Vec<Model>,
}

#[derive(Deserialize)]
struct Model {
    model: String,
    name: Option<String>,
    capabilities: Option<Vec<String>>,
    features: Option<Vec<String>>,
    inference_metadata: Option<Modalities>,
    model_info: Option<Limits>,
}

#[derive(Deserialize)]
struct Modalities {
    request_modality: Option<Vec<String>>,
    response_modality: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct Limits {
    context_window: Option<u64>,
    max_output_tokens: Option<u64>,
}

impl Model {
    fn into_chat(self) -> Option<ModelEntry> {
        let capabilities = self.capabilities?;
        if !capabilities
            .iter()
            .any(|c| matches!(c.as_str(), "TG" | "VU" | "Multimodal-Omni" | "Reasoning"))
        {
            return None;
        }
        let has_reasoning = capabilities.iter().any(|value| value == "Reasoning");
        let normalize = |values: Vec<String>| {
            values
                .into_iter()
                .map(|value| value.to_ascii_lowercase())
                .collect()
        };
        let entry = ModelEntry {
            id: self.model,
            name: self.name,
            architecture: self.inference_metadata.map(|metadata| Architecture {
                input_modalities: metadata.request_modality.map(normalize),
                output_modalities: metadata.response_modality.map(normalize),
            }),
            context_length: self
                .model_info
                .as_ref()
                .and_then(|info| info.context_window),
            max_output_tokens: self.model_info.and_then(|info| info.max_output_tokens),
            supported_parameters: self.features.map(|features| {
                let mut parameters = Vec::new();
                if features.iter().any(|feature| feature == "function-calling") {
                    parameters.push("tools".into());
                }
                if features
                    .iter()
                    .any(|feature| feature == "structured-outputs")
                {
                    parameters.push("response_format".into());
                }
                if has_reasoning {
                    parameters.push("reasoning".into());
                }
                parameters
            }),
            reasoning: has_reasoning.then(Reasoning::default),
            endpoints: None,
            operation: None,
            completion_chat: None,
            shutdown_date: None,
        };
        entry.supports_chat(false).then_some(entry)
    }
}

pub(super) async fn list(
    provider: &OpenAiProvider,
    client: &reqwest::Client,
    mut url: reqwest::Url,
) -> Result<Option<Vec<ModelEntry>>, CoreError> {
    let mut rows = Vec::new();
    let mut ids = HashSet::new();
    let mut received = 0;
    for page_no in 1usize.. {
        url.query_pairs_mut()
            .clear()
            .append_pair("supports", "inference")
            .append_pair("capabilities", "TG")
            .append_pair("capabilities", "VU")
            .append_pair("capabilities", "Reasoning")
            .append_pair("capabilities", "Multimodal-Omni")
            .append_pair("page_size", "50")
            .append_pair("page_no", &page_no.to_string());
        let response = provider.fetch_catalog_response(client, &url).await?;
        // Some inference keys or older workspaces only expose the compatible catalog.
        if page_no == 1 && matches!(response.status().as_u16(), 401 | 403 | 404 | 405) {
            return Ok(None);
        }
        let response: Response = provider.decode_catalog_page(response).await?;
        let page = response
            .output
            .filter(|page| response.success && page.page_no == page_no)
            .ok_or_else(|| CoreError::Llm("Invalid Model Studio catalog page".into()))?;
        if page.models.is_empty() && received < page.total {
            return Err(CoreError::Llm("Incomplete Model Studio catalog".into()));
        }
        received += page.models.len();
        rows.extend(
            page.models
                .into_iter()
                .filter_map(Model::into_chat)
                .filter(|row| ids.insert(row.id.clone())),
        );
        if received >= page.total {
            break;
        }
    }
    Ok(Some(rows))
}
