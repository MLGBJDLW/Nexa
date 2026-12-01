//! Shared image provider/model preset catalog.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageProviderPreset {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub api_style: String,
    pub base_url: String,
    pub requires_api_key: bool,
    pub description: String,
    pub models: Vec<ImageModelPreset>,
    pub size_options: Vec<ImageSizeOption>,
    pub quality_options: Vec<String>,
    pub output_formats: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageModelPreset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub recommended: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality_options: Option<Vec<String>>,
    #[serde(flatten)]
    pub metadata: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageSizeOption {
    pub value: String,
    pub label: String,
}

const IMAGE_PROVIDER_PRESETS_JSON: &str =
    include_str!("../../../shared/image-provider-presets.json");

pub fn load_image_provider_presets() -> Result<Vec<ImageProviderPreset>, serde_json::Error> {
    serde_json::from_str(IMAGE_PROVIDER_PRESETS_JSON)
}

pub(crate) fn bundled_image_provider_presets() -> &'static [ImageProviderPreset] {
    static PRESETS: std::sync::LazyLock<Vec<ImageProviderPreset>> =
        std::sync::LazyLock::new(|| load_image_provider_presets().unwrap_or_default());
    &PRESETS
}

pub(crate) fn retired_image_model(base_url: &str, model: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base_url.trim().trim_end_matches('/')) else {
        return false;
    };
    bundled_image_provider_presets().iter().any(|preset| {
        preset.base_url == url.as_str()
            && preset.models.iter().any(|entry| {
                entry.id == model && entry.metadata.get("status").is_some_and(|s| s == "removed")
            })
    })
}

pub fn find_image_provider_preset(
    provider: &str,
    api_style: Option<&str>,
    base_url: Option<&str>,
) -> Option<ImageProviderPreset> {
    let presets = bundled_image_provider_presets();
    let provider = provider.trim();
    let api_style = api_style.map(str::trim).unwrap_or("");
    let normalized_base_url = normalize_base_url(base_url);

    if !normalized_base_url.is_empty() {
        if let Some(preset) = presets.iter().find(|preset| {
            preset.provider == provider
                && (api_style.is_empty() || preset.api_style == api_style)
                && normalize_base_url(Some(&preset.base_url)) == normalized_base_url
        }) {
            return Some(preset.clone());
        }
    }

    let mut matches = presets.iter().filter(|preset| {
        preset.provider == provider && (api_style.is_empty() || preset.api_style == api_style)
    });
    let first = matches.next()?;
    matches.next().is_none().then(|| first.clone())
}

pub fn default_image_model(
    provider: &str,
    api_style: Option<&str>,
    base_url: Option<&str>,
) -> Option<String> {
    let preset = find_image_provider_preset(provider, api_style, base_url)?;
    let eligible = preset.models.iter().filter(|model| {
        let metadata = &model.metadata;
        metadata
            .get("status")
            .is_none_or(|status| status == "active")
            && metadata
                .get("access")
                .is_none_or(|access| access == "public")
            && metadata
                .get("availableToCredential")
                .is_none_or(|available| available != false)
            && metadata
                .get("productReadiness")
                .is_some_and(|readiness| readiness == "product_ready")
    });
    eligible
        .clone()
        .find(|model| model.recommended)
        .or_else(|| eligible.into_iter().next())
        .map(|model| model.id.clone())
}

pub fn default_image_base_url(provider: &str, api_style: Option<&str>) -> Option<String> {
    let presets = bundled_image_provider_presets();
    let provider = provider.trim();
    let api_style = api_style.map(str::trim).unwrap_or("");
    presets
        .iter()
        .find(|preset| {
            preset.provider == provider && (api_style.is_empty() || preset.api_style == api_style)
        })
        .map(|preset| preset.base_url.clone())
}

fn normalize_base_url(base_url: Option<&str>) -> String {
    base_url
        .unwrap_or_default()
        .trim()
        .trim_end_matches('/')
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_catalog_carries_model_quality_through_native_projection() {
        let preset =
            find_image_provider_preset("open_ai", None, Some("https://api.openai.com/v1")).unwrap();
        assert_eq!(
            default_image_model("open_ai", None, Some("https://api.openai.com/v1")).as_deref(),
            Some("gpt-image-2.6-flare")
        );
        let sunburst = preset
            .models
            .iter()
            .find(|model| model.id == "gpt-image-2.5-sunburst")
            .unwrap();
        let wire = serde_json::to_value(sunburst).unwrap();
        assert!(wire["qualityOptions"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("max")));
        assert_eq!(wire["source"], "official");
        assert_eq!(
            default_image_model("open_ai", None, Some("https://api.x.ai/v1")).as_deref(),
            Some("grok-imagine-image-2.0")
        );
        assert_eq!(
            default_image_model("google", Some("gemini_generate_content"), None).as_deref(),
            Some("gemini-nano-banana-2.1")
        );
    }

    #[test]
    fn qwen_image_3_preview_is_available_in_both_regions() {
        let presets = load_image_provider_presets().expect("image provider presets should parse");
        for region_id in ["qwen-dashscope-cn", "qwen-dashscope-intl"] {
            let preset = presets
                .iter()
                .find(|preset| preset.id == region_id)
                .expect("supported Qwen region should remain available");
            let model = preset
                .models
                .iter()
                .find(|model| model.id == "qwen-image-3.0-pro")
                .expect("Qwen Image 3.0 Pro should be discoverable");
            assert!(model.name.contains("Limited Preview"));
            assert!(
                !model.recommended,
                "preview model must not become the default"
            );
        }
    }

    #[test]
    fn qwen_image_3_defaults_to_the_public_model_in_both_regions() {
        for base_url in [
            "https://dashscope.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation",
            "https://dashscope-intl.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation",
        ] {
            assert_eq!(
                default_image_model("qwen", Some("dashscope_multimodal"), Some(base_url))
                    .as_deref(),
                Some("qwen-image-3.0")
            );
        }
    }
}
