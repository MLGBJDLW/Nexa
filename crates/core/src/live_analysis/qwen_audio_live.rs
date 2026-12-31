//! Model Studio's Audio Live service uses a continuous PCM stream, frontend
//! functions and client delegations. Their IDs occupy separate namespaces.
use super::{
    protocol::NativeEvent, LiveEventKind, LiveProviderUsage, NativeLiveConfig, NativeLiveProtocol,
    Session,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde_json::{json, Value};

const LIVE: NativeLiveProtocol = NativeLiveProtocol::QwenAudioLive;

// The legacy picker ID selects the session model on the 3.1 service. On
// 4-Live it selects the service itself and session.model selects a variant.
pub(super) fn service(model: &str) -> Result<&str, &'static str> {
    let profile = LIVE
        .profile(model)
        .filter(|_| model.trim() == model)
        .ok_or("Choose a supported Qwen Audio Live model")?;
    if profile.session_model.is_some() {
        Ok(model)
    } else {
        LIVE.route()
            .service_model
            .as_deref()
            .ok_or("Missing Audio Live service model")
    }
}

impl NativeLiveConfig {
    pub(super) fn qwen_frontend_only(&self) -> bool {
        self.protocol == LIVE && !LIVE.supports_session_delegation(&self.model)
    }
}

pub(super) fn setup(model: &str, instructions: &str) -> Value {
    let profile = LIVE.profile(model);
    let variant = profile
        .and_then(|p| p.session_model.as_deref())
        .unwrap_or(model);
    let delegation = if profile.is_some_and(|p| p.delegation) {
        "client"
    } else {
        "none"
    };
    let mut session = json!({
        "model":variant,"instructions":instructions,"modalities":["text","audio"],
        "input_audio_format":"pcm","output_audio_format":"pcm","delegation":{"type":delegation}
    });
    if profile.is_some_and(|p| p.duplex_vad) {
        session["turn_detection"] = json!({"type":"duplex"});
    }
    json!({"type":"session.update","event_id":uuid::Uuid::new_v4(),"session":session})
}

pub(super) fn foreground_tool(name: &str) -> bool {
    !matches!(name, super::delegation::TOOL | "delegate_agent_task")
}

pub(super) fn confirm_session(model: &str, value: &Value) -> Result<(), &'static str> {
    let session = &value["session"];
    let variant = LIVE
        .profile(model)
        .and_then(|profile| profile.session_model.as_deref());
    if variant.is_none()
        || session["model"].as_str() != variant
        || session["delegation"]["type"] != "none"
    {
        return Err("Qwen Audio Live did not confirm the selected foreground model with delegation disabled");
    }
    Ok(())
}

// Snapshots are cumulative. Never add them to each other or to local mic duration.
pub(super) fn record_usage(session: &Session, value: &Value) {
    let finalized = match value["type"].as_str() {
        Some("session.usage.updated") => false,
        Some("session.closed") => true,
        _ => return,
    };
    let duration = |k: &str| {
        value["usage"][k]
            .as_f64()
            .filter(|n| *n >= 0.0 && n.is_finite())
    };
    let Some(seconds) = duration("seconds") else {
        return;
    };
    session.update(|snapshot| {
        snapshot.metrics.provider_usage = Some(LiveProviderUsage {
            seconds,
            active_seconds: duration("active_seconds"),
            paused_seconds: duration("paused_seconds"),
            finalized,
        });
        LiveEventKind::Metrics {
            metrics: Box::new(snapshot.metrics.clone()),
        }
    });
}

pub(super) fn close() -> Value {
    json!({"type":"session.close","event_id":uuid::Uuid::new_v4()})
}

pub(super) fn result(id: &str, output: &str) -> Value {
    if let Some(id) = id.strip_prefix("d:") {
        json!({"type":"session.commentary.append","delegation_id":id,"content":output})
    } else {
        json!({"type":"session.item.create","item":{"type":"function_call_output","call_id":id.strip_prefix("f:").unwrap_or(id),"output":output}})
    }
}

pub(super) fn decode(
    value: &Value,
    receive_audio: bool,
    audio_end_ms: &mut Option<f64>,
) -> Vec<NativeEvent> {
    let delta = || value["delta"].as_str().filter(|text| !text.is_empty());
    let valid_id = |id: &Value| id.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 158);
    let event = match value["type"].as_str() {
        Some("session.updated") => NativeEvent::Ready,
        Some("session.closed") => NativeEvent::Closed(match value["reason"].as_str() {
            Some("expired") => Some("The Qwen Audio Live session expired."),
            Some("content") => Some("Qwen Audio Live ended the session after a content review."),
            Some("connection_lost") => Some("The connection to Qwen Audio Live was lost."),
            Some("error") => Some("Qwen Audio Live ended the session after a provider error."),
            Some("remote_hangup") => Some("Qwen Audio Live ended the call."),
            _ => None,
        }),
        Some("session.input_transcript.delta" | "session.output_transcript.delta") => {
            let Some(text) = delta() else { return vec![] };
            NativeEvent::ContinuousCaption {
                role: if value["type"] == "session.input_transcript.delta" {
                    "user"
                } else {
                    "assistant"
                },
                text: text.into(),
                end_ms: value["end_ms"].as_u64(),
            }
        }
        Some("session.output_audio.delta") if receive_audio => {
            let Some(data) = delta() else { return vec![] };
            let mut data = data.to_owned();
            // Audio Live may omit event_id. The PCM timeline is session-wide,
            // including across user interruptions. Never deduplicate by sound.
            if let Some((start, end)) = value["start_ms"]
                .as_f64()
                .zip(value["end_ms"].as_f64())
                .filter(|(start, end)| *start >= 0.0 && end > start)
            {
                if let Some(previous) = *audio_end_ms {
                    if end <= previous {
                        return vec![];
                    }
                    if start < previous {
                        let skip = (((previous - start) * 24.0).round() as usize).saturating_mul(2);
                        if let Ok(pcm) = B64.decode(&data) {
                            data = B64.encode(pcm.get(skip..).unwrap_or_default());
                        }
                    }
                }
                *audio_end_ms = Some(end);
                if data.is_empty() {
                    return vec![];
                }
            }
            NativeEvent::OutputAudio {
                item_id: "continuous-audio".into(),
                content_index: 0,
                data,
            }
        }
        Some("session.event") => {
            let call = &value["event"]["item"];
            if !matches!(
                value["event"]["type"].as_str(),
                Some("response.output_item.added" | "response.output_item.done")
            ) || call["type"] != "function_call"
                || !valid_id(&call["call_id"])
                || !(call["status"] == "completed"
                    || (value["event"]["type"] == "response.output_item.done"
                        && call["status"].is_null()))
            {
                return vec![];
            }
            let Some(name) = call["name"]
                .as_str()
                .filter(|name| !name.is_empty() && name.len() <= 128)
            else {
                return vec![];
            };
            let args = call["arguments"]
                .as_str()
                .filter(|s| s.len() <= 32 * 1024)
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or(Value::Null);
            NativeEvent::ToolCall {
                id: format!("f:{}", call["call_id"].as_str().unwrap()),
                name: name.into(),
                args,
            }
        }
        Some("session.delegation.created") if valid_id(&value["delegation_id"]) => {
            NativeEvent::ClientTask {
                id: format!("d:{}", value["delegation_id"].as_str().unwrap()),
                offset_ms: value["offset_ms"].as_u64(),
            }
        }
        Some("error") => NativeEvent::Error(
            value["error"]["message"]
                .as_str()
                .unwrap_or("Qwen Audio Live rejected the session")
                .into(),
        ),
        _ => return vec![],
    };
    vec![event]
}
