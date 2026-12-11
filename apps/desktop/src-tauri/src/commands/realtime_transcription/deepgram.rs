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
            if let Some((_, callback)) = &events.live {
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
                            audio.clock.meeting_ms(self.base_bytes / 32 + span.start_ms),
                            span.speaker.as_deref(),
                        )),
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
    use super::super::{run, RealtimeCommand, RealtimeDialect};
    use super::*;
    use futures::{SinkExt, StreamExt};
    use serde_json::json;
    use std::{sync::Arc, time::Duration};
    use tokio::sync::{mpsc, oneshot};
    use tokio_tungstenite::tungstenite::Message;

    #[tokio::test]
    async fn nova_pcm_socket_revises_speakers_and_drains_the_last_words_once() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (client, mut peer) = tokio::join!(
            tokio_tungstenite::connect_async(format!("ws://{address}")),
            async {
                tokio_tungstenite::accept_async(listener.accept().await.unwrap().0)
                    .await
                    .unwrap()
            }
        );
        let (send, commands) = mpsc::channel(3);
        let (finish, result) = oneshot::channel();
        let started = std::time::Instant::now();
        // A 2 s microphone setup and 5 s mute are absent from the provider clock.
        for end_ms in [2100, 7200] {
            send.send(RealtimeCommand::Append(
                vec![7; 3200],
                started + Duration::from_millis(end_ms),
            ))
            .await
            .unwrap();
        }
        send.send(RealtimeCommand::Finish(finish)).await.unwrap();
        let (notes, mut observed) = mpsc::unbounded_channel();
        let events = RealtimeEventSink {
            frontend: Arc::new(|_| panic!("Live leaked into dictation")),
            live: Some((
                started,
                Arc::new(move |kind, text, _, id, timing| {
                    let (at, speaker) = timing.unwrap();
                    notes
                        .send(format!(
                            "{kind}/{}/{at}/{}/{}",
                            id.unwrap(),
                            speaker.unwrap_or("?"),
                            text.unwrap()
                        ))
                        .unwrap();
                }),
            )),
        };
        let service = async {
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
        };
        // Supply the connected loopback socket directly. Production endpoint
        // validation stays strict, and a failed fixture cannot contact a real account.
        let actor = run(
            Default::default(),
            RealtimeDialect::Deepgram,
            "test".into(),
            client.unwrap().0,
            commands,
            &events,
            "meeting",
        );
        let (outcome, ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(actor, service)
        })
        .await
        .unwrap();
        outcome.unwrap();
        assert_eq!(result.await.unwrap().unwrap(), "Hello. Yes. Last words.");
        drop(events);
        let received: Vec<_> = std::iter::from_fn(|| observed.try_recv().ok()).collect();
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
