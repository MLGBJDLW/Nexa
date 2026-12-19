//! Nova uses time-bounded Results. Flux sends turn snapshots and closes without Metadata.
//! Only finalized words carry identities through the Live bridge.
use super::{emit_realtime_event, RealtimeEventSink, TranscriptUpdate};
use serde_json::Value;
use url::Url;

pub(super) fn endpoint(config: &crate::app_settings::SpeechToTextConfig) -> Result<String, String> {
    let flux = config.api_style == "deepgram_flux_realtime_asr";
    if !config.is_configured() || (!flux && config.api_style != "deepgram_realtime_asr") {
        return Err("Select an official Deepgram streaming endpoint.".into());
    }
    let mut url = Url::parse(config.base_url.as_deref().unwrap_or_default())
        .map_err(|_| "Invalid Deepgram URL")?;
    let language = config
        .deepgram_language()
        .ok_or("Invalid Deepgram language")?;
    if flux {
        url.query_pairs_mut()
            .append_pair("model", config.model.trim())
            .append_pair("encoding", "linear16")
            .append_pair("sample_rate", "16000");
        if config.model.trim().starts_with("flux-general-multi") && language != "multi" {
            url.query_pairs_mut().append_pair("language_hint", language);
        }
        return Ok(url.into());
    }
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
    flux_partial: Option<(u64, String)>,
    flux_final_turn: Option<u64>,
}

impl Stream {
    pub(super) fn reconnect(&mut self, confirmed: u64) {
        self.epoch += 1;
        self.base_bytes = confirmed;
        self.flux_partial = None;
        self.flux_final_turn = None;
    }

    pub(super) async fn receive(
        &mut self,
        event: Option<&Value>,
        audio: &mut super::AudioJournal,
        events: &RealtimeEventSink,
        session_id: &str,
        sequence: &mut u64,
        prefix: &mut String,
    ) -> Result<(), String> {
        let tail;
        let (start_ms, end, complete, text, alternative) = match event {
            Some(event) if event["type"] == "TurnInfo" => {
                let turn = event["turn_index"]
                    .as_u64()
                    .ok_or("Missing Flux turn index")?;
                if self.flux_final_turn.is_some_and(|last| turn <= last) {
                    return Ok(());
                }
                let complete = match event["event"].as_str() {
                    Some("EndOfTurn") => true,
                    Some("Update" | "StartOfTurn" | "EagerEndOfTurn" | "TurnResumed") => false,
                    _ => return Ok(()),
                };
                let text = event["transcript"]
                    .as_str()
                    .ok_or("Missing Flux transcript")?;
                let start =
                    milliseconds(&event["audio_window_start"]).ok_or("Invalid Flux window")?;
                let until = milliseconds(&event["audio_window_end"])
                    .filter(|end| *end >= start)
                    .ok_or("Invalid Flux window")?;
                if complete {
                    self.flux_final_turn = Some(turn);
                    self.flux_partial = None;
                } else {
                    self.flux_partial = Some((start, text.into()));
                    if text.is_empty() {
                        return Ok(());
                    }
                }
                (start, self.base_bytes + until * 32, complete, text, None)
            }
            Some(event) => {
                let start =
                    milliseconds(&event["start"]).ok_or("Missing streaming result start")?;
                let duration =
                    milliseconds(&event["duration"]).ok_or("Missing streaming result duration")?;
                let alternative = &event["channel"]["alternatives"][0];
                let text = alternative["transcript"]
                    .as_str()
                    .ok_or("Missing streaming transcript")?;
                let complete = event["is_final"]
                    .as_bool()
                    .ok_or("Missing streaming finalization flag")?;
                (
                    start,
                    self.base_bytes + (start + duration) * 32,
                    complete,
                    text,
                    Some(alternative),
                )
            }
            None => {
                let Some((start, text)) = self.flux_partial.take() else {
                    return Ok(());
                };
                if text.is_empty() {
                    return Ok(());
                }
                tail = text;
                (start, audio.sent, true, tail.as_str(), None)
            }
        };
        let end = end.min(audio.sent);
        if end <= audio.confirmed {
            return Ok(());
        }
        let id = format!("audio-{}", audio.confirmed);
        if complete {
            if let Some((_, callback)) = &events.live {
                let turns = match alternative {
                    Some(words) => spans(words, self.epoch + 1, start_ms),
                    None => vec![Span {
                        start_ms,
                        speaker: None,
                        text: text.into(),
                    }],
                };
                for (i, span) in turns.iter().enumerate() {
                    let start = self.base_bytes / 32 + span.start_ms;
                    let until = turns
                        .get(i + 1)
                        .map_or(end / 32, |s| self.base_bytes / 32 + s.start_ms);
                    let speaker = audio.voices.resolve(span.speaker.as_deref(), start, until);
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
                        Some((audio.clock.meeting_ms(start), speaker.as_deref())),
                    );
                }
            }
            audio.confirm(end).await?;
            super::append_transcript(prefix, text);
            if events.live.is_none() {
                emit_realtime_event(
                    events,
                    session_id,
                    sequence,
                    "final",
                    Some(prefix),
                    Some(TranscriptUpdate::ReplaceSnapshot),
                    Some(&id),
                );
            }
        } else if let Some((_, callback)) = &events.live {
            callback(
                "interim",
                Some(text),
                Some("replaceSnapshot"),
                Some(&id),
                Some((
                    audio.clock.meeting_ms(self.base_bytes / 32 + start_ms),
                    None,
                )),
            );
        } else {
            super::emit_interim(events, session_id, sequence, &id, prefix, text);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{tests::exercise_socket, RealtimeDialect};
    use super::*;
    use futures::{SinkExt, StreamExt};
    use serde_json::json;
    use std::{sync::Arc, time::Duration};
    use tokio_tungstenite::tungstenite::Message;

    #[tokio::test]
    async fn nova_pcm_socket_revises_speakers_and_drains_the_last_words_once() {
        let (text, received) = exercise_socket(
            RealtimeDialect::Deepgram,
            3200,
            [2100, 7200],
            |mut peer| async move {
                let packet = |v: Value| Message::Text(v.to_string().into());
                assert_eq!(
                    peer.next().await.unwrap().unwrap(),
                    Message::Binary(vec![7; 3_200].into())
                );
                let mut first = json!({"type":"Results","start":0,"duration":0.1,"is_final":false,
                "channel":{"alternatives":[{"transcript":"Hel"}]}});
                peer.send(packet(first.clone())).await.unwrap();
                first["is_final"] = json!(true);
                first["channel"]["alternatives"][0] = json!({"transcript":"Hello. Yes.","words":[
                {"start":0.01,"punctuated_word":"Hello.","speaker":0},
                {"start":0.05,"punctuated_word":"Yes.","speaker":1}]});
                peer.send(packet(first.clone())).await.unwrap();
                peer.send(packet(first)).await.unwrap(); // duplicate provider final
                assert_eq!(
                    peer.next().await.unwrap().unwrap(),
                    Message::Binary(vec![7; 3_200].into())
                );
                assert_eq!(
                    peer.next().await.unwrap().unwrap(),
                    packet(json!({"type":"CloseStream"}))
                );
                peer.send(packet(
                    json!({"type":"Results","start":0.1,"duration":0.1,"is_final":true,
                "channel":{"alternatives":[{"transcript":"Last words."}]}}),
                ))
                .await
                .unwrap();
                peer.send(packet(json!({"type":"Metadata"}))).await.unwrap();
            },
        )
        .await;
        assert_eq!(text, "Hello. Yes. Last words.");
        assert_eq!(
            received,
            [
                "interim/audio-0/2000/?/Hel",
                "final/audio-0/2010/1·1/Hello.",
                "final/audio-0-1/2050/1·2/Yes.",
                "final/audio-3200/7100/?/Last words."
            ]
        );
    }

    #[tokio::test]
    async fn flux_v2_uses_global_turn_windows_and_commits_the_last_update_on_close() {
        let mut config = crate::app_settings::SpeechToTextConfig {
            provider: "deepgram".into(),
            api_style: "deepgram_flux_realtime_asr".into(),
            model: "flux-general-multi-v1.5".into(),
            language: Some("zh-CN".into()),
            api_key: "test".into(),
            base_url: Some("wss://api.deepgram.com/v2/listen".into()),
            ..Default::default()
        };
        assert_eq!(endpoint(&config).unwrap(), "wss://api.deepgram.com/v2/listen?model=flux-general-multi-v1.5&encoding=linear16&sample_rate=16000&language_hint=zh-CN");
        assert!(!config.native_diarization());
        config.model = "flux-general-multi-v1.0".into();
        assert!(endpoint(&config).is_err());
        config.language = None;
        assert!(!endpoint(&config).unwrap().contains("language_hint"));
        config.model = "nova-3".into();
        assert!(endpoint(&config).is_err());
        config.model = "flux-general-en-v1.5".into();
        config.base_url = Some("wss://api.eu.deepgram.com/v2/listen".into());
        assert!(endpoint(&config).is_err());
        let (text, events) = exercise_socket(
            RealtimeDialect::DeepgramFlux,
            2560,
            [2080, 7160],
            |mut peer| async move {
                let pcm = Message::Binary(vec![7; 2560].into());
                let turn = |index, kind, text| {
                    Message::Text(
                        json!({
                            "type":"TurnInfo","event":kind,"turn_index":index,
                            "audio_window_start":0.08 * f64::from(index),
                            "audio_window_end":0.08 * f64::from(index+1),
                            "transcript":text
                        })
                        .to_string()
                        .into(),
                    )
                };
                assert_eq!(peer.next().await.unwrap().unwrap(), pcm);
                let first = turn(0, "EndOfTurn", "First.");
                peer.send(first.clone()).await.unwrap();
                peer.send(first).await.unwrap();
                assert_eq!(peer.next().await.unwrap().unwrap(), pcm);
                assert_eq!(
                    peer.next().await.unwrap().unwrap(),
                    Message::Text(r#"{"type":"CloseStream"}"#.into())
                );
                peer.send(turn(1, "Update", "Las")).await.unwrap();
                peer.send(turn(1, "Update", "Last.")).await.unwrap();
                peer.send(Message::Close(None)).await.unwrap();
            },
        )
        .await;
        assert_eq!(text, "First. Last.");
        assert_eq!(
            events,
            [
                "final/audio-0/2000/?/First.",
                "interim/audio-2560/7080/?/Las",
                "interim/audio-2560/7080/?/Last.",
                "final/audio-2560/7080/?/Last."
            ]
        );
    }

    #[test]
    fn replay_keeps_gaps_inside_the_unconfirmed_tail() {
        let mut stream = Stream::default();
        let mut clock = super::super::LiveClock::default();
        let start = std::time::Instant::now();
        let events = RealtimeEventSink {
            frontend: Arc::new(|_| {}),
            live: Some((start, Arc::new(|_, _, _, _, _| {}))),
        };
        for (i, end) in [300, 410, 500, 5_600, 5_690].into_iter().enumerate() {
            clock.track(
                &events,
                i as u64 * 3200,
                3200,
                start + Duration::from_millis(end),
                16_000,
            );
        }
        assert_eq!(clock.pauses.len(), 2);
        stream.reconnect(3200);
        assert_eq!(clock.meeting_ms(stream.base_bytes / 32 + 100), 400);
        assert_eq!(clock.meeting_ms(stream.base_bytes / 32 + 210), 5_510);
    }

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
