//! Shared, evidence-backed video provider capability catalog.
//!
//! Provider/model release status is scoped to the exact API surface. An
//! aggregator contract never promotes an unverified direct-provider endpoint.

use serde::{Deserialize, Serialize};

use crate::media_generation::{adapters::VideoInputRole, MediaOperation};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoModelReleaseStatus {
    Ga,
    Preview,
    Announced,
    ContractPending,
    Deprecated,
    Retired,
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoProviderPreset {
    pub id: String,
    pub name: String,
    pub provider_id: String,
    pub api_style: String,
    pub base_url: String,
    pub requires_api_key: bool,
    pub api_version: Option<String>,
    pub description: String,
    #[serde(default)]
    pub data_regions: Vec<String>,
    pub retention_policy: String,
    pub models: Vec<VideoModelManifest>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoModelManifest {
    pub provider_id: String,
    pub model_id: String,
    pub display_name: String,
    pub api_version: Option<String>,
    pub release_status: VideoModelReleaseStatus,
    pub selectable: bool,
    #[serde(default)]
    pub operation_capabilities: Vec<VideoOperationCapability>,
    pub supports_negative_prompt: bool,
    pub supports_webhook: bool,
    pub supports_cancellation: bool,
    pub cancellation_scope: String,
    pub cancellation_may_delete_terminal_record: bool,
    #[serde(default)]
    pub regions: Vec<String>,
    pub moderation_policy: String,
    pub pricing: VideoModelPricing,
    pub output_url_ttl: String,
    pub watermark_policy: String,
    pub provenance_policy: String,
    pub last_verified_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoOperationCapability {
    pub operation: MediaOperation,
    /// An edit or a lip-synced clip inherits the verified input length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_source: Option<VideoInputRole>,
    #[serde(default)]
    pub duration_options: Vec<VideoDurationOption>,
    #[serde(default)]
    pub aspect_ratios: Vec<String>,
    #[serde(default)]
    pub input_roles: Vec<String>,
    pub supports_audio: bool,
    pub supports_seed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoDurationOption {
    pub resolution: String,
    pub min_duration_seconds: Option<u32>,
    pub max_duration_seconds: Option<u32>,
    #[serde(default)]
    pub durations_seconds: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoModelPricing {
    pub currency: Option<String>,
    pub kind: String,
    pub credits_per_second: Option<u32>,
    pub micros_per_second: Option<u64>,
    pub minimum_amount_micros: Option<u64>,
    pub free_reference_images: Option<u32>,
    pub additional_reference_image_micros: Option<u64>,
    #[serde(default)]
    pub tiers: Vec<VideoPriceTier>,
    #[serde(default)]
    pub input_video_tiers: Vec<VideoPriceTier>,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoPriceTier {
    pub resolution: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation: Option<MediaOperation>,
    pub duration_seconds: Option<u32>,
    pub amount_micros: Option<u64>,
    pub micros_per_second: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additional_reference_image_micros: Option<u64>,
}

const VIDEO_PROVIDER_PRESETS_JSON: &str =
    include_str!("../../../shared/video-provider-presets.json");
static CATALOG: std::sync::OnceLock<Vec<VideoProviderPreset>> = std::sync::OnceLock::new();

// Chat excludes all video IDs, including historical ones. Leave operation
// contracts and price tables unmaterialized until a video feature uses them.
pub(crate) fn video_model_ids() -> Result<Vec<String>, serde_json::Error> {
    if let Some(presets) = CATALOG.get() {
        return Ok(presets
            .iter()
            .flat_map(|preset| preset.models.iter().map(|model| model.model_id.clone()))
            .collect());
    }
    read_video_ids(VIDEO_PROVIDER_PRESETS_JSON)
}

fn read_video_ids(source: &str) -> Result<Vec<String>, serde_json::Error> {
    #[derive(Deserialize)]
    struct Preset {
        models: Vec<Model>,
    }
    #[derive(Deserialize)]
    struct Model {
        #[serde(rename = "modelId")]
        id: String,
    }
    Ok(serde_json::from_str::<Vec<Preset>>(source)?
        .into_iter()
        .flat_map(|preset| preset.models.into_iter().map(|model| model.id))
        .collect())
}

pub fn load_video_provider_presets() -> Result<Vec<VideoProviderPreset>, serde_json::Error> {
    Ok(video_provider_presets()?.to_vec())
}

pub(crate) fn video_provider_presets() -> Result<&'static [VideoProviderPreset], serde_json::Error>
{
    if let Some(catalog) = CATALOG.get() {
        return Ok(catalog);
    }
    let catalog = serde_json::from_str(VIDEO_PROVIDER_PRESETS_JSON)?;
    Ok(CATALOG.get_or_init(|| catalog))
}

pub fn find_video_provider_preset(
    provider_id: &str,
    api_style: &str,
    base_url: &str,
) -> Option<VideoProviderPreset> {
    let normalized = normalize_base_url(base_url)?;
    video_provider_presets()
        .ok()?
        .iter()
        .find(|preset| {
            preset.provider_id == provider_id.trim()
                && preset.api_style == api_style.trim()
                && normalize_base_url(&preset.base_url).as_deref() == Some(normalized.as_str())
        })
        .cloned()
}

fn normalize_base_url(value: &str) -> Option<String> {
    let mut url = url::Url::parse(value.trim()).ok()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let path = url.path().trim_end_matches('/').to_string();
    url.set_path(&path);
    Some(url.to_string().trim_end_matches('/').to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_status_is_scoped_to_provider_contract() {
        let presets = load_video_provider_presets().expect("video presets should parse");
        let ids = read_video_ids(VIDEO_PROVIDER_PRESETS_JSON).unwrap();
        assert_eq!(ids, video_model_ids().unwrap());
        assert_eq!(
            ids,
            presets
                .iter()
                .flat_map(|preset| preset.models.iter().map(|model| &model.model_id))
                .cloned()
                .collect::<Vec<_>>()
        );
        let minimax_h3 = presets
            .iter()
            .find(|preset| preset.provider_id == "minimax")
            .and_then(|preset| {
                preset
                    .models
                    .iter()
                    .find(|model| model.model_id == "MiniMax-H3")
            })
            .expect("MiniMax H3 should be present");
        assert_eq!(minimax_h3.release_status, VideoModelReleaseStatus::Ga);
        assert!(minimax_h3.selectable);

        let retired_route = presets
            .iter()
            .find(|preset| preset.provider_id == "openrouter")
            .unwrap()
            .models
            .iter()
            .find(|model| model.model_id == "bytedance/seedance-1-5-pro")
            .unwrap();
        assert_eq!(
            retired_route.release_status,
            VideoModelReleaseStatus::Retired
        );
        assert!(!retired_route.selectable);

        let runway_seedance = presets
            .iter()
            .find(|preset| preset.provider_id == "runway")
            .and_then(|preset| {
                preset
                    .models
                    .iter()
                    .find(|model| model.model_id == "seedance2_5")
            })
            .expect("Runway Seedance 2.5 should be present");
        assert_eq!(runway_seedance.release_status, VideoModelReleaseStatus::Ga);
        assert!(runway_seedance.selectable);

        let direct_seedance = presets
            .iter()
            .find(|preset| preset.provider_id == "bytedance")
            .and_then(|preset| preset.models.first())
            .expect("Ark Beijing presets should be present");
        assert_eq!(direct_seedance.release_status, VideoModelReleaseStatus::Ga);
        assert_eq!(direct_seedance.model_id, "doubao-seedance-2-5-260628");
        assert!(direct_seedance.selectable);
    }

    #[test]
    fn trusted_provider_lookup_requires_exact_official_endpoint() {
        assert!(find_video_provider_preset(
            "minimax",
            "minimax_video_v2",
            "https://api.minimax.io/"
        )
        .is_some());
        assert!(find_video_provider_preset(
            "minimax",
            "minimax_video_v2",
            "https://api.minimax.io.evil.example"
        )
        .is_none());
        assert!(find_video_provider_preset(
            "minimax",
            "minimax_video_v2",
            "https://api.minimax.io?token=secret"
        )
        .is_none());
    }
}
