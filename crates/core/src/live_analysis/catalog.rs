//! Reviewed model identities and capabilities are shared by every host.
//! Socket origins, authentication and packet encoders remain native.
use super::NativeLiveProtocol;
use serde::Deserialize;
use std::{collections::BTreeMap, sync::LazyLock};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Catalog {
    schema_version: u8,
    protocols: Vec<Route>,
    profiles: BTreeMap<String, Profile>,
    voice_sets: BTreeMap<String, Vec<String>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Route {
    pub id: NativeLiveProtocol,
    pub provider: String,
    pub account_label: String,
    pub default_model: String,
    pub workspace_default_model: Option<String>,
    pub models: Vec<Model>,
    pub service_model: Option<String>,
    pub translator: Option<String>,
    pub translation_transcriber: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Model {
    pub id: String,
    profile: String,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Profile {
    pub wire: String,
    /// If present the picker ID is the service, with a distinct session model.
    pub session_model: Option<String>,
    voice_set: String,
    voice_sets_by_host: BTreeMap<String, String>,
    pub frames: bool,
    pub text_input: Option<bool>,
    pub fast_control: bool,
    pub continuous: bool,
    pub function_tools: bool,
    pub delegation: bool,
    pub custom_voice: bool,
    pub non_blocking: bool,
    pub scheduled_results: bool,
    pub archive_input: bool,
    pub initial_history: bool,
    pub workspace_only: bool,
    pub duplex_vad: bool,
    pub transcriber: Option<String>,
    pub default_voice: Option<String>,
}
static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    let catalog: Catalog = serde_json::from_str(include_str!(
        "../../../../shared/duplex-provider-presets.json"
    ))
    .expect("invalid shared duplex catalog");
    assert_eq!(catalog.schema_version, 1);
    catalog
});
pub(crate) fn operation_ids() -> impl Iterator<Item = &'static str> {
    CATALOG.protocols.iter().flat_map(|route| {
        route
            .models
            .iter()
            .map(|m| m.id.as_str())
            .chain(route.translator.as_deref())
            .chain(route.service_model.as_deref())
    })
}

impl Profile {
    pub(super) fn voices(&self, base_url: Option<&str>) -> Vec<&'static str> {
        let set = if self.voice_sets_by_host.is_empty() {
            &self.voice_set
        } else {
            base_url
                .and_then(|base| url::Url::parse(base).ok())
                .and_then(|url| self.voice_sets_by_host.get(url.host_str()?))
                .unwrap_or(&self.voice_set)
        };
        CATALOG.voice_sets[set].iter().map(String::as_str).collect()
    }
}
impl NativeLiveProtocol {
    pub(super) fn route(self) -> &'static Route {
        CATALOG
            .protocols
            .iter()
            .find(|r| r.id == self)
            .expect("missing duplex protocol")
    }
    pub(super) fn profile(self, model: &str) -> Option<&'static Profile> {
        let model = model.trim();
        let id = if self == Self::GeminiLive {
            model.strip_prefix("models/").unwrap_or(model)
        } else {
            model
        };
        let row = self.route().models.iter().find(|m| m.id == id)?;
        CATALOG.profiles.get(&row.profile)
    }
    pub fn uses_live_interactions(self, model: &str) -> bool {
        self == Self::GeminiLive
            && self
                .profile(model)
                .is_some_and(|p| p.wire == "geminiInteractions")
    }
    pub(super) fn archive_input(self, model: &str) -> bool {
        self.profile(model).is_some_and(|p| p.archive_input)
    }
    pub(super) fn default_voice(self, model: &str) -> Option<&'static str> {
        self.profile(model)?.default_voice.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_duplex_catalog_is_complete_and_scoped() {
        use NativeLiveProtocol::*;
        let protocols = [
            OpenAiRealtime,
            OpenRouterRealtime,
            GeminiLive,
            QwenRealtime,
            QwenAudioLive,
            GrokVoice,
            StepRealtime,
        ];
        assert_eq!(CATALOG.protocols.len(), protocols.len());
        for protocol in protocols {
            let route = protocol.route();
            let mut seen = std::collections::HashSet::new();
            assert!(protocol.profile(&route.default_model).is_some());
            if let Some(preferred) = &route.workspace_default_model {
                assert!(protocol.profile(preferred).unwrap().workspace_only);
            }
            for model in &route.models {
                assert!(seen.insert(&model.id));
                let profile = protocol.profile(&model.id).unwrap();
                assert!(CATALOG.voice_sets.contains_key(&profile.voice_set));
                assert!(!profile.workspace_only || protocol == QwenRealtime);
                assert_eq!(protocol.supports_frame_input(&model.id), profile.frames);
                assert_eq!(
                    protocol.supports_function_tools(&model.id),
                    profile.function_tools
                );
                if let Some(voice) = profile.default_voice.as_deref() {
                    assert!(profile.voices(None).contains(&voice));
                }
            }
            assert!(!protocol.supports_frame_input("unknown-live"));
            assert!(!protocol.supports_function_tools("unknown-live"));
        }
    }
}

#[cfg(test)]
#[test]
fn step_realtime_credentials_stay_on_the_selected_official_region() {
    use super::NativeLiveConfig;
    let protocol = NativeLiveProtocol::StepRealtime;
    let database = crate::db::Database::open_memory().unwrap();
    for base in ["https://api.stepfun.com/v1", "https://api.stepfun.ai/v1"] {
        let id = database
            .save_voice_account(protocol, Some(base.into()), "fixture")
            .unwrap();
        let saved = database.get_live_connection(&id).unwrap();
        let voices = protocol
            .profile(&saved.model)
            .unwrap()
            .voices(saved.base_url.as_deref());
        let intl = base == "https://api.stepfun.ai/v1";
        assert_eq!(voices.contains(&"linjiajiejie"), !intl);
        assert_eq!(voices.contains(&"soft-spoken-gentleman"), intl);
        let route = NativeLiveConfig {
            protocol,
            model: saved.model,
            api_key: saved.api_key,
            base_url: saved.base_url,
        };
        let request = route.request().unwrap();
        assert_eq!(
            request.uri().host(),
            url::Url::parse(base).unwrap().host_str()
        );
        assert_eq!(request.uri().path(), "/v1/realtime");
        let setup = route.setup("voice", true, true);
        assert_eq!(setup["session"]["input_audio_format"], "pcm16");
        assert_eq!(setup["session"]["tools"][0]["function"]["name"], "ask_nexa");
        assert!(!protocol.supports_frame_input(&route.model));
    }
    for bad in [
        "http://api.stepfun.com/v1",
        "https://proxy.invalid/v1",
        "https://api.stepfun.ai/v1?redirect=x",
    ] {
        assert!(database
            .save_voice_account(protocol, Some(bad.into()), "fixture")
            .is_err());
    }
}
