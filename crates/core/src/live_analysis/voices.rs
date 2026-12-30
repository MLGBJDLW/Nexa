//! Speech output choices for the native duplex protocols. Model Studio exposes
//! the same Audio 3.1 Flash model through two APIs with different voice IDs.
use super::NativeLiveProtocol;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone, Serialize)]
pub struct DuplexVoices {
    presets: Vec<&'static str>,
    custom: bool,
}

pub type DuplexVoiceCatalog = BTreeMap<NativeLiveProtocol, BTreeMap<&'static str, DuplexVoices>>;

pub fn duplex_voice_catalog(
    models: &BTreeMap<NativeLiveProtocol, Vec<&'static str>>,
    base_url: Option<&str>,
) -> DuplexVoiceCatalog {
    models
        .iter()
        .map(|(&protocol, models)| {
            (
                protocol,
                models
                    .iter()
                    .map(|&model| (model, protocol.voices(model, base_url)))
                    .collect(),
            )
        })
        .collect()
}

impl NativeLiveProtocol {
    fn voices(self, model: &str, base_url: Option<&str>) -> DuplexVoices {
        let profile = self.profile(model);
        DuplexVoices {
            presets: profile.map_or_else(Vec::new, |p| p.voices(base_url)),
            custom: profile.is_some_and(|p| p.custom_voice),
        }
    }

    pub fn validate_voice(self, model: &str, voice: Option<&str>) -> Result<(), String> {
        let Some(voice) = voice else { return Ok(()) };
        let choices = self.voices(model, None);
        let custom_id = choices.custom
            && !voice.is_empty()
            && voice == voice.trim()
            && voice.len() <= 256
            && !voice.chars().any(char::is_control)
            && (self != Self::OpenAiRealtime
                || (voice.starts_with("voice_") && voice.len() <= 128));
        if choices.presets.contains(&voice) || custom_id {
            Ok(())
        } else {
            Err("Choose an available voice for this model".into())
        }
    }

    pub(super) fn apply_voice(self, model: &str, packet: &mut Value, voice: Option<&str>) {
        let Some(voice) = voice else { return };
        match self {
            Self::OpenRouterRealtime => {
                packet["session"]["audio"]["output"]["voice"] = json!(voice)
            }
            Self::OpenAiRealtime => {
                packet["session"]["audio"]["output"]["voice"] = if voice.starts_with("voice_") {
                    json!({"id":voice})
                } else {
                    json!(voice)
                };
            }
            Self::GeminiLive => {
                let key = &mut packet["setup"]["generationConfig"]["speechConfig"]["voiceConfig"];
                *key = if self.profile(model).is_some_and(|p| p.custom_voice)
                    && (voice.starts_with("voice_") || voice.starts_with("voicekey_"))
                {
                    json!({"voice":voice})
                } else {
                    json!({"prebuiltVoiceConfig":{"voiceName":voice}})
                };
            }
            Self::QwenRealtime if self.profile(model).is_some_and(|p| p.wire == "omniNested") => {
                packet["session"]["audio"]["output"]["voice"] = json!(voice)
            }
            Self::GrokVoice | Self::StepRealtime | Self::QwenAudioLive | Self::QwenRealtime => {
                packet["session"]["voice"] = json!(voice)
            }
        }
    }
}
