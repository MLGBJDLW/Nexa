//! Model Studio's Audio Live service uses a continuous PCM stream, frontend
//! functions and client delegations. Their IDs occupy separate namespaces.
use super::protocol::NativeEvent;
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde_json::{json, Value};

pub(super) fn setup(model: &str, instructions: &str) -> Value {
    let mut session = json!({
        "model":model,"instructions":instructions,"modalities":["text","audio"],
        "input_audio_format":"pcm","output_audio_format":"pcm","delegation":{"type":"client"}
    });
    if super::NativeLiveProtocol::QwenAudioLive
        .profile(model)
        .is_some_and(|p| p.duplex_vad)
    {
        session["turn_detection"] = json!({"type":"duplex"});
    }
    json!({"type":"session.update","event_id":uuid::Uuid::new_v4(),"session":session})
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
