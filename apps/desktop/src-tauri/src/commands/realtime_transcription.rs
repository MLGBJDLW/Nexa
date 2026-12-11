//! WebView IPC and application configuration for the shared transcription actor.
use crate::app_events::emit_app_event;
use nexa_core::realtime_transcription as speech;
pub use speech::RealtimeTranscriptionState;
pub(super) use speech::{
    append_live_transcription_audio, finish_live_transcription, start_remote_transcription,
    transcribe_realtime_spool, LiveTranscriptCallback,
};
use std::sync::Arc;
use tauri::{AppHandle, State};
const REALTIME_TRANSCRIPTION_EVENT: &str = "speech-to-text:realtime";
const MAX_AUDIO_CHUNK_BYTES: usize = 256 * 1024;
const SESSION_ID_HEADER: &str = "x-nexa-session-id";

#[tauri::command]
pub async fn start_realtime_transcription_cmd(
    app_handle: AppHandle,
    app_state: State<'_, super::AppState>,
    realtime_state: State<'_, RealtimeTranscriptionState>,
    live_capture: Option<bool>,
) -> Result<String, String> {
    start_realtime_transcription(app_handle, app_state, realtime_state, live_capture, None).await
}

pub(super) async fn start_realtime_transcription(
    app_handle: AppHandle,
    app_state: State<'_, super::AppState>,
    realtime_state: State<'_, RealtimeTranscriptionState>,
    live_capture: Option<bool>,
    live_callback: Option<LiveTranscriptCallback>,
) -> Result<String, String> {
    let started = std::time::Instant::now();
    let config = app_state
        .db_executor
        .write(|db| Ok(db.load_speech_app_config()?.speech_to_text))
        .await
        .map_err(|error| error.to_string())?
        .value;
    let events = speech::RealtimeEventSink {
        frontend: Arc::new(move |event| {
            emit_app_event(&app_handle, REALTIME_TRANSCRIPTION_EVENT, event);
        }),
        live: live_callback.map(|callback| (started, callback)),
    };
    let _ = live_capture;
    speech::start_realtime_session(config, &realtime_state, events).await
}

fn raw_realtime_audio(body: &tauri::ipc::InvokeBody) -> Result<Vec<u8>, String> {
    let tauri::ipc::InvokeBody::Raw(audio_data) = body else {
        return Err("Realtime transcription requires a raw binary request body".to_string());
    };
    if audio_data.len() > MAX_AUDIO_CHUNK_BYTES {
        return Err(format!(
            "Realtime audio chunk exceeds {MAX_AUDIO_CHUNK_BYTES} bytes"
        ));
    }
    if !audio_data.len().is_multiple_of(2) {
        return Err("Realtime PCM16 audio must contain complete 16-bit samples".to_string());
    }
    Ok(audio_data.clone())
}

#[tauri::command]
pub async fn append_realtime_transcription_audio_cmd(
    request: tauri::ipc::Request<'_>,
    state: State<'_, RealtimeTranscriptionState>,
) -> Result<(), String> {
    let session_id = request
        .headers()
        .get(SESSION_ID_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "Realtime transcription session header is missing".to_string())?
        .to_string();
    let audio_data = raw_realtime_audio(request.body())?;
    if audio_data.is_empty() {
        return Ok(());
    }
    speech::append_audio(&state, &session_id, audio_data).await
}

#[tauri::command]
pub async fn finish_realtime_transcription_cmd(
    session_id: String,
    state: State<'_, RealtimeTranscriptionState>,
) -> Result<String, String> {
    speech::finish_transcription(&state, &session_id).await
}

#[tauri::command]
pub async fn cancel_realtime_transcription_cmd(
    session_id: String,
    state: State<'_, RealtimeTranscriptionState>,
) -> Result<(), String> {
    speech::cancel_transcription(&state, &session_id).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{raw_realtime_audio, MAX_AUDIO_CHUNK_BYTES};
    #[test]
    fn realtime_audio_requires_bounded_aligned_raw_pcm() {
        assert_eq!(
            raw_realtime_audio(&tauri::ipc::InvokeBody::Raw(vec![1, 2])).unwrap(),
            vec![1, 2]
        );
        assert!(raw_realtime_audio(&tauri::ipc::InvokeBody::Raw(vec![1])).is_err());
        assert!(raw_realtime_audio(&tauri::ipc::InvokeBody::Raw(vec![
            0;
            MAX_AUDIO_CHUNK_BYTES + 2
        ]))
        .is_err());
        assert!(
            raw_realtime_audio(&tauri::ipc::InvokeBody::Json(serde_json::json!({
                "audioData": [1, 2]
            })))
            .is_err()
        );
    }
}
