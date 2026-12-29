//! Tencent ASR v2. Each connection owns its sentence and speaker numbers.
//! No voiceprint context is requested or carried across reconnects.
use super::{
    emit_realtime_event, AudioJournal, RealtimeEventSink, Socket, TranscriptUpdate,
    SESSION_READY_TIMEOUT,
};
use crate::app_settings::SpeechToTextConfig;
use base64::{engine::general_purpose::STANDARD, Engine};
use futures::StreamExt;
use ring::hmac;
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

const INVALID: &str = "Invalid Tencent ASR response";

fn signed_url(
    config: &SpeechToTextConfig,
    timestamp: u64,
    nonce: u32,
    voice: Uuid,
) -> Result<String, String> {
    // is_configured pins the endpoint, model, numeric app ID and ASCII secret ID.
    if config.api_style != "tencent_realtime_asr" || !config.is_configured() {
        return Err("Invalid Tencent ASR endpoint, model or API key".into());
    }
    let mut parts = config.api_key.trim().split(':');
    let (Some(app), Some(id), Some(secret)) = (parts.next(), parts.next(), parts.next()) else {
        return Err("Invalid Tencent ASR API key".into());
    };
    // V2 signs the host, path and sorted query, without scheme or signature.
    // https://cloud.tencent.com/document/product/1093/131127
    let expired = timestamp + 300;
    let model = config.model.trim();
    let diarization = if config.native_diarization() {
        "&speaker_diarization=1"
    } else {
        ""
    };
    let canonical = format!(
        "asr.cloud.tencent.com/asr/v2/{app}?engine_model_type={model}\
         &expired={expired}&needvad=1&nonce={nonce}&result_mod=1&secretid={id}\
         &sentence_strategy=0{diarization}&timestamp={timestamp}&voice_format=1&voice_id={voice}"
    );
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret.as_bytes());
    let signature = STANDARD.encode(hmac::sign(&key, canonical.as_bytes()));
    let encoded = url::form_urlencoded::byte_serialize(signature.as_bytes()).collect::<String>();
    Ok(format!("wss://{canonical}&signature={encoded}"))
}

pub(super) fn should_reconnect(event: &Value) -> bool {
    matches!(event["code"].as_i64(), Some(4008 | 4009 | 5000..=5002))
}

// Provider messages may echo a signed URL. Only allow static diagnostics through.
fn check_code(event: &Value) -> Result<(), String> {
    Err(match event["code"].as_i64() {
        Some(0) => return Ok(()),
        Some(4001 | 4007 | 4010) => "Unsupported Tencent ASR request",
        Some(4002) => "Tencent ASR authentication failed",
        Some(4003 | 6001) => "Check Tencent ASR service permission and region",
        Some(4004 | 4005) => "Tencent ASR quota exhausted",
        Some(4006) => "Tencent ASR concurrency limit reached",
        Some(_) => "Tencent ASR interrupted the stream",
        None => INVALID,
    }
    .into())
}

pub(super) async fn connect(config: &SpeechToTextConfig) -> Result<Socket, String> {
    let now = std::time::UNIX_EPOCH
        .elapsed()
        .map_err(|_| "Invalid system time")?
        .as_secs();
    let nonce = Uuid::new_v4().as_fields().0.max(1);
    let voice = Uuid::new_v4();
    let url = signed_url(config, now, nonce, voice)?;
    tokio::time::timeout(SESSION_READY_TIMEOUT, async {
        let (mut socket, _) = tokio_tungstenite::connect_async(url)
            .await
            .map_err(|_| "Unable to connect to Tencent ASR")?;
        while let Some(Ok(frame)) = socket.next().await {
            match frame {
                Message::Text(payload) => {
                    let event: Value = serde_json::from_str(&payload).map_err(|_| INVALID)?;
                    check_code(&event)?;
                    if event["voice_id"] != voice.to_string() {
                        return Err(INVALID.into());
                    }
                    return Ok(socket);
                }
                Message::Ping(_) | Message::Pong(_) => continue,
                _ => break,
            }
        }
        Err("Tencent ASR closed during handshake".into())
    })
    .await
    .map_err(|_| "Timed out connecting to Tencent ASR")?
}

#[derive(Default)]
pub(super) struct Stream {
    plain: bool,
    epoch: u32,
    base_bytes: u64,
    confirmed_id: Option<u64>,
    recent: BTreeMap<u64, Row>,
    replay_keys: VecDeque<String>,
    last_anchor: Option<u64>,
}

struct Row {
    key: String,
    at_ms: u64,
    speaker: Option<u64>,
    text: String,
    complete: bool,
}

impl Stream {
    pub(super) fn new(config: &SpeechToTextConfig) -> Self {
        Self {
            plain: config.model.trim() == "16k_zh_en_2.0",
            ..Self::default()
        }
    }

    pub(super) fn reconnect(&mut self, confirmed: u64) {
        self.epoch += 1;
        self.base_bytes = confirmed;
        self.confirmed_id = None;
        // Replay can give the same unconfirmed audio new sentence IDs.
        for row in self.recent.values().rev().filter(|row| !row.complete) {
            self.replay_keys.push_front(row.key.clone());
        }
        self.recent.clear();
    }

    pub(super) async fn receive(
        &mut self,
        event: &Value,
        audio: &mut AudioJournal,
        events: &RealtimeEventSink,
        session_id: &str,
        sequence: &mut u64,
        prefix: &mut String,
    ) -> Result<bool, String> {
        check_code(event)?;
        let finished = event["final"].as_u64() == Some(1);
        let list = match &event["sentences"] {
            Value::Null => &[][..],
            sentences => sentences["sentence_list"]
                .as_array()
                .ok_or(INVALID)?
                .as_slice(),
        };
        // The provider sends a growing ordered snapshot. Sealed text is immutable,
        // but the speaker of a recently sealed sentence can still become known.
        // https://cloud.tencent.com/document/product/1093/130881
        let first = self.recent.first_key_value().map_or(0, |(&id, _)| id);
        let skip = list.partition_point(|s| s["sentence_id"].as_u64().is_some_and(|id| id < first));
        let mut confirmed = audio.confirmed;
        for item in &list[skip..] {
            let id = item["sentence_id"].as_u64().ok_or(INVALID)?;
            let complete = match item["sentence_type"].as_u64() {
                Some(0) => false,
                Some(1) => true,
                _ => return Err(INVALID.into()),
            };
            let speaker = item["speaker_id"]
                .as_u64()
                .filter(|n| !self.plain && *n <= 9);
            let final_seen = self.confirmed_id.is_some_and(|last| id <= last);
            if final_seen {
                let Some(row) = self.recent.get_mut(&id) else {
                    continue;
                };
                if !complete || speaker.is_none() || speaker == row.speaker || events.live.is_none()
                {
                    continue;
                }
                row.speaker = speaker;
            } else {
                let text = item["sentence"].as_str().ok_or(INVALID)?;
                if text.trim().is_empty() {
                    continue;
                }
                let start = item["start_time"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or(INVALID)?;
                let at_ms = audio
                    .clock
                    .meeting_ms(self.base_bytes / 32 + u64::from(start));
                if complete
                    && self
                        .recent
                        .range(..id)
                        .next_back()
                        .is_some_and(|(_, prev)| !prev.complete)
                {
                    return Err(INVALID.into());
                }
                let row = self.recent.entry(id).or_insert_with(|| Row {
                    // Several interim sentences can share a PCM checkpoint.
                    key: self.replay_keys.pop_front().unwrap_or_else(|| {
                        if self.last_anchor.replace(confirmed) == Some(confirmed) {
                            format!("audio-{confirmed}-{}-{id}", self.epoch + 1)
                        } else {
                            format!("audio-{confirmed}")
                        }
                    }),
                    at_ms,
                    speaker,
                    text: String::new(),
                    complete: false,
                });
                if !complete && row.text == text && row.speaker == speaker && row.at_ms == at_ms {
                    continue;
                }
                if complete {
                    let end = item["end_time"]
                        .as_u64()
                        .and_then(|n| u32::try_from(n).ok())
                        .ok_or(INVALID)?;
                    if end < start {
                        return Err(INVALID.into());
                    }
                    confirmed =
                        confirmed.max((self.base_bytes + u64::from(end) * 32).min(audio.sent));
                    self.confirmed_id = Some(id);
                    super::append_transcript(prefix, text);
                }
                row.at_ms = at_ms;
                row.speaker = speaker;
                row.text = text.to_owned();
                row.complete = complete;
            }
            let row = &self.recent[&id];
            if let Some((_, callback)) = &events.live {
                let native = row.speaker.map(|n| format!("{}·{}", self.epoch + 1, n + 1));
                let base = self.base_bytes / 32;
                let label = if row.complete {
                    let start =
                        base.saturating_add(item["start_time"].as_u64().unwrap_or_default());
                    let end = base.saturating_add(item["end_time"].as_u64().unwrap_or_default());
                    audio
                        .voices
                        .resolve(native.as_deref(), start, end.min(audio.sent / 32))
                } else {
                    native.map(|id| audio.voices.labels.get(&id).cloned().unwrap_or(id))
                };
                callback(
                    if row.complete { "final" } else { "interim" },
                    Some(&row.text),
                    Some("replaceSnapshot"),
                    Some(&row.key),
                    Some((row.at_ms, label.as_deref())),
                );
            } else if row.complete {
                emit_realtime_event(
                    events,
                    session_id,
                    sequence,
                    "final",
                    Some(prefix),
                    Some(TranscriptUpdate::ReplaceSnapshot),
                    Some(&row.key),
                );
            } else {
                super::emit_interim(events, session_id, sequence, &row.key, prefix, &row.text);
            }
            if self.recent.len() > 160
                && self
                    .recent
                    .pop_first()
                    .is_some_and(|(_, row)| !row.complete)
            {
                return Err(INVALID.into());
            }
        }
        if confirmed > audio.confirmed {
            audio.confirm(confirmed).await?;
        }
        if finished
            && (!self.replay_keys.is_empty() || self.recent.values().any(|row| !row.complete))
        {
            return Err("Tencent ASR ended before confirming the last sentence".into());
        }
        Ok(finished)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{sync::Arc, time::Instant};

    #[test]
    fn signs_the_exact_v2_request_and_never_sends_or_reports_the_secret() {
        let mut config = SpeechToTextConfig {
            api_style: "tencent_realtime_asr".into(),
            api_key: "123:IdABC:testSecret".into(),
            base_url: Some("wss://asr.cloud.tencent.com/asr/v2".into()),
            model: "16k_zh_en_speaker_2.0".into(),
            ..Default::default()
        };
        let voice = Uuid::parse_str("123e4567-e89b-42d3-a456-426614174000").unwrap();
        let request = |cfg: &SpeechToTextConfig| signed_url(cfg, 1700000000, 8, voice);
        // Independently computed with Node crypto.createHmac, covering + / and =.
        let url = request(&config).unwrap();
        let expected = "wss://asr.cloud.tencent.com/asr/v2/123?engine_model_type=16k_zh_en_speaker_2.0\
            &expired=1700000300&needvad=1&nonce=8&result_mod=1&secretid=IdABC&sentence_strategy=0\
            &speaker_diarization=1&timestamp=1700000000&voice_format=1&voice_id=123e4567-e89b-42d3-a456-426614174000\
            &signature=4NHT76h8h9DmDniLhZX%2BW2q%2FWR8%3D";
        assert!(url == expected, "Tencent V2 test vector mismatch");
        config.model = "16k_zh_en_2.0".into();
        let plain = request(&config).unwrap();
        assert!(plain.contains("engine_model_type=16k_zh_en_2.0&"));
        assert!(!plain.contains("speaker_diarization"));
        config.model = "16k_zh_en_meeting_speaker".into();
        let meeting = request(&config).unwrap();
        assert!(meeting.contains("engine_model_type=16k_zh_en_meeting_speaker&"));
        assert!(meeting.contains("&speaker_diarization=1&"));
        assert!(!meeting.contains("speaker_context"));
        assert!(!Stream::new(&config).plain);
        config.model = "16k_zh_en_2.0&unsafe=1".into();
        assert!(request(&config).is_err());
        config.model = "16k_zh_en_speaker_2.0".into();
        let rejected = json!({"code":4002, "message":url, "speaker_context_id":"private"});
        assert!(
            check_code(&rejected).unwrap_err() == "Tencent ASR authentication failed",
            "Tencent V2 diagnostics must not echo the provider response"
        );
        assert!(!should_reconnect(&rejected));
        assert!(should_reconnect(&json!({"code":4008})));
        let base = config.base_url.take();
        config.base_url = Some("wss://untrusted.invalid/asr/v2".into());
        assert!(request(&config).is_err());
        config.base_url = base;
        for key in ["123:bad&nonce=2:testSecret", "123:abc:", "123:abc:abc:abc"] {
            config.api_key = key.into();
            assert!(request(&config).is_err());
        }
    }

    #[tokio::test]
    async fn concurrent_partials_have_distinct_ids_and_an_early_end_does_not_acknowledge_them() {
        let events = RealtimeEventSink {
            frontend: Arc::new(|_| {}),
            live: None,
        };
        let mut audio = AudioJournal::new().unwrap();
        audio.append(&[0; 3200]).await.unwrap();
        audio.sent = audio.end;
        let mut stream = Stream::default();
        let mut prefix = String::new();
        let mut sequence = 0;
        let snapshot = json!({"code":0,"sentences":{"sentence_list":[
            {"sentence_id":0,"sentence_type":0,"sentence":"First","speaker_id":0,"start_time":0,"end_time":40},
            {"sentence_id":1,"sentence_type":0,"sentence":"Next","speaker_id":1,"start_time":50,"end_time":100}]}});
        stream
            .receive(
                &snapshot,
                &mut audio,
                &events,
                "test",
                &mut sequence,
                &mut prefix,
            )
            .await
            .unwrap();
        assert_ne!(stream.recent[&0].key, stream.recent[&1].key);
        assert!(stream
            .receive(
                &json!({"code":0, "final":1}),
                &mut audio,
                &events,
                "test",
                &mut sequence,
                &mut prefix
            )
            .await
            .is_err());
        assert_eq!(audio.confirmed, 0);
        assert!(prefix.is_empty());
    }

    #[tokio::test]
    async fn a_long_snapshot_does_not_republish_evicted_sentences() {
        let events = RealtimeEventSink {
            frontend: Arc::new(|_| {}),
            live: None,
        };
        let mut audio = AudioJournal::new().unwrap();
        audio.append(&vec![0; 320 * 200]).await.unwrap();
        audio.sent = audio.end;
        let mut stream = Stream::default();
        let mut prefix = String::new();
        let mut sequence = 0;
        let items: Vec<_> = (0..200)
            .map(|id| {
                json!({
                    "sentence_id":id,"sentence_type":1,"sentence":"word","speaker_id":0,
                    "start_time":id*10,"end_time":(id+1)*10
                })
            })
            .collect();
        let event = json!({"code":0, "sentences":{"sentence_list":items}});
        for _ in 0..2 {
            stream
                .receive(
                    &event,
                    &mut audio,
                    &events,
                    "test",
                    &mut sequence,
                    &mut prefix,
                )
                .await
                .unwrap();
        }
        assert_eq!(stream.recent.len(), 160);
        assert_eq!(prefix.split_whitespace().count(), 200);
        assert_eq!(sequence, 200);
        assert_eq!(audio.confirmed, 64_000);
    }

    #[tokio::test]
    async fn repeated_snapshots_only_emit_changes_and_replay_reuses_the_unfinished_row() {
        let (send, mut received) = tokio::sync::mpsc::unbounded_channel();
        let events = RealtimeEventSink {
            frontend: Arc::new(|_| panic!("dictation must not receive meeting content")),
            live: Some((
                Instant::now(),
                Arc::new(move |kind, text, _, id, timing| {
                    let (at, speaker) = timing.unwrap();
                    send.send(format!(
                        "{kind}/{}/{at}/{}/{}",
                        id.unwrap(),
                        speaker.unwrap_or("?"),
                        text.unwrap()
                    ))
                    .unwrap();
                }),
            )),
        };
        let mut audio = AudioJournal::new().unwrap();
        audio.append(&[0; 6400]).await.unwrap();
        audio.sent = audio.end;
        let mut stream = Stream::default();
        let mut prefix = String::new();
        let mut seq = 0;
        let mut snapshot = json!({"code":0,"sentences":{"sentence_list":[
            {"sentence_id":0,"sentence_type":1,"sentence":"一","speaker_id":-1,"start_time":10,"end_time":80},
            {"sentence_id":1,"sentence_type":0,"sentence":"二","speaker_id":0,"start_time":90,"end_time":140}]}});
        for _ in 0..2 {
            assert!(!stream
                .receive(
                    &snapshot,
                    &mut audio,
                    &events,
                    "meeting",
                    &mut seq,
                    &mut prefix
                )
                .await
                .unwrap());
        }
        assert_eq!(audio.confirmed, 2560);
        snapshot["sentences"]["sentence_list"][0]["speaker_id"] = json!(1);
        snapshot["sentences"]["sentence_list"][1]["sentence"] = json!("二三");
        stream
            .receive(
                &snapshot,
                &mut audio,
                &events,
                "meeting",
                &mut seq,
                &mut prefix,
            )
            .await
            .unwrap();
        stream.reconnect(audio.confirmed);
        let last = json!({"code":0,"final":1,"sentences":{"sentence_list":[
            {"sentence_id":0,"sentence_type":1,"sentence":"二三四","speaker_id":0,"start_time":10,"end_time":120}]}});
        assert!(stream
            .receive(&last, &mut audio, &events, "meeting", &mut seq, &mut prefix)
            .await
            .unwrap());
        assert_eq!(audio.confirmed, 6400);
        assert_eq!(prefix, "一 二三四");
        let rows: Vec<_> = std::iter::from_fn(|| received.try_recv().ok()).collect();
        assert_eq!(
            rows,
            [
                "final/audio-0/10/?/一",
                "interim/audio-2560/90/1·1/二",
                "final/audio-0/10/1·2/一",
                "interim/audio-2560/90/1·1/二三",
                "final/audio-2560/90/2·1/二三四",
            ]
        );
    }
}
