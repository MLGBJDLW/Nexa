//! With diarization, Voxtral 3 streams a few words per segment and normally
//! leaves both timestamps null. Group contiguous fragments before publishing.
//! https://docs.mistral.ai/studio/audio/speech-to-text/diarize-speakers
use super::{AudioJournal, LiveTranscriptCallback, Value};

struct Turn {
    speaker: Option<u32>,
    start_ms: u64,
    text: String,
}

fn append(turns: &mut Vec<Turn>, segment: &Value, at_ms: u64) -> bool {
    let Some(text) = segment["text"].as_str().filter(|t| !t.is_empty()) else {
        return false;
    };
    // Reference clips aren't used. Never accept arbitrary strings as identities.
    let speaker = segment["speaker_id"]
        .as_str()
        .and_then(|id| id.strip_prefix("speaker_")?.parse::<u32>().ok());
    if let Some(last) = turns.last_mut().filter(|turn| turn.speaker == speaker) {
        last.text.push_str(text);
    } else {
        turns.push(Turn {
            speaker,
            start_ms: at_ms,
            text: text.to_owned(),
        });
    }
    true
}

fn matches_text(turns: &[Turn], text: &str) -> bool {
    turns
        .iter()
        .flat_map(|turn| turn.text.chars())
        .filter(|c| !c.is_whitespace())
        .eq(text.chars().filter(|c| !c.is_whitespace()))
}

pub(super) struct Stream<'a> {
    callback: &'a LiveTranscriptCallback,
    epoch: u32,
    turns: Vec<Turn>,
    published: usize,
}

impl<'a> Stream<'a> {
    pub(super) fn new(callback: &'a LiveTranscriptCallback) -> Self {
        Self {
            callback,
            epoch: 1,
            turns: Vec::new(),
            published: 0,
        }
    }

    pub(super) fn reconnect(&mut self) {
        self.epoch += 1;
        // Keep the count across replay. Sentence boundaries can change.
        self.turns.clear();
    }

    fn publish(&self, audio: &mut AudioJournal, index: usize, complete: bool) {
        let turn = &self.turns[index];
        let raw = turn.speaker.map(|id| format!("{}·{id}", self.epoch));
        let speaker = if complete {
            let end = self
                .turns
                .get(index + 1)
                .map_or(audio.sent / 32, |t| t.start_ms);
            audio.voices.resolve(raw.as_deref(), turn.start_ms, end)
        } else {
            raw.map(|id| audio.voices.labels.get(&id).cloned().unwrap_or(id))
        };
        (self.callback)(
            if complete { "final" } else { "interim" },
            Some(turn.text.trim()),
            Some("replaceSnapshot"),
            Some(&format!("audio-{}-{index}", audio.confirmed)),
            Some((audio.clock.meeting_ms(turn.start_ms), speaker.as_deref())),
        );
    }

    pub(super) fn segment(&mut self, audio: &mut AudioJournal, event: &Value) {
        // Approximate the playhead using the configured streaming delay.
        // Do not add time spent waiting for the network or processing a replay.
        let at = (audio.sent / 32)
            .saturating_sub(480)
            .max(audio.confirmed / 32);
        let previous = self.turns.len();
        if !append(&mut self.turns, event, at) {
            return;
        }
        if self.turns.len() > previous && previous > 0 {
            self.publish(audio, previous - 1, true);
        }
        self.publish(audio, self.turns.len() - 1, false);
        self.published = self.published.max(self.turns.len());
    }

    pub(super) fn finish(&mut self, audio: &mut AudioJournal, event: &Value) {
        let Some(text) = event["text"].as_str() else {
            return;
        };
        let base = audio.confirmed / 32;
        let mut corrected = Vec::new();
        if let Some(segments) = event["segments"].as_array() {
            for segment in segments {
                append(&mut corrected, segment, base);
            }
        }
        // The full transcript is authoritative. Prefer the final labels if
        // they cover it. Never attach a guessed speaker to a missing tail.
        let mut first = self.turns.len().saturating_sub(1);
        if matches_text(&corrected, text) {
            for (i, turn) in corrected.iter_mut().enumerate() {
                if let Some(previous) = self.turns.get(i) {
                    turn.start_ms = previous.start_ms;
                    if previous.speaker != turn.speaker || previous.text.trim() != turn.text.trim()
                    {
                        first = first.min(i);
                    }
                } else {
                    turn.start_ms = audio.sent / 32;
                }
            }
            self.turns = corrected;
        } else if !matches_text(&self.turns, text) {
            self.turns = vec![Turn {
                speaker: None,
                start_ms: base,
                text: text.to_owned(),
            }];
            first = 0;
        }
        for index in first..self.turns.len() {
            self.publish(audio, index, true);
        }
        for index in self.turns.len()..self.published {
            (self.callback)(
                "final",
                Some(""),
                Some("replaceSnapshot"),
                Some(&format!("audio-{}-{index}", audio.confirmed)),
                Some((audio.clock.meeting_ms(base), None)),
            );
        }
        self.published = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::super::{tests::exercise_socket, RealtimeDialect};
    use futures::{SinkExt, StreamExt};
    use serde_json::json;
    use tokio_tungstenite::tungstenite::Message;

    #[tokio::test]
    async fn speaker_fragments_form_turns_and_the_terminal_text_is_not_duplicated() {
        let (text, rows) = exercise_socket(
            RealtimeDialect::Mistral,
            3200,
            [2100, 2200],
            |mut peer| async move {
                for expected in ["input_audio.append", "input_audio.append", "input_audio.end"] {
                    let packet = peer.next().await.unwrap().unwrap().into_text().unwrap();
                    let item: serde_json::Value = serde_json::from_str(&packet).unwrap();
                    assert_eq!(item["type"], expected);
                }
                let segments = [(" Hi", 1), (" there.", 1), (" Hello!", 2), (" 好", 1)]
                    .map(|(text, speaker)| json!({
                        "type":"transcription.segment","text":text,"start":null,"end":null,
                        "speaker_id":format!("speaker_{speaker}")
                    }));
                for item in &segments {
                    peer.send(Message::Text(item.to_string().into())).await.unwrap();
                }
                let done = json!({"type":"transcription.done","text":"Hi there. Hello! 好","segments":segments});
                peer.send(Message::Text(done.to_string().into())).await.unwrap();
            },
        ).await;
        assert_eq!(text, "Hi there. Hello! 好");
        assert_eq!(
            rows.into_iter()
                .filter(|row| row.starts_with("final"))
                .collect::<Vec<_>>(),
            [
                "final/audio-0-0/2000/1·1/Hi there.",
                "final/audio-0-1/2000/1·2/Hello!",
                "final/audio-0-2/2000/1·1/好",
            ]
        );
    }
}
