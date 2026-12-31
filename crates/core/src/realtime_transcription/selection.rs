//! Only route identifiers cross the UI boundary. Rebuild the same choices
//! from current credentials when starting, before requesting microphone PCM.
use super::RealtimeDialect;
use crate::{
    app_settings::SpeechToTextConfig,
    speech_credentials::{connection_speech_endpoint, speech_input_presets, RoutePreset},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MeetingAsrSelection {
    pub connection_id: Option<String>,
    pub preset_id: String,
    pub model: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingAsrChoice {
    pub selection: MeetingAsrSelection,
    pub account: Option<String>,
    pub native_diarization: bool,
    pub is_default: bool,
}

#[derive(Default)]
pub struct MeetingAsrCatalog {
    routes: Vec<(MeetingAsrChoice, SpeechToTextConfig, u32)>,
}

impl MeetingAsrCatalog {
    pub fn new(saved: Option<SpeechToTextConfig>) -> Self {
        let mut catalog = Self::default();
        if let Some(config) = saved {
            if let Some(route) = speech_input_presets()
                .iter()
                .find(|p| p.api_style == config.api_style && p.provider == config.provider)
            {
                catalog.add(route, None, None, config);
            }
        }
        catalog
    }

    pub fn account(&mut self, id: &str, name: &str, provider: &str, base: Option<&str>, key: &str) {
        if key.trim().is_empty() {
            return;
        }
        for route in speech_input_presets() {
            let Some(endpoint) = connection_speech_endpoint(
                provider,
                base,
                &route.provider,
                &route.base_url,
                &route.api_style,
            ) else {
                continue;
            };
            let config = SpeechToTextConfig {
                provider: route.provider.clone(),
                api_style: route.api_style.clone(),
                api_key: key.to_owned(),
                base_url: Some(endpoint),
                ..Default::default()
            };
            self.add(route, Some(id), Some(name), config);
        }
    }

    fn add(
        &mut self,
        route: &RoutePreset,
        id: Option<&str>,
        account: Option<&str>,
        config: SpeechToTextConfig,
    ) {
        let saved = id
            .is_none()
            .then(|| route.resolve_model(Some(&config.model)))
            .flatten();
        for model in route.models() {
            let mut target = config.clone();
            target.model.clone_from(&model.id);
            let is_default = saved.is_some_and(|m| m.id == model.id);
            if !is_default
                && matches!(
                    target.api_style.as_str(),
                    "deepgram_realtime_asr" | "deepgram_flux_realtime_asr"
                )
                && target.deepgram_language().is_none()
            {
                target.language = None;
            }
            let Ok(dialect) = RealtimeDialect::from_config(&target) else {
                continue;
            };
            let choice = MeetingAsrChoice {
                selection: MeetingAsrSelection {
                    connection_id: id.map(str::to_owned),
                    preset_id: route.id.clone(),
                    model: model.id.clone(),
                },
                account: account.map(str::to_owned),
                native_diarization: model.native_diarization,
                is_default,
            };
            self.routes.push((choice, target, dialect.sample_rate()));
        }
    }

    /// Android's background service supplies fixed-rate 16 kHz packets.
    pub fn choices(self, rate: Option<u32>) -> Vec<MeetingAsrChoice> {
        self.routes
            .into_iter()
            .filter_map(|(choice, _, hz)| rate.is_none_or(|rate| hz == rate).then_some(choice))
            .collect()
    }

    pub fn resolve(
        self,
        selection: Option<&MeetingAsrSelection>,
        rate: Option<u32>,
    ) -> Result<(SpeechToTextConfig, u32), String> {
        self.routes
            .into_iter()
            .find_map(|(choice, config, hz)| {
                (rate.is_none_or(|rate| hz == rate)
                    && selection.map_or(choice.is_default, |s| *s == choice.selection))
                .then_some((config, hz))
            })
            .ok_or_else(|| {
                "Choose an available streaming speech connection and model for this meeting.".into()
            })
    }
}

#[cfg(test)]
#[test]
fn speech_choices_only_resolve_exact_accounts_models_and_pcm_rates() {
    let catalog = || {
        let mut catalog = MeetingAsrCatalog::default();
        catalog.account(
            "a",
            "Work",
            "open_ai",
            Some("https://api.openai.com/v1"),
            "secret",
        );
        catalog.account(
            "b",
            "Other",
            "custom",
            Some("https://gateway.invalid/v1"),
            "unrelated",
        );
        catalog
    };
    let choices = catalog().choices(None);
    assert!(!choices.is_empty());
    let public = serde_json::to_string(&choices).unwrap();
    assert!(!public.contains("secret") && !public.contains("https://"));
    let mut selection = choices[0].selection.clone();
    let (config, rate) = catalog().resolve(Some(&selection), None).unwrap();
    assert_eq!(rate, 24_000);
    assert_eq!(config.api_key, "secret");
    assert!(catalog().resolve(Some(&selection), Some(16_000)).is_err());
    selection.connection_id = Some("b".into());
    assert!(catalog().resolve(Some(&selection), None).is_err());
    assert!(catalog().resolve(None, None).is_err());

    let mut speech = MeetingAsrCatalog::default();
    speech.account(
        "workspace",
        "Singapore",
        "alibaba_model_studio",
        Some("https://work.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1"),
        "workspace-key",
    );
    let qwen4 = MeetingAsrSelection {
        connection_id: Some("workspace".into()),
        preset_id: "alibaba-qwen-audio-streaming".into(),
        model: crate::dashscope_speech::QWEN_AUDIO_4_ASR.into(),
    };
    let (config, _) = speech.resolve(Some(&qwen4), Some(16_000)).unwrap();
    assert_eq!(
        config.base_url.as_deref(),
        Some("https://work.ap-southeast-1.maas.aliyuncs.com/api-ws/v1/inference")
    );
    assert_eq!(config.api_key, "workspace-key");
    assert!(!config.native_diarization());
}
