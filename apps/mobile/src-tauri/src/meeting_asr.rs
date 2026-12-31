//! Device-only speaker recognition. Credentials are separate from dictation
//! and model sync. An ASR outage must not cancel the native recorder.
use crate::{live::OWNER, platform, speech_connections::meeting_input};
use nexa_core::{
    app_settings::SpeechToTextConfig,
    live_analysis::{LiveEntry, LiveMode, LiveSessionManager},
    realtime_transcription::{LiveTranscriptCallback, MeetingStream, MeetingStreamStatus},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tauri::AppHandle;
use tokio::sync::{Mutex, OnceCell};

const KEY: &str = "meeting-asr";
static SETTINGS: Mutex<()> = Mutex::const_new(());

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Connection {
    preset_id: String,
    model: Option<String>,
    base_url: String,
    language: Option<String>,
    #[serde(default)]
    api_key: String,
}

impl Connection {
    fn config(&self) -> Result<SpeechToTextConfig, String> {
        meeting_input(
            &self.preset_id,
            self.model.as_deref(),
            &self.base_url,
            self.language.as_deref(),
            &self.api_key,
        )
    }

    fn update(&mut self, saved: Option<&Self>) -> Result<(), String> {
        if self.api_key.is_empty() {
            let existing = saved
                .filter(|old| old.preset_id == self.preset_id && old.base_url == self.base_url)
                .ok_or("speech_configuration")?;
            self.api_key.clone_from(&existing.api_key);
        }
        self.config().map(|_| ())
    }
}

async fn load(app: &AppHandle) -> Result<Option<Connection>, String> {
    platform::read_secret(app, KEY)
        .await?
        .map(|value| serde_json::from_value(value).map_err(|_| "speech_configuration".to_string()))
        .transpose()
}

pub(crate) async fn saved_config(app: &AppHandle) -> Result<Option<SpeechToTextConfig>, String> {
    Ok(load(app).await?.and_then(|saved| saved.config().ok()))
}

pub(crate) async fn configured(app: &AppHandle) -> Result<bool, String> {
    Ok(saved_config(app).await?.is_some())
}

fn public_status(saved: Option<&Connection>) -> Value {
    match saved {
        Some(c) => {
            json!({"configured": c.config().is_ok(), "presetId":c.preset_id, "model":c.model,
            "baseUrl":c.base_url,"language":c.language})
        }
        None => json!({"configured":false,"presetId":null,"baseUrl":null,"language":null}),
    }
}

#[tauri::command]
pub(crate) async fn mobile_meeting_asr(
    app: AppHandle,
    action: String,
    input: Option<Connection>,
) -> Result<Value, String> {
    let guard = SETTINGS.lock().await;
    if action == "clear" {
        platform::save_secret(&app, KEY, None).await?;
        return Ok(public_status(None));
    }
    let saved = load(&app).await?;
    if action == "status" {
        return Ok(public_status(saved.as_ref()));
    }
    if !matches!(action.as_str(), "configure" | "test") {
        return Err("speech_configuration".into());
    }
    let mut next = input.ok_or("speech_configuration")?;
    next.update(saved.as_ref())?;
    if action == "test" {
        drop(guard);
        MeetingStream::check(&next.config()?).await?;
        return Ok(Value::Null);
    }
    platform::save_secret(&app, KEY, Some(&json!(next))).await?;
    Ok(public_status(Some(&next)))
}

struct Binding {
    stream: MeetingStream,
    manager: LiveSessionManager,
    dropped: AtomicBool,
    finished: OnceCell<u64>,
}

fn speaker_listener(host: LiveSessionManager, session: String) -> LiveTranscriptCallback {
    Arc::new(move |kind, text, update, key, timing| match kind {
        "reconnecting" => host.notice(
            OWNER,
            &session,
            "Retrying speech recognition with buffered audio. Speaker labels may change.",
        ),
        "error" => host.notice(
            OWNER,
            &session,
            "Speech recognition stopped. Check the phone speech connection.",
        ),
        "interim" | "final" => {
            let (Some(text), Some(key)) = (text, key) else {
                return;
            };
            let id = format!("speech:{key}");
            let complete = kind == "final";
            let result = if let Some((at_ms, speaker)) = timing {
                host.timed_transcript(
                    OWNER,
                    &session,
                    LiveEntry {
                        id,
                        role: "user".into(),
                        text: text.into(),
                        at_ms,
                        speaker_id: speaker.map(str::to_owned),
                        complete,
                    },
                )
            } else {
                // A text-only interim has no final PCM interval yet. The timed
                // result replaces this same row once the utterance is complete.
                host.transcript(
                    OWNER,
                    &session,
                    &id,
                    text,
                    update == Some("appendDelta"),
                    complete,
                )
            };
            if result.is_err() {
                host.notice(OWNER, &session, "A speech segment could not be saved.");
            }
        }
        _ => {}
    })
}

#[derive(Clone, Default)]
pub(crate) struct MeetingAsr(Arc<Mutex<HashMap<String, Arc<Binding>>>>);

impl MeetingAsr {
    pub(crate) async fn start(
        &self,
        manager: &LiveSessionManager,
        id: &str,
        config: SpeechToTextConfig,
    ) -> Result<(), String> {
        let mut sessions = self.0.lock().await;
        let snapshot = manager.snapshot(OWNER, id)?;
        if snapshot.mode != LiveMode::Incremental
            || snapshot.phase.is_terminal()
            || sessions.contains_key(id)
        {
            return Err("No available phone meeting for speech recognition.".into());
        }
        let stream =
            MeetingStream::start(config, speaker_listener(manager.clone(), id.to_owned()))?;
        sessions.insert(
            id.to_owned(),
            Arc::new(Binding {
                stream,
                manager: manager.clone(),
                dropped: AtomicBool::new(false),
                finished: OnceCell::new(),
            }),
        );
        Ok(())
    }

    pub(crate) async fn status(&self, id: &str) -> Option<MeetingStreamStatus> {
        self.0
            .lock()
            .await
            .get(id)
            .map(|binding| binding.stream.status())
    }

    pub(crate) async fn append_at(&self, id: &str, pcm: Vec<u8>, at_ms: u64) -> Result<(), String> {
        let binding = self
            .0
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or("Meeting speech is not active")?;
        if !binding.stream.append_at(pcm, at_ms)? {
            if !binding.dropped.swap(true, Ordering::Relaxed) {
                binding.manager.notice(OWNER, id, "Some audio could not be queued for transcription. Check the saved recording for gaps.");
            }
            return Err("Meeting speech queue unavailable".into());
        }
        Ok(())
    }

    pub(crate) async fn finish(&self, id: &str) -> u64 {
        let Some(binding) = self.0.lock().await.get(id).cloned() else {
            return 0;
        };
        let unconfirmed = *binding
            .finished
            .get_or_init(|| async {
                if let Err(message) = binding.stream.finish().await {
                    binding.manager.notice(
                        OWNER,
                        id,
                        &format!("{message}. Final captions may be incomplete."),
                    );
                    return binding.stream.unconfirmed_ms();
                }
                0
            })
            .await;
        self.cancel(id).await;
        unconfirmed
    }

    pub(crate) async fn cancel(&self, id: &str) {
        self.0.lock().await.remove(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_keys_stay_private_and_bound_to_the_exact_service_and_region() {
        let mut saved = Connection {
            preset_id: "deepgram-realtime".into(),
            model: None,
            base_url: "wss://api.deepgram.com/v1/listen".into(),
            language: Some("multi".into()),
            api_key: "fixture-private".into(),
        };
        let status = public_status(Some(&saved));
        assert_eq!(status["configured"], true);
        assert!(!status.to_string().contains("fixture-private"));
        let mut edit: Connection = serde_json::from_value(status).unwrap();
        edit.update(Some(&saved)).unwrap();
        assert_eq!(edit.api_key, saved.api_key);
        assert_eq!(edit.config().unwrap().model, "nova-3");
        edit.model = Some("nova-2".into());
        assert_eq!(edit.config().unwrap().model, "nova-2");
        edit.model = Some("unknown".into());
        assert!(edit.config().is_err());
        edit.model = None;
        edit.api_key.clear();
        edit.base_url = "wss://api.eu.deepgram.com/v1/listen".into();
        assert!(edit.update(Some(&saved)).is_err());
        edit.preset_id = "deepgram-flux".into();
        edit.model = Some("flux-general-multi-v1.5".into());
        edit.base_url = "wss://api.deepgram.com/v2/listen".into();
        assert!(edit.update(Some(&saved)).is_err());
        edit.api_key = "dedicated-flux".into();
        edit.language = Some("zh-CN".into());
        assert!(edit.config().is_ok());
        edit.api_key.clear();
        edit.language = None;
        edit.model = None;
        saved.base_url = "wss://example.org/v1/listen".into();
        assert!(saved.config().is_err());
        edit.preset_id = "tencent-realtime".into();
        edit.base_url = "wss://asr.cloud.tencent.com/asr/v2".into();
        assert!(edit.update(Some(&saved)).is_err());
        edit.api_key = "123:SecretId:SecretKey".into();
        assert!(edit.config().is_ok());
        for preset in nexa_core::speech_credentials::speech_input_presets() {
            if !matches!(
                preset.id.as_str(),
                "google-transcribe-live"
                    | "mistral-realtime"
                    | "alibaba-qwen-realtime"
                    | "alibaba-qwen-audio-streaming"
                    | "openai-live"
            ) {
                continue;
            }
            edit.preset_id.clone_from(&preset.id);
            edit.base_url.clone_from(&preset.base_url);
            edit.language = None;
            edit.api_key = "test".into();
            for model in preset.models() {
                edit.model = Some(model.id.clone());
                if model.id == nexa_core::dashscope_speech::QWEN_AUDIO_4_ASR {
                    assert!(edit.config().is_err());
                    for region in ["cn-beijing", "ap-southeast-1", "eu-central-1"] {
                        edit.base_url =
                            format!("https://work.{region}.maas.aliyuncs.com/api-ws/v1/inference");
                        assert_eq!(edit.config().is_ok(), region != "eu-central-1");
                    }
                    edit.base_url = "https://work.cn-beijing.maas.aliyuncs.com.evil.example/api-ws/v1/inference".into();
                    assert!(edit.config().is_err());
                    edit.base_url.clone_from(&preset.base_url);
                    continue;
                }
                assert_eq!(edit.config().is_ok(), preset.id != "openai-live");
            }
            edit.base_url = "https://example.org/v1".into();
            assert!(edit.config().is_err());
        }
    }
}
