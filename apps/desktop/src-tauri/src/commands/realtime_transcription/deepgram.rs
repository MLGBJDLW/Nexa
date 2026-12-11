//! Nova streaming uses time-bounded Results, not the chat model's turn IDs.
//! Only finalized words carry identities through the Live bridge.
use super::{emit_realtime_event, RealtimeEventSink, TranscriptUpdate};
use serde_json::Value;
use url::Url;

pub(super) fn endpoint(
    config: &nexa_core::app_settings::SpeechToTextConfig,
) -> Result<String, String> {
    if !config.is_configured() || config.api_style != "deepgram_realtime_asr" {
        return Err("Select an official Deepgram Nova streaming endpoint.".into());
    }
    let mut url = Url::parse(config.base_url.as_deref().unwrap_or_default())
        .map_err(|_| "Invalid Deepgram URL")?;
    let language = config
        .language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "auto")
        .unwrap_or("multi");
    url.query_pairs_mut()
        .append_pair("model", config.model.trim())
        .append_pair("language", language)
        .append_pair("encoding", "linear16")
        .append_pair("sample_rate", "16000")
        .append_pair("channels", "1")
        .append_pair("punctuate", "true")
        .append_pair("interim_results", "true")
        .append_pair("diarize_model", "v1");
    Ok(url.into())
}

#[derive(Debug)]
struct Span {
    start_ms: u64,
    speaker: Option<String>,
    text: String,
}

fn milliseconds(value: &Value) -> Option<u64> {
    value
        .as_f64()
        .filter(|n| n.is_finite() && *n >= 0. && *n < 864_000.)
        .map(|n| (n * 1000.).round() as u64)
}

fn spans(alternative: &Value, epoch: u32, start_ms: u64) -> Vec<Span> {
    let fallback = || {
        vec![Span {
            start_ms,
            speaker: None,
            text: alternative["transcript"]
                .as_str()
                .unwrap_or_default()
                .into(),
        }]
    };
    let Some(words) = alternative["words"]
        .as_array()
        .filter(|words| !words.is_empty())
    else {
        return fallback();
    };
    let mut result: Vec<Span> = Vec::new();
    for word in words {
        let Some(text) = word["punctuated_word"]
            .as_str()
            .or_else(|| word["word"].as_str())
            .filter(|s| !s.is_empty())
        else {
            return fallback();
        };
        let Some(at) = milliseconds(&word["start"]) else {
            return fallback();
        };
        let speaker = word["speaker"]
            .as_u64()
            .map(|n| format!("{}·{}", epoch, n.saturating_add(1)));
        if let Some(last) = result.last_mut().filter(|s| s.speaker == speaker) {
            if last.text.chars().last().is_some_and(|c| c.is_ascii())
                && text.starts_with(|c: char| c.is_ascii_alphanumeric())
            {
                last.text.push(' ');
            }
            last.text.push_str(text);
        } else {
            result.push(Span {
                start_ms: at,
                speaker,
                text: text.to_owned(),
            });
        }
    }
    // Preserve the model's original spacing and punctuation for single-speaker results.
    if result.len() == 1 {
        if let Some(text) = alternative["transcript"].as_str().filter(|s| !s.is_empty()) {
            result[0].text = text.into();
        }
    }
    result
}

#[derive(Default)]
pub(super) struct Stream {
    epoch: u32,
    base_bytes: u64,
}

impl Stream {
    pub(super) fn reconnect(&mut self, confirmed: u64) {
        self.epoch += 1;
        self.base_bytes = confirmed;
    }

    pub(super) async fn receive(
        &self,
        event: &Value,
        audio: &mut super::AudioJournal,
        events: &RealtimeEventSink,
        session_id: &str,
        sequence: &mut u64,
        prefix: &mut String,
    ) -> Result<(), String> {
        let Some(start_ms) = milliseconds(&event["start"]) else {
            return Err("Missing streaming result start".into());
        };
        let Some(duration) = milliseconds(&event["duration"]) else {
            return Err("Missing streaming result duration".into());
        };
        let end = (self.base_bytes + (start_ms + duration) * 32).min(audio.sent);
        if end <= audio.confirmed {
            return Ok(());
        }
        let alternative = &event["channel"]["alternatives"][0];
        let text = alternative["transcript"]
            .as_str()
            .ok_or("Missing streaming transcript")?;
        let complete = event["is_final"]
            .as_bool()
            .ok_or("Missing streaming finalization flag")?;
        let id = format!("audio-{}", audio.confirmed);
        if complete {
            if let Some(callback) = &events.live {
                for (i, span) in spans(alternative, self.epoch + 1, start_ms)
                    .into_iter()
                    .enumerate()
                {
                    let part = if i == 0 {
                        id.clone()
                    } else {
                        format!("{id}-{i}")
                    };
                    callback(
                        "final",
                        Some(&span.text),
                        Some("replaceSnapshot"),
                        Some(&part),
                        Some((
                            self.base_bytes / 32 + span.start_ms,
                            span.speaker.as_deref(),
                        )),
                    );
                }
            }
            audio.confirm(end).await?;
            *prefix = super::join_transcript(prefix, text);
        } else if let Some(callback) = &events.live {
            callback(
                "interim",
                Some(text),
                Some("replaceSnapshot"),
                Some(&id),
                Some((self.base_bytes / 32 + start_ms, None)),
            );
        }
        let preview = if complete {
            prefix.clone()
        } else {
            super::join_transcript(prefix, text)
        };
        emit_realtime_event(
            events,
            session_id,
            sequence,
            if complete { "final" } else { "interim" },
            Some(&preview),
            Some(TranscriptUpdate::ReplaceSnapshot),
            Some(&id),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn word_turns_have_epoch_scoped_speakers_and_no_guessed_identity() {
        let a = serde_json::json!({"transcript":"周五发版？ Yes.","words":[
            {"start":0.35, "word":"周五","speaker":0},
            {"start":0.61,"punctuated_word":"发版？","speaker":0},
            {"start":1.1,"word":"Yes.","speaker":1},
            {"start":1.3,"word":"嗯"}]});
        let turns = spans(&a, 1, 0);
        assert_eq!(turns.len(), 3);
        assert_eq!(turns[0].text, "周五发版？");
        assert_eq!(turns[0].start_ms, 350);
        assert_eq!(turns[1].speaker.as_deref(), Some("1·2"));
        assert!(turns[2].speaker.is_none());
        assert_ne!(turns[0].speaker, spans(&a, 2, 0)[0].speaker);
    }
}
