//! Offline recordings never leave the device by default. Each call processes
//! one user-approved range through the existing phone cloud dictation account.
//! WebView reloads and network failures require an explicit resume.
use crate::{connections, live::OWNER, meeting_audio::Store, platform, speech, RuntimeSlot};
use nexa_core::{
    error::CoreError,
    live_analysis::{LiveEntry, LiveMetrics, LiveMode, LivePhase, LiveRecord, LiveSnapshot},
    speech_to_text::transcribe_cloud_pcm16,
};
use serde_json::{json, Value};
use std::time::Duration;
use tauri::AppHandle;

use super::meeting_capture::{audio_path, blocking, Captures};

pub(crate) async fn recover(
    app: &AppHandle,
    captures: &Captures,
    id: String,
    input: Value,
) -> Result<Value, String> {
    if !id.starts_with("local:") {
        return Err("Only local phone recordings can be transcribed here.".into());
    }
    let _job = captures
        .recovery
        .try_lock()
        .map_err(|_| "A transcription is already running.")?;
    captures.check_inactive(&id).await?;
    let runtime = RuntimeSlot.get(app).await?;
    // A completed record can be opened even if the speech account was removed.
    let plan = input["cursor"].is_null();
    if plan {
        let session = id.clone();
        let existing = runtime
            .db_executor
            .read(move |db| match db.load_live_record(OWNER, &session) {
                Ok(_) => Ok(true),
                Err(CoreError::Database(rusqlite::Error::QueryReturnedNoRows)) => Ok(false),
                Err(e) => Err(e),
            })
            .await
            .map_err(|e| e.to_string())?
            .value;
        if existing {
            return Ok(json!({"done":true}));
        }
    }
    let path = audio_path(app)?;
    let source = id.clone();
    let (store, (started, total, cursor, rate)) = blocking(move || {
        let store = Store::open(&path)?;
        let header = store.recovery_position(&source)?;
        Ok((store, header))
    })
    .await?;
    let key = captures.key(app).await?;
    if cursor < total {
        let speech_status = platform::call(app, "speech", json!({"action":"status"})).await?;
        if speech_status["mode"] != "cloud" {
            return Err("speech_configuration".into());
        }
        let mut settings = runtime
            .db_executor
            .read(|db| db.load_app_config())
            .await
            .map_err(|_| "speech_configuration")?
            .value;
        connections::resolve_speech_credentials(app, &mut settings, false).await?;
        let mut config = settings.speech_to_text;
        speech::validate_input(&config)?;
        speech::apply_input_language(&mut config, speech_status["language"].as_str(), None);
        let host = reqwest::Url::parse(config.base_url.as_deref().unwrap_or_default())
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .ok_or("speech_configuration")?;
        let route = blake3::keyed_hash(
            &key,
            json!([
                id,
                config.api_key,
                config.base_url,
                config.provider,
                config.model,
                config.api_style,
                config.connection_id,
                config.language
            ])
            .to_string()
            .as_bytes(),
        )
        .to_hex()
        .to_string();
        if plan {
            return Ok(json!({"cursor":cursor,"total":total,"route":route,
                "destination":format!("{} · {}",host,config.model),"done":false}));
        }
        if input["route"] != route || input["cursor"] != cursor {
            return Err(
                "The phone recording or speech service changed. Review before resuming.".into(),
            );
        }
        let source = id.clone();
        let (store, mut part) = blocking(move || {
            let part = store.next_part(&source, cursor, total, rate, &key)?;
            Ok((store, part))
        })
        .await?;
        let audio = std::mem::take(&mut part.pcm);
        let text = tokio::time::timeout(
            Duration::from_secs(90),
            transcribe_cloud_pcm16(audio, rate, &config),
        )
        .await
        .map_err(|_| "speech_timeout")?
        .map_err(|_| "speech_cloud_failed")?;
        let next = part.end;
        blocking(move || store.save_part(&id, &part, text, &key)).await?;
        return Ok(json!({"cursor":next,"total":total,"done":false}));
    }
    // Joining stored text is a local operation. No model or audio is sent here.
    let source = id.clone();
    let rows = blocking(move || store.recovered_text(&source, total, &key)).await?;
    if rows.is_empty() {
        return Err("speech_no_match".into());
    }
    let meeting: nexa_core::live_analysis::MeetingSettings =
        serde_json::from_value(input["meeting"].clone()).map_err(|_| "Missing meeting settings")?;
    meeting.validate_start()?;
    let entries = rows
        .into_iter()
        .enumerate()
        .map(|(i, (at_ms, text))| LiveEntry {
            id: format!("recorded-{i}"),
            at_ms,
            text,
            speaker_id: None,
            role: "user".into(),
            complete: true,
        })
        .collect();
    let record = LiveRecord {
        snapshot: LiveSnapshot {
            text_input: false,
            meeting_result: None,
            meeting: Some(meeting),
            conversation_id: None,
            voice_conversation: false,
            pending_delegations: Vec::new(),
            id,
            mode: LiveMode::Incremental,
            model: "Phone transcription".into(),
            phase: LivePhase::Stopped,
            sample_rate: rate,
            started_at: started,
            sequence: 1,
            entries,
            metrics: LiveMetrics {
                audio_ms: total * 1000 / u64::from(rate),
                ..Default::default()
            },
            error: None,
        },
        summary: None,
    };
    runtime
        .db_executor
        .write(move |db| db.save_live_record(OWNER, &record))
        .await
        .map_err(|e| e.to_string())?;
    Ok(json!({"done":true}))
}
