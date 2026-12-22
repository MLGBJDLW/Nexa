//! Speech output choices for the native duplex protocols. Model Studio exposes
//! the same Audio 3.1 Flash model through two APIs with different voice IDs.
use super::NativeLiveProtocol;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

// https://developers.openai.com/api/reference/resources/live/methods/create/
const GPT_LIVE: &[&str] = &[
    "aabha",
    "alloy",
    "ash",
    "bailin",
    "ballad",
    "beacon",
    "bossa",
    "brise",
    "calandria",
    "cedar",
    "cinder",
    "compas",
    "coral",
    "delta",
    "destello",
    "echo",
    "flitz",
    "gleam",
    "halo",
    "harema",
    "hornero",
    "juni",
    "lino",
    "luciernaga",
    "marin",
    "meridian",
    "nader",
    "nira",
    "noeul",
    "nuri",
    "orkun",
    "pearl",
    "quartz",
    "ripple",
    "sage",
    "sandeul",
    "senda",
    "shida",
    "shimmer",
    "sillage",
    "stone",
    "tanyang",
    "tempo",
    "verse",
    "vesper",
    "willow",
    "yaz",
    "yomna",
];
// https://developers.openai.com/api/docs/guides/realtime-conversations
const OPENAI_REALTIME: &[&str] = &[
    "alloy", "ash", "ballad", "coral", "echo", "sage", "shimmer", "verse", "marin", "cedar",
];
// https://aistudio.google.com/docs/live-api/capabilities#change-voice-and-language
const GEMINI: &[&str] = &[
    "Zephyr",
    "Puck",
    "Charon",
    "Kore",
    "Fenrir",
    "Leda",
    "Orus",
    "Aoede",
    "Callirrhoe",
    "Autonoe",
    "Enceladus",
    "Iapetus",
    "Umbriel",
    "Algieba",
    "Despina",
    "Erinome",
    "Algenib",
    "Rasalgethi",
    "Laomedeia",
    "Achernar",
    "Alnilam",
    "Schedar",
    "Gacrux",
    "Pulcherrima",
    "Achird",
    "Zubenelgenubi",
    "Vindemiatrix",
    "Sadachbia",
    "Sadaltager",
    "Sulafat",
];
// https://help.aliyun.com/zh/model-studio/omni-voice-list
const OMNI_COMMON: &[&str] = &[
    "Tina",
    "Cindy",
    "Liora Mira",
    "Raymond",
    "Katerina",
    "Ryan",
    "Mia",
    "Theo Calm",
    "Serena",
    "Maia",
    "Evan",
    "Qiao",
    "Momo",
    "Wil",
    "Angel",
    "Li Cassian",
    "Joyner",
    "Gold",
    "Jennifer",
    "Aiden",
    "Mione",
    "Sunny",
    "Dylan",
    "Eric",
    "Peter",
    "Joseph Chen",
    "Marcus",
    "Li",
    "Rocky",
    "Kiki",
    "Sohee",
    "Eliška",
    "Alek",
    "Arda",
    "Dolce",
    "Lenn",
    "Ono Anna",
    "Sonrisa",
    "Bodega",
    "Andre",
    "Radio Gol",
    "Rizky",
    "Roya",
    "Hana",
    "Jakub",
    "Griet",
    "Marina",
    "Siiri",
    "Ingrid",
    "Sigga",
    "Bea",
    "Chloe",
    "Emilien",
];
// https://help.aliyun.com/en/model-studio/qwen-audio-live-client-events
const AUDIO_LIVE: &[&str] = &[
    "yunshu", "xiaoman", "wanfeng", "qingyou", "poxiao", "maiya", "wulong", "xuesong",
];
// https://help.aliyun.com/en/model-studio/fun-audiochat-client-events
// https://help.aliyun.com/en/model-studio/qwen-audio-tts-voice-list
const AUDIO_30: &[&str] = &[
    "longanqian",
    "longanlingxin",
    "longanlingxi",
    "longanxiaoxin",
    "longanlufeng",
];
const AUDIO_31: &[&str] = &[
    "longanqian_v3.1",
    "longanhuan_v3.1",
    "longanlingxin_v3.1",
    "longanfengyue_v3.1",
    "xunanchuan_v3.1",
];

#[derive(Clone, Serialize)]
pub struct DuplexVoices {
    presets: Vec<&'static str>,
    custom: bool,
}

pub type DuplexVoiceCatalog = BTreeMap<NativeLiveProtocol, BTreeMap<&'static str, DuplexVoices>>;

pub fn duplex_voice_catalog(
    models: &BTreeMap<NativeLiveProtocol, Vec<&'static str>>,
) -> DuplexVoiceCatalog {
    models
        .iter()
        .map(|(&protocol, models)| {
            (
                protocol,
                models
                    .iter()
                    .map(|&model| (model, protocol.voices(model)))
                    .collect(),
            )
        })
        .collect()
}

impl NativeLiveProtocol {
    fn voices(self, model: &str) -> DuplexVoices {
        let (base, extra, custom): (&[&'static str], &[&'static str], bool) = match self {
            _ if self.is_translation(model) => (&[], &[], false),
            Self::OpenAiRealtime if self.is_voice_only(model) => (GPT_LIVE, &[], true),
            Self::OpenAiRealtime => (OPENAI_REALTIME, &[], true),
            Self::GeminiLive if super::gemini_duplex::is_duplex(model) => {
                (&["Fola"], GEMINI, false)
            }
            Self::GeminiLive => (
                GEMINI,
                &[],
                matches!(model, "gemini-4-live" | "gemini-live-1"),
            ),
            Self::QwenAudioLive => (AUDIO_LIVE, &[], false),
            Self::QwenRealtime if model.starts_with("qwen-audio-3.1-") => (AUDIO_31, &[], true),
            Self::QwenRealtime if model.starts_with("qwen-audio-3.0-") => (AUDIO_30, &[], true),
            Self::QwenRealtime if model.starts_with("qwen3.8-omni-") => {
                (OMNI_COMMON, &["Zane", "Cici", "longanlingxin"], true)
            }
            Self::QwenRealtime if model.starts_with("qwen3.5-omni-") => {
                (OMNI_COMMON, &["Sunnybobi", "Ethan", "Harvey"], false)
            }
            Self::QwenRealtime => (&[], &[], false),
        };
        DuplexVoices {
            presets: base.iter().chain(extra).copied().collect(),
            custom,
        }
    }

    pub fn validate_voice(self, model: &str, voice: Option<&str>) -> Result<(), String> {
        let Some(voice) = voice else { return Ok(()) };
        let choices = self.voices(model);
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
            Self::OpenAiRealtime => {
                packet["session"]["audio"]["output"]["voice"] = if voice.starts_with("voice_") {
                    json!({"id":voice})
                } else {
                    json!(voice)
                };
            }
            Self::GeminiLive => {
                let key = &mut packet["setup"]["generationConfig"]["speechConfig"]["voiceConfig"];
                *key = if matches!(model, "gemini-4-live" | "gemini-live-1")
                    && (voice.starts_with("voice_") || voice.starts_with("voicekey_"))
                {
                    json!({"voice":voice})
                } else {
                    json!({"prebuiltVoiceConfig":{"voiceName":voice}})
                };
            }
            Self::QwenRealtime if model.starts_with("qwen3.8-omni-") => {
                packet["session"]["audio"]["output"]["voice"] = json!(voice)
            }
            Self::QwenAudioLive | Self::QwenRealtime => packet["session"]["voice"] = json!(voice),
        }
    }
}
