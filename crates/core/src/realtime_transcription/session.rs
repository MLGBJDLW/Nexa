//! A microphone recording outlives individual provider sockets. Unconfirmed
//! PCM is journaled on disk and replayed after reconnect; utterance commits
//! advance the audio checkpoint, never stop the microphone.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
#[path = "deepgram.rs"]
mod deepgram;
#[path = "tencent.rs"]
mod tencent;
#[path = "voxtral.rs"]
mod voxtral;
use tokio::io::AsyncWriteExt;
use tokio::time::Instant;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;
const OPENAI_ROTATE_AFTER: Duration = Duration::from_secs(55 * 60);
const JOURNAL_CHECKPOINT_BYTES: u64 = 1024 * 1024;
const WRITE_TIMEOUT: Duration = Duration::from_secs(15);

fn provider_diagnostic(
    config: &crate::app_settings::SpeechToTextConfig,
    message: String,
) -> String {
    let key = config.api_key.trim();
    if key.is_empty() {
        return message;
    }
    let encoded = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("key", key)
        .finish();
    message
        .replace(encoded.trim_start_matches("key="), "[redacted]")
        .replace(key, "[redacted]")
}

fn gemini_endpoint(config: &crate::app_settings::SpeechToTextConfig) -> Result<String, String> {
    let mut url = Url::parse(config.base_url.as_deref().unwrap_or_default())
        .map_err(|_| "Invalid Gemini transcription endpoint")?;
    let scheme = match url.scheme() {
        "https" | "wss" => "wss",
        "http" | "ws" => "ws",
        _ => return Err("Invalid Gemini transcription endpoint scheme".into()),
    };
    url.set_scheme(scheme)
        .map_err(|_| "Invalid Gemini transcription endpoint")?;
    if !url.path().ends_with(".BidiGenerateContent") {
        url.set_path(
            "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent",
        );
    }
    url.set_query(None);
    url.query_pairs_mut()
        .append_pair("key", config.api_key.trim());
    Ok(url.to_string())
}

pub(super) async fn connect(
    config: &crate::app_settings::SpeechToTextConfig,
    dialect: RealtimeDialect,
    task_id: &str,
    meeting: bool,
) -> Result<Socket, String> {
    if dialect == RealtimeDialect::Tencent {
        return tencent::connect(config).await;
    }
    let endpoint = if dialect.is_deepgram() {
        deepgram::endpoint(config)?
    } else if dialect == RealtimeDialect::Gemini {
        gemini_endpoint(config)?
    } else if dialect == RealtimeDialect::DashScopeTask {
        crate::dashscope_speech::task_endpoint(config.base_url.as_deref().unwrap_or_default())?
    } else if dialect == RealtimeDialect::Mistral {
        build_mistral_realtime_endpoint(
            config.base_url.as_deref().unwrap_or_default(),
            &config.model,
        )?
    } else {
        build_realtime_endpoint(
            config.base_url.as_deref().unwrap_or_default(),
            &config.model,
        )?
    };
    let mut request = endpoint
        .into_client_request()
        .map_err(|error| format!("Invalid Realtime WebSocket request: {error}"))?;
    if dialect != RealtimeDialect::Gemini {
        request.headers_mut().insert(
            "Authorization",
            format!(
                "{} {}",
                if dialect.is_deepgram() {
                    "Token"
                } else {
                    "Bearer"
                },
                config.api_key.trim()
            )
            .parse()
            .map_err(|_| "Invalid realtime authorization header")?,
        );
    }
    request.headers_mut().insert(
        "User-Agent",
        crate::USER_AGENT
            .parse()
            .map_err(|_| "Invalid User-Agent header")?,
    );
    let (mut socket, _) = tokio::time::timeout(
        SESSION_READY_TIMEOUT,
        tokio_tungstenite::connect_async(request),
    )
    .await
    .map_err(|_| "Timed out connecting to realtime transcription")?
    .map_err(|error| {
        provider_diagnostic(
            config,
            format!("Unable to connect to realtime transcription: {error}"),
        )
    })?;
    if dialect.is_deepgram() {
        if dialect == RealtimeDialect::DeepgramFlux {
            wait_for_session_ready(&mut socket, dialect, task_id, false)
                .await
                .map_err(|error| provider_diagnostic(config, error))?;
        }
        return Ok(socket);
    }
    if dialect == RealtimeDialect::Mistral {
        wait_for_session_ready(&mut socket, dialect, task_id, true)
            .await
            .map_err(|error| provider_diagnostic(config, error))?;
    }
    // gpt-live-transcribe requires client commits; server/semantic VAD is not
    // supported even when this session belongs to a Live meeting.
    let mut update =
        build_session_update(dialect, &config.model, config.language.as_deref(), task_id);
    if meeting && dialect == RealtimeDialect::Mistral && config.native_diarization() {
        update["session"]["diarize"] = Value::Bool(true);
    }
    socket
        .send(Message::Text(update.to_string().into()))
        .await
        .map_err(|error| format!("Unable to configure realtime transcription: {error}"))?;
    wait_for_session_ready(&mut socket, dialect, task_id, false)
        .await
        .map_err(|error| provider_diagnostic(config, error))?;
    Ok(socket)
}

#[derive(Default)]
struct LiveClock {
    bytes_per_ms: u64,
    // (absolute PCM position in ms, additional elapsed time in ms). Only keep
    // pauses that can still affect an unconfirmed word or a reconnect replay.
    pauses: std::collections::VecDeque<(u64, u64)>,
}

impl LiveClock {
    fn track(
        &mut self,
        events: &RealtimeEventSink,
        start_bytes: u64,
        bytes: usize,
        received: std::time::Instant,
        rate: u32,
    ) {
        let Some((started, _)) = &events.live else {
            return;
        };
        // Measure before the ASR queue, so provider backpressure/replay is
        // independent of microphone pauses. PCM16 mono at 16 or 24 kHz.
        self.bytes_per_ms = u64::from(rate) / 500;
        let elapsed = received.saturating_duration_since(*started).as_millis() as u64;
        let shift = elapsed.saturating_sub((start_bytes + bytes as u64) / self.bytes_per_ms);
        // Ignore small variations in the arrival of 100 ms microphone packets.
        if self
            .pauses
            .back()
            .is_none_or(|(_, last)| shift > last + 150)
        {
            self.pauses
                .push_back((start_bytes / self.bytes_per_ms, shift));
        }
    }

    fn meeting_ms(&self, pcm_ms: u64) -> u64 {
        let after = self.pauses.partition_point(|(start, _)| *start <= pcm_ms);
        pcm_ms + after.checked_sub(1).map_or(0, |i| self.pauses[i].1)
    }

    fn confirm(&mut self, pcm_ms: u64) {
        while self
            .pauses
            .get(1)
            .is_some_and(|(start, _)| *start <= pcm_ms)
        {
            self.pauses.pop_front();
        }
    }
}

enum JournalStorage {
    File(tokio::fs::File),
    // The phone's permanent recording is encrypted by its host. Keep only
    // unacknowledged PCM in RAM, including while a socket is reconnecting.
    Memory(std::collections::VecDeque<u8>, Arc<AtomicU64>),
}

/// Native labels are authoritative within one provider socket. A new socket
/// can reuse those numbers for different people. Carry a label across only
/// when its local acoustic cluster has a unique, non-conflicting match.
#[derive(Default)]
struct LiveVoices {
    tracker: super::voice::VoiceTracker,
    epoch: String,
    labels: HashMap<String, String>,
    clusters: HashMap<String, Option<String>>,
}

impl LiveVoices {
    fn native(&mut self, id: &str, start_ms: u64, end_ms: u64) -> String {
        let epoch = id.split_once('·').map_or("", |(prefix, _)| prefix);
        if self.epoch != epoch {
            self.labels.clear();
            epoch.clone_into(&mut self.epoch);
        }
        let key = self.tracker.speaker(start_ms, end_ms);
        let label = self.labels.get(id).cloned().unwrap_or_else(|| {
            let matched = key
                .as_ref()
                .and_then(|k| self.clusters.get(k)?.as_ref())
                .filter(|old| !self.labels.values().any(|used| used == *old));
            let next = matched.cloned().unwrap_or_else(|| id.to_owned());
            self.labels.insert(id.to_owned(), next.clone());
            next
        });
        if let Some(key) = key {
            self.clusters
                .entry(key)
                .and_modify(|value| {
                    if value.as_ref() != Some(&label) {
                        *value = None;
                    }
                })
                .or_insert_with(|| Some(label.clone()));
        }
        label
    }

    fn resolve(&mut self, native: Option<&str>, start: u64, end: u64) -> Option<String> {
        if let Some(id) = native {
            return Some(self.native(id, start, end));
        }
        let key = self.tracker.speaker(start, end)?;
        self.clusters.get(&key).cloned().unwrap_or(Some(key))
    }
}

struct AudioJournal {
    voices: LiveVoices,
    clock: LiveClock,
    storage: JournalStorage,
    origin: u64,
    confirmed: u64,
    end: u64,
    sent: u64,
    // A finalized spool is read in place; its owner retains deletion authority.
    source_header_bytes: u64,
}
impl AudioJournal {
    fn new() -> Result<Self, String> {
        let file = tempfile::tempfile()
            .map_err(|error| format!("Unable to retain realtime audio: {error}"))?;
        Ok(Self::empty(JournalStorage::File(
            tokio::fs::File::from_std(file),
        )))
    }

    fn empty(storage: JournalStorage) -> Self {
        Self {
            storage,
            voices: LiveVoices::default(),
            origin: 0,
            confirmed: 0,
            end: 0,
            sent: 0,
            source_header_bytes: 0,
            clock: LiveClock::default(),
        }
    }
    async fn accept(
        &mut self,
        bytes: &[u8],
        received: std::time::Instant,
        dialect: RealtimeDialect,
        events: &RealtimeEventSink,
    ) -> Result<(), String> {
        self.clock.track(
            events,
            self.end,
            bytes.len(),
            received,
            dialect.sample_rate(),
        );
        self.append(bytes).await
    }
    async fn append(&mut self, bytes: &[u8]) -> Result<(), String> {
        if self.source_header_bytes != 0 {
            return Err("Cannot append to a finalized recording".into());
        }
        match &mut self.storage {
            JournalStorage::Memory(data, _) => data.extend(bytes),
            JournalStorage::File(file) => {
                file.seek(SeekFrom::Start(self.end - self.origin))
                    .await
                    .map_err(|e| e.to_string())?;
                file.write_all(bytes)
                    .await
                    .map_err(|e| format!("Unable to retain realtime audio: {e}"))?;
            }
        }
        self.end += bytes.len() as u64;
        Ok(())
    }
    async fn next(&mut self, maximum: usize) -> Result<Vec<u8>, String> {
        let length = (self.end - self.sent).min(maximum as u64) as usize;
        let start = self.sent - self.origin;
        match &mut self.storage {
            JournalStorage::Memory(data, _) => {
                let offset = start as usize;
                Ok(data.range(offset..offset + length).copied().collect())
            }
            JournalStorage::File(file) => {
                let mut bytes = vec![0; length];
                file.seek(SeekFrom::Start(self.source_header_bytes + start))
                    .await
                    .map_err(|e| e.to_string())?;
                file.read_exact(&mut bytes)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(bytes)
            }
        }
    }
    async fn confirm(&mut self, end: u64) -> Result<(), String> {
        self.confirmed = self.confirmed.max(end.min(self.sent));
        self.clock
            .confirm(self.confirmed / self.clock.bytes_per_ms.max(32));
        let file = match &mut self.storage {
            JournalStorage::Memory(data, pending) => {
                let bytes = self.confirmed - self.origin;
                data.drain(..bytes as usize);
                pending.fetch_sub(bytes, Ordering::Relaxed);
                self.origin = self.confirmed;
                return Ok(());
            }
            JournalStorage::File(file) => file,
        };
        if self.source_header_bytes != 0 {
            return Ok(());
        }
        if self.confirmed == self.end {
            file.set_len(0).await.map_err(|e| e.to_string())?;
            self.origin = self.end;
        } else if self.confirmed - self.origin >= JOURNAL_CHECKPOINT_BYTES {
            // Reclaim only acknowledged PCM. The tail remains byte-identical
            // and the file handle's lifetime owns cleanup on cancel or exit.
            let replacement = tempfile::tempfile().map_err(|e| e.to_string())?;
            let mut replacement = tokio::fs::File::from_std(replacement);
            file.seek(SeekFrom::Start(self.confirmed - self.origin))
                .await
                .map_err(|e| e.to_string())?;
            tokio::io::copy(
                &mut (&mut *file).take(self.end - self.confirmed),
                &mut replacement,
            )
            .await
            .map_err(|e| e.to_string())?;
            *file = replacement;
            self.origin = self.confirmed;
        }
        Ok(())
    }
}

#[derive(Default)]
struct UtteranceBoundary {
    frames: u64,
    silent_frames: u64,
    speech: bool,
    nonzero: bool,
}
impl UtteranceBoundary {
    fn append(&mut self, pcm: &[u8], sample_rate: u32) -> bool {
        let (samples, _) = pcm.as_chunks::<2>();
        let frames = samples.len() as u64;
        self.nonzero |= pcm.iter().any(|byte| *byte != 0);
        let speech = samples
            .iter()
            .any(|sample| i16::from_le_bytes(*sample).unsigned_abs() >= 400);
        self.frames += frames;
        self.speech |= speech;
        self.silent_frames = if speech {
            0
        } else {
            self.silent_frames + frames
        };
        // A processing segment may end during continuous speech, but the
        // logical recording, microphone, journal and transcript stay alive.
        (self.speech && self.silent_frames >= u64::from(sample_rate) * 2 / 5)
            || self.frames >= u64::from(sample_rate) * 30
    }
}

fn append_transcript(prefix: &mut String, suffix: &str) {
    if prefix.is_empty() {
        prefix.push_str(suffix);
    } else if !suffix.trim().is_empty() {
        prefix.truncate(prefix.trim_end().len());
        if !prefix.is_empty() {
            prefix.push(' ');
        }
        prefix.push_str(suffix.trim_start());
    }
}

// DashScope seals individual sentences long before it acknowledges the whole
// audio journal. Provider item IDs change on reconnect, so key Live rows by
// checkpoint and sentence order, retaining the last publication across replay.
struct LiveSentences<'a> {
    callback: &'a LiveTranscriptCallback,
    qwen4_epoch: Option<u32>,
    published: Vec<(String, bool)>,
    seen: usize,
    cursor_ms: u64,
    vad: HashMap<String, (u64, Option<u64>)>,
}

impl LiveSentences<'_> {
    fn timing(&mut self, event: &Value) {
        let Some(id) = event["item_id"].as_str() else {
            return;
        };
        match event["type"].as_str() {
            Some("input_audio_buffer.speech_started") => {
                if let Some(start) = event["audio_start_ms"].as_u64() {
                    self.vad.insert(id.to_owned(), (start, None));
                }
            }
            Some("input_audio_buffer.speech_stopped") => {
                if let Some((_, end)) = self.vad.get_mut(id) {
                    *end = event["audio_end_ms"].as_u64();
                }
            }
            _ => {}
        }
    }

    fn publish(
        &mut self,
        audio: &mut AudioJournal,
        event: &Value,
        (index, text, complete): (usize, &str, bool),
    ) {
        let checkpoint = audio.confirmed;
        let base = checkpoint / 32;
        let sent = audio.sent / 32;
        let sentence = event
            .pointer("/payload/output/sentence")
            .unwrap_or(&Value::Null);
        let vad = event["item_id"].as_str().and_then(|id| self.vad.get(id));
        let start = sentence["begin_time"]
            .as_u64()
            .or_else(|| vad.map(|v| v.0))
            .map_or(self.cursor_ms.max(base), |ms| base.saturating_add(ms))
            .min(sent);
        let end = sentence["end_time"]
            .as_u64()
            .or_else(|| vad.and_then(|v| v.1))
            .map_or(sent, |ms| base.saturating_add(ms).min(sent));
        if complete {
            self.cursor_ms = self.cursor_ms.max(end);
        }
        self.seen = self.seen.max(index + 1);
        if self.published.len() == index {
            self.published.push(Default::default());
        }
        let (previous, was_complete) = &mut self.published[index];
        if (*was_complete && !complete) || (*was_complete == complete && previous.as_str() == text)
        {
            return;
        }
        text.clone_into(previous);
        *was_complete = complete;
        let speaker = if complete {
            // Qwen Audio 4 speaker separation is invitation-only. Never turn
            // it on for an ordinary account. Accept a supplied final label
            // for this socket only, falling back to local acoustic grouping.
            let native = self.qwen4_epoch.and_then(|epoch| {
                let id = sentence["speaker_id"].as_str()?.trim();
                (!id.is_empty()
                    && id.len() <= 64
                    && id != "-1"
                    && !id.eq_ignore_ascii_case("unknown")
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
                .then(|| format!("{epoch}·{id}"))
            });
            audio.voices.resolve(native.as_deref(), start, end)
        } else {
            None
        };
        (self.callback)(
            if complete { "final" } else { "interim" },
            Some(text),
            Some("replaceSnapshot"),
            Some(&format!("audio-{checkpoint}-{index}")),
            Some((audio.clock.meeting_ms(start), speaker.as_deref())),
        );
    }

    fn seal(&mut self, checkpoint: u64, replayed: &str) {
        // A replay can combine two old hypotheses into a single sentence.
        // Do not erase a confirmed sentence if the replay omitted it entirely.
        for index in self.seen..self.published.len() {
            let (text, complete) = &self.published[index];
            if *complete && !replayed.contains(text.trim()) {
                continue;
            }
            (self.callback)(
                "final",
                Some(""),
                Some("replaceSnapshot"),
                Some(&format!("audio-{checkpoint}-{index}")),
                Some((0, None)),
            );
        }
        self.published.clear();
        self.seen = 0;
    }
}

fn emit_interim(
    events: &RealtimeEventSink,
    session_id: &str,
    sequence: &mut u64,
    id: &str,
    prefix: &str,
    current: &str,
) {
    // Live consumes only this segment. Dictation replaces its whole draft.
    let mut draft;
    let text = if events.live.is_some() {
        current
    } else {
        draft = prefix.to_owned();
        append_transcript(&mut draft, current);
        &draft
    };
    emit_realtime_event(
        events,
        session_id,
        sequence,
        "interim",
        Some(text),
        Some(TranscriptUpdate::ReplaceSnapshot),
        Some(id),
    );
}
pub(super) fn permanent_provider_error(message: &str) -> bool {
    let lower = message.to_lowercase();
    [
        "unauthorized",
        "authentication",
        "concurrency limit",
        "api key",
        "permission",
        "quota exhausted",
        "insufficient_quota",
        "unsupported",
        "invalid model",
        "401 unauthorized",
        "403 forbidden",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}
fn should_rotate(dialect: RealtimeDialect, elapsed: Duration) -> bool {
    (dialect == RealtimeDialect::OpenAi && elapsed >= OPENAI_ROTATE_AFTER)
        || (dialect == RealtimeDialect::Gemini && elapsed >= Duration::from_secs(570))
}

// Only a Live backlog changes the cadence on providers that permit it.
// Deepgram throttles above 1.25x. DashScope's 16 kHz SDK example uses 1024
// bytes / 30 ms, so we stay below that ratio even when catching up.
fn recovery_interval(dialect: RealtimeDialect) -> Duration {
    Duration::from_millis(match dialect {
        RealtimeDialect::Deepgram => 85,
        RealtimeDialect::DeepgramFlux => 80,
        RealtimeDialect::Tencent => 200,
        RealtimeDialect::DashScope | RealtimeDialect::DashScopeTask => 95,
        RealtimeDialect::OpenAi | RealtimeDialect::Gemini | RealtimeDialect::Mistral => 50,
    })
}

pub(super) async fn run(
    config: crate::app_settings::SpeechToTextConfig,
    dialect: RealtimeDialect,
    task_id: String,
    socket: Socket,
    commands: mpsc::Receiver<RealtimeCommand>,
    events: &RealtimeEventSink,
    session_id: &str,
) -> Result<(), String> {
    run_with_audio(
        config,
        dialect,
        (task_id, socket),
        commands,
        events,
        session_id,
        AudioJournal::new()?,
    )
    .await
}

pub(super) async fn run_buffered(
    config: crate::app_settings::SpeechToTextConfig,
    dialect: RealtimeDialect,
    commands: mpsc::Receiver<RealtimeCommand>,
    events: RealtimeEventSink,
    pending: Arc<AtomicU64>,
) -> Result<(), String> {
    // Audio is already entering the bounded channel during the first dial.
    // A phone can start recording without network coverage.
    let task_id = Uuid::new_v4().simple().to_string();
    let mut delay = Duration::from_millis(250);
    let mut sequence = 0;
    let socket = loop {
        match connect(&config, dialect, &task_id, true).await {
            Ok(socket) => break socket,
            Err(message) if permanent_provider_error(&message) => return Err(message),
            Err(_) => {
                if delay == Duration::from_millis(250) {
                    emit_realtime_event(
                        &events,
                        &task_id,
                        &mut sequence,
                        "reconnecting",
                        None,
                        None,
                        None,
                    );
                }
                tokio::time::sleep(delay).await;
                delay = (delay * 2).min(Duration::from_secs(15));
            }
        }
    };
    emit_realtime_event(
        &events,
        &task_id,
        &mut sequence,
        "connected",
        None,
        None,
        None,
    );
    let audio = AudioJournal::empty(JournalStorage::Memory(Default::default(), pending));
    run_with_audio(
        config,
        dialect,
        (task_id.clone(), socket),
        commands,
        &events,
        &task_id,
        audio,
    )
    .await
}

pub(super) async fn replay(
    wav_path: &Path,
    config: &crate::app_settings::SpeechToTextConfig,
) -> Result<String, String> {
    let dialect = RealtimeDialect::from_config(config)?;
    let mut file = tokio::fs::File::open(wav_path)
        .await
        .map_err(|error| error.to_string())?;
    let mut header = [0; 44];
    file.read_exact(&mut header)
        .await
        .map_err(|error| error.to_string())?;
    let end = u64::from(replay_wav_data_bytes(&header, dialect.sample_rate())?);
    if file
        .metadata()
        .await
        .map_err(|error| error.to_string())?
        .len()
        != end + 44
    {
        return Err("Managed realtime WAV length does not match its header".into());
    }
    let audio = AudioJournal {
        voices: LiveVoices::default(),
        storage: JournalStorage::File(file),
        origin: 0,
        confirmed: 0,
        end,
        sent: 0,
        source_header_bytes: 44,
        clock: LiveClock::default(),
    };
    let task_id = Uuid::new_v4().simple().to_string();
    let socket = connect(config, dialect, &task_id, false).await?;
    let (sender, commands) = mpsc::channel(1);
    let (response, result) = oneshot::channel();
    sender
        .send(RealtimeCommand::Finish(response, None))
        .await
        .map_err(|error| error.to_string())?;
    let events = RealtimeEventSink {
        frontend: Arc::new(|_| {}),
        live: None,
    };
    run_with_audio(
        config.clone(),
        dialect,
        (task_id, socket),
        commands,
        &events,
        "replay",
        audio,
    )
    .await?;
    drop(sender);
    result
        .await
        .map_err(|_| "Realtime replay ended without a transcript".to_string())?
}

async fn run_with_audio(
    config: crate::app_settings::SpeechToTextConfig,
    dialect: RealtimeDialect,
    (mut task_id, mut socket): (String, Socket),
    mut commands: mpsc::Receiver<RealtimeCommand>,
    events: &RealtimeEventSink,
    session_id: &str,
    mut audio: AudioJournal,
) -> Result<(), String> {
    let mut deepgram = deepgram::Stream::default();
    let mut tencent = tencent::Stream::new(&config);
    let mut voxtral = events
        .live
        .as_ref()
        .filter(|_| dialect == RealtimeDialect::Mistral && config.native_diarization())
        .map(|(_, callback)| voxtral::Stream::new(callback));
    let tencent_v2 = dialect == RealtimeDialect::Tencent;
    let flux = dialect == RealtimeDialect::DeepgramFlux;
    let buffered = matches!(audio.storage, JournalStorage::Memory(..));
    let mut flushed_until = 0;
    let mut last_packet = Instant::now();
    let mut prefix = String::new();
    let mut transcript = RealtimeTranscript::default();
    let mut sentences = events
        .live
        .as_ref()
        .filter(|_| dialect.waits_for_session_finished())
        .map(|(_, callback)| LiveSentences {
            callback,
            qwen4_epoch: (dialect == RealtimeDialect::DashScopeTask
                && config.model.trim() == crate::dashscope_speech::QWEN_AUDIO_4_ASR)
                .then_some(1),
            published: Vec::new(),
            seen: 0,
            cursor_ms: 0,
            vad: HashMap::new(),
        });
    let mut sequence = 0;
    let mut pending_final = None;
    let mut progress: Option<tokio::sync::watch::Sender<DrainProgress>> = None;
    let mut final_progress_at: Option<Instant> = None;
    let mut pending_commit: Option<u64> = None;
    let mut expected_item: Option<String> = None;
    let mut committed_at: Option<Instant> = None;
    let mut acknowledged_items = std::collections::HashSet::new();
    let mut boundary = UtteranceBoundary::default();
    let mut input_started = false;
    let mut connected_at = Instant::now();
    let mut retry_delay = Duration::from_millis(250);
    // Tencent requires 1:1 delivery, including reconnects. Never burst delayed
    // packets or send fake silence to hold the connection while the mic is muted.
    let cadence = Duration::from_millis(if tencent_v2 {
        200
    } else if flux {
        80
    } else {
        100
    });
    let mut tick = tokio::time::interval(cadence);
    if tencent_v2 {
        tick.reset();
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    } else {
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    }
    let packet = (dialect.sample_rate() as usize * 2 * cadence.as_millis() as usize) / 1000;
    let work: Result<(), String> = async {
        loop {
            // Buffered meetings persist rows through the callback. Their stop
            // command never returns the dictation draft to the caller.
            if buffered { prefix.clear(); }
            if let Some(progress) = &progress {
                progress.send_if_modified(|p| p.advance(audio.sent, audio.confirmed, audio.end, dialect.sample_rate()));
            }
            let mut reconnect = false;
            let mut checkpoint = false;
            let mut paused_stream = false;
            tokio::select! {
                command = commands.recv() => match command {
                    Some(RealtimeCommand::Append(bytes, received)) => {
                        let caught_up = audio.sent == audio.end;
                        audio.accept(&bytes, received, dialect, events).await?;
                        // A worklet and the socket timer have independent clocks.
                        // If a packet just missed the tick, do not make Live wait
                        // another full interval. Preserve transport pacing during
                        // replay and never accelerate Tencent's 1:1 clock.
                        if caught_up && events.live.is_some() && !tencent_v2 && pending_commit.is_none()
                            && audio.end - audio.sent >= packet as u64
                            && (audio.sent == 0 || last_packet.elapsed() >= recovery_interval(dialect)) {
                            tick.reset_immediately();
                        }
                    }
                    Some(RealtimeCommand::Finish(response, updates)) => {
                        if pending_final.is_some() { let _ = response.send(Err("Realtime transcription is already finishing".into())); }
                        else { pending_final = Some(response); progress = updates; final_progress_at = Some(Instant::now()); }
                    }
                    None => return Ok(()),
                },
                _ = tick.tick() => {
                    if final_progress_at.is_some_and(|at| at.elapsed() >= REPLAY_FINAL_TRANSCRIPT_TIMEOUT) {
                        return Err("Realtime service made no transcription progress; the recording remains saved for retry".into());
                    }
                    if pending_commit.is_none() && audio.sent < audio.end && (!tencent_v2
                        || audio.end - audio.sent >= packet as u64 || pending_final.is_some()
                        || last_packet.elapsed() >= Duration::from_millis(500)) {
                        let bytes = audio.next(packet).await?;
                        let commit = boundary.append(&bytes, dialect.sample_rate());
                        if dialect == RealtimeDialect::Gemini && !input_started {
                            input_started = matches!(tokio::time::timeout(WRITE_TIMEOUT, socket.send(Message::Text(serde_json::json!({"realtimeInput":{"activityStart":{}}}).to_string().into()))).await, Ok(Ok(())));
                            reconnect = !input_started;
                        }
                        if !reconnect { match tokio::time::timeout(WRITE_TIMEOUT, socket.send(audio_message(dialect, &bytes))).await {
                            Ok(Ok(())) => {
                                last_packet = Instant::now();
                                if events.live.is_some() {
                                    audio.voices.tracker.push(audio.sent, &bytes, dialect.sample_rate());
                                }
                                audio.sent += bytes.len() as u64;
                                if tencent_v2 {
                                    input_started = true;
                                } else if events.live.is_some() && audio.end - audio.sent >= packet as u64 {
                                    tick.reset_after(recovery_interval(dialect));
                                }
                                retry_delay = Duration::from_millis(250);
                                // Draining a long saved recording is progress,
                                // including silence before its first utterance.
                                if pending_final.is_some() { final_progress_at = Some(Instant::now()); }
                            }
                            _ => reconnect = true,
                        } }
                        // Text-only Voxtral sends its only final on input_audio.end.
                        // Diarized Voxtral emits turns while the socket stays open.
                        let segment = matches!(dialect, RealtimeDialect::OpenAi | RealtimeDialect::Gemini)
                            || (events.live.is_some() && dialect == RealtimeDialect::Mistral && voxtral.is_none()
                                && boundary.frames >= u64::from(dialect.sample_rate()) * 15);
                        if !reconnect && segment && commit { pending_commit = Some(audio.sent); }
                    }
                    // Silence can yield no sentence acknowledgments on either
                    // phone service. Leave half the replay budget for audio
                    // arriving while a terminal acknowledgment is outstanding.
                    let unconfirmed = audio.sent - audio.confirmed;
                    if (buffered || voxtral.is_some() || flux) && !reconnect && pending_commit.is_none() && unconfirmed >= 60 * 32_000 {
                        pending_commit = Some(audio.sent);
                    }
                    if buffered && dialect == RealtimeDialect::Deepgram && !reconnect && pending_commit.is_none()
                        && pending_final.is_none() && audio.sent > flushed_until && unconfirmed > 0
                        && ((audio.sent == audio.end && last_packet.elapsed() >= Duration::from_millis(600))
                            || (unconfirmed >= 45 * 32_000 && audio.confirmed >= flushed_until)) {
                        // Flush a muted partial, or ask for any outstanding
                        // results before rolling a stalled socket. Finalize
                        // itself is not an acknowledgment of the audio.
                        reconnect = !matches!(tokio::time::timeout(WRITE_TIMEOUT, socket.send(Message::Text(r#"{"type":"Finalize"}"#.into()))).await, Ok(Ok(())));
                        flushed_until = audio.sent;
                    }
                    if dialect == RealtimeDialect::Deepgram && !reconnect && pending_commit.is_none() && last_packet.elapsed() >= Duration::from_secs(4) {
                        reconnect = !matches!(tokio::time::timeout(WRITE_TIMEOUT, socket.send(Message::Text(r#"{"type":"KeepAlive"}"#.into()))).await, Ok(Ok(())));
                        last_packet = Instant::now();
                    }
                    if !reconnect && pending_commit.is_none() && pending_final.is_some() && audio.sent == audio.end {
                        if audio.sent == audio.confirmed && !(tencent_v2 && input_started) {
                            resolve_pending_final(&mut pending_final, Ok(std::mem::take(&mut prefix)));
                            return Ok(());
                        }
                        pending_commit = Some(audio.sent);
                    }
                    // Flux has no Nova KeepAlive. Idle Tencent sockets close at 6 s. Seal the last
                    // sentence early and defer opening a new stream until resume.
                    if (tencent_v2 || flux) && !reconnect && pending_commit.is_none() && audio.sent == audio.end
                        && last_packet.elapsed() >= Duration::from_secs(4) {
                        if input_started || (flux && audio.sent > audio.confirmed) { pending_commit = Some(audio.sent); }
                        else { paused_stream = true; reconnect = true; }
                    }
                    if !reconnect && should_rotate(dialect, connected_at.elapsed()) && pending_commit.is_none() {
                        if audio.sent == audio.confirmed { reconnect = true; }
                        else { pending_commit = Some(audio.sent); }
                    }
                    // Commit exactly once at an explicit audio boundary. We
                    // retain later microphone audio on disk while finals arrive.
                    if !reconnect && pending_commit.is_some() && expected_item.is_none() {
                        expected_item = Some(String::new());
                        committed_at = Some(Instant::now());
                        for message in finish_messages(dialect, &task_id) {
                            if !matches!(tokio::time::timeout(WRITE_TIMEOUT, socket.send(Message::Text(message.to_string().into()))).await, Ok(Ok(()))) { reconnect = true; break; }
                        }
                    }
                    if committed_at.is_some_and(|at| at.elapsed() >= FINAL_TRANSCRIPT_TIMEOUT) {
                        reconnect = true;
                    }
                },
                incoming = socket.next() => match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let Ok(event) = serde_json::from_str::<Value>(&text) else { continue; };
                        if dialect == RealtimeDialect::Gemini && pending_commit.is_some() && !boundary.nonzero
                            && event.pointer("/serverContent/turnComplete").and_then(Value::as_bool) == Some(true) {
                            checkpoint = true;
                        }
                        if dialect == RealtimeDialect::DashScopeTask && event.pointer("/header/task_id").and_then(Value::as_str) != Some(task_id.as_str()) { continue; }
                        if dialect == RealtimeDialect::OpenAi && pending_commit.is_some()
                            && event["type"] == "input_audio_buffer.committed" {
                            expected_item = event["item_id"].as_str().map(str::to_owned).or(expected_item);
                        }
                        if dialect.is_deepgram() {
                            match event["type"].as_str() {
                                Some(kind) if (kind == "Results" && !flux) || (kind == "TurnInfo" && flux) => {
                                    deepgram.receive(Some(&event), &mut audio, events, session_id, &mut sequence, &mut prefix).await?;
                                    if pending_final.is_some() { final_progress_at = Some(Instant::now()); }
                                    continue;
                                }
                                Some("Metadata") if !flux => {
                                    // CloseStream returns metadata after all final results.
                                    // Confirm only the boundary sent on this socket.
                                    let Some(end) = pending_commit.take() else { continue };
                                    audio.confirm(end).await?;
                                    if pending_final.is_some() && audio.confirmed == audio.end {
                                        resolve_pending_final(&mut pending_final, Ok(std::mem::take(&mut prefix)));
                                        return Ok(());
                                    }
                                    paused_stream = true;
                                    reconnect = true;
                                }
                                Some("Error") => return Err("Deepgram rejected the transcription stream".into()),
                                _ => continue,
                            }
                        } else if tencent_v2 {
                            if !tencent::should_reconnect(&event) {
                                let finished = tencent.receive(&event, &mut audio, events, session_id, &mut sequence, &mut prefix).await?;
                                if pending_final.is_some() { final_progress_at = Some(Instant::now()); }
                                if !finished { continue; }
                                if let Some(end) = pending_commit.take() {
                                    audio.confirm(end).await?;
                                    if pending_final.is_some() && audio.confirmed == audio.end {
                                        resolve_pending_final(&mut pending_final, Ok(std::mem::take(&mut prefix)));
                                        return Ok(());
                                    }
                                    paused_stream = true;
                                }
                            }
                            reconnect = true;
                        } else {
                        if let Some(rows) = &mut voxtral {
                            match event["type"].as_str() {
                                Some("transcription.segment" | "transcription.text.delta") => {
                                    rows.segment(&mut audio, &event);
                                    continue;
                                }
                                Some("transcription.done") if pending_commit.is_some() => {
                                    rows.finish(&mut audio, &event);
                                }
                                _ => {}
                            }
                        }
                        if let Some(rows) = &mut sentences { rows.timing(&event); }
                        match parse_server_event(dialect, &event) {
                            ParsedRealtimeServerEvent::Interim { utterance_id, text, update } => {
                                if utterance_id.as_ref().is_some_and(|id| acknowledged_items.contains(id)) { continue; }
                                let item = transcript.update(utterance_id.as_deref(), &text, update == TranscriptUpdate::AppendDelta, false);
                                if let Some(rows) = &mut sentences {
                                    rows.publish(&mut audio, &event, item);
                                    continue;
                                }
                                let current = transcript.snapshot();
                                let logical_id = format!("audio-{}", audio.confirmed);
                                emit_interim(events, session_id, &mut sequence, &logical_id, &prefix, &current);
                            }
                            ParsedRealtimeServerEvent::Final { utterance_id, text } => {
                                if utterance_id.as_ref().is_some_and(|id| acknowledged_items.contains(id)) { continue; }
                                let item = transcript.update(utterance_id.as_deref(), &text, false, true);
                                if matches!(dialect, RealtimeDialect::OpenAi | RealtimeDialect::Gemini | RealtimeDialect::Mistral) {
                                    checkpoint = pending_commit.is_some() && expected_item.as_deref().is_none_or(|id| id.is_empty() || Some(id) == utterance_id.as_deref());
                                    if checkpoint { if let Some(id) = utterance_id { acknowledged_items.insert(id); } }
                                } else if pending_commit.is_none() && audio.sent - audio.confirmed >= JOURNAL_CHECKPOINT_BYTES {
                                    // Qwen ASR has no recording duration cap.
                                    // A sentence boundary checkpoints the transport
                                    // journal so reconnection replays a short tail.
                                    pending_commit = Some(audio.sent);
                                }
                                if let Some(rows) = &mut sentences {
                                    rows.publish(&mut audio, &event, item);
                                } else if !checkpoint {
                                    let current = transcript.snapshot();
                                    let logical_id = format!("audio-{}", audio.confirmed);
                                    emit_interim(events, session_id, &mut sequence, &logical_id, &prefix, &current);
                                }
                            }
                            ParsedRealtimeServerEvent::SessionFinished => { checkpoint = pending_commit.is_some(); if !checkpoint { reconnect = true; } }
                            ParsedRealtimeServerEvent::Error(message) => {
                                if permanent_provider_error(&message) { return Err(message); }
                                reconnect = true;
                            }
                            ParsedRealtimeServerEvent::Other => {}
                        } }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        if !matches!(tokio::time::timeout(WRITE_TIMEOUT, socket.send(Message::Pong(payload))).await, Ok(Ok(()))) { reconnect = true; }
                    }
                    Some(Ok(Message::Close(frame))) if flux && expected_item.is_some()
                        && frame.as_ref().is_none_or(|f| u16::from(f.code) == 1000) => {
                        // Flux sends no Metadata or EndOfTurn for the final partial. Only
                        // an acknowledged CloseStream can make that last snapshot durable.
                        if let Some(end) = pending_commit.take() {
                            deepgram.receive(None, &mut audio, events, session_id, &mut sequence, &mut prefix).await?;
                            audio.confirm(end).await?;
                            if pending_final.is_some() && audio.confirmed == audio.end {
                                resolve_pending_final(&mut pending_final, Ok(std::mem::take(&mut prefix)));
                                return Ok(());
                            }
                            paused_stream = true;
                        }
                        reconnect = true;
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => reconnect = true,
                    Some(Ok(_)) => {}
                }
            }
            if checkpoint {
                let text = transcript.finish()?;
                let start = audio.confirmed;
                let end = pending_commit.take().unwrap_or(audio.sent);
                let scale = u64::from(dialect.sample_rate()) / 500;
                let at = audio.clock.meeting_ms(start / scale);
                append_transcript(&mut prefix, &text);
                audio.confirm(end).await?;
                if pending_final.is_some() { final_progress_at = Some(Instant::now()); }
                if let Some(rows) = &mut sentences {
                    rows.seal(start, &text);
                } else if let Some((_, callback)) = &events.live {
                    if voxtral.is_none() {
                    let speaker = audio.voices.resolve(None, start / scale, end / scale);
                    callback("final", Some(&text), Some("replaceSnapshot"), Some(&format!("audio-{start}")), Some((at, speaker.as_deref())));
                    }
                } else {
                    emit_realtime_event(events, session_id, &mut sequence, "final", Some(&prefix), Some(TranscriptUpdate::ReplaceSnapshot), Some(&format!("audio-{start}")));
                }
                transcript = RealtimeTranscript::default();
                expected_item = None;
                committed_at = None;
                boundary = UtteranceBoundary::default();
                input_started = false;
                if pending_final.is_some() && audio.confirmed == audio.end {
                    resolve_pending_final(&mut pending_final, Ok(std::mem::take(&mut prefix)));
                    return Ok(());
                }
                reconnect = dialect.waits_for_session_finished() || dialect == RealtimeDialect::Mistral
                    || should_rotate(dialect, connected_at.elapsed());
            }
            if reconnect {
                if let Some(rows) = &mut voxtral { rows.reconnect(); }
                deepgram.reconnect(audio.confirmed);
                if tencent_v2 || paused_stream {
                    if tencent_v2 && input_started { tencent.reconnect(audio.confirmed); }
                    let _ = tokio::time::timeout(Duration::from_secs(1), socket.close(None)).await;
                    while audio.end == audio.confirmed {
                        if pending_final.is_some() {
                            resolve_pending_final(&mut pending_final, Ok(std::mem::take(&mut prefix)));
                            return Ok(());
                        }
                        match commands.recv().await {
                            Some(RealtimeCommand::Append(bytes, received)) => audio.accept(&bytes, received, dialect, events).await?,
                            Some(RealtimeCommand::Finish(response, _)) => pending_final = Some(response),
                            None => return Ok(()),
                        }
                    }
                }
                audio.sent = audio.confirmed;
                flushed_until = audio.confirmed;
                pending_commit = None;
                expected_item = None;
                committed_at = None;
                acknowledged_items.clear();
                boundary = UtteranceBoundary::default();
                input_started = false;
                transcript = RealtimeTranscript::default();
                if let Some(rows) = &mut sentences {
                    rows.seen = 0;
                    rows.cursor_ms = audio.confirmed / 32;
                    rows.vad.clear();
                    rows.qwen4_epoch = rows.qwen4_epoch.map(|epoch| epoch.saturating_add(1));
                }
                let mut planned = paused_stream || (checkpoint && events.live.is_some());
                if !planned {
                    emit_realtime_event(events, session_id, &mut sequence, "reconnecting", None, None, None);
                }
                loop {
                    if final_progress_at.is_some_and(|at| at.elapsed() >= REPLAY_FINAL_TRANSCRIPT_TIMEOUT) {
                        return Err("Realtime service is still unavailable; the recording remains saved for retry".into());
                    }
                    task_id = Uuid::new_v4().simple().to_string();
                    let delay = if planned { Duration::ZERO } else { retry_delay };
                    let reconnect = async {
                        tokio::time::sleep(delay).await;
                        connect(&config, dialect, &task_id, events.live.is_some()).await
                    };
                    tokio::pin!(reconnect);
                    let result = loop {
                        tokio::select! {
                            result = &mut reconnect => break result,
                            command = commands.recv() => match command {
                                Some(RealtimeCommand::Append(bytes, received)) => audio.accept(&bytes, received, dialect, events).await?,
                                Some(RealtimeCommand::Finish(response, updates)) => {
                                    if pending_final.is_none() { pending_final = Some(response); progress = updates; final_progress_at = Some(Instant::now()); }
                                    else { let _ = response.send(Err("Realtime transcription is already finishing".into())); }
                                }
                                None => return Ok(()),
                            }
                        }
                    };
                    match result {
                        Ok(connected) => {
                            socket = connected;
                            connected_at = Instant::now();
                            last_packet = connected_at;
                            if tencent_v2 { tick.reset(); }
                            emit_realtime_event(events, session_id, &mut sequence, "connected", None, None, None);
                            break;
                        }
                        Err(message) if permanent_provider_error(&message) => return Err(message),
                        Err(_) => {
                            if planned {
                                planned = false;
                                emit_realtime_event(events, session_id, &mut sequence, "reconnecting", None, None, None);
                            }
                            retry_delay = (retry_delay * 2).min(Duration::from_secs(15));
                        }
                    }
                }
            }
        }
    }.await.map_err(|message| provider_diagnostic(&config, message));
    if let Err(message) = &work {
        resolve_pending_final(&mut pending_final, Err(message.clone()));
        emit_realtime_event(
            events,
            session_id,
            &mut sequence,
            "error",
            Some(message),
            None,
            None,
        );
    }
    let _ = tokio::time::timeout(Duration::from_secs(1), socket.close(None)).await;
    work
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn loopback() -> (Socket, WebSocketStream<tokio::net::TcpStream>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (client, peer) = tokio::join!(
            tokio_tungstenite::connect_async(format!("ws://{}", listener.local_addr().unwrap())),
            async {
                tokio_tungstenite::accept_async(listener.accept().await.unwrap().0)
                    .await
                    .unwrap()
            }
        );
        (client.unwrap().0, peer)
    }

    #[tokio::test]
    async fn nova_silence_cannot_exhaust_the_phone_replay_buffer() {
        let (client, mut peer) = loopback().await;
        let (send, commands) = mpsc::channel(1);
        let events = RealtimeEventSink {
            frontend: Arc::new(|_| panic!("Live leaked into dictation")),
            live: Some((std::time::Instant::now(), Arc::new(|_, _, _, _, _| {}))),
        };
        // Model a connected recognizer that accepted a minute of silence
        // without publishing a single final utterance.
        let bytes = 60 * 32_000;
        let pending = Arc::new(AtomicU64::new(bytes));
        let mut audio =
            AudioJournal::empty(JournalStorage::Memory(Default::default(), pending.clone()));
        audio.append(&vec![0; bytes as usize]).await.unwrap();
        audio.sent = audio.end;
        let actor = run_with_audio(
            Default::default(),
            RealtimeDialect::Deepgram,
            ("test".into(), client),
            commands,
            &events,
            "phone",
            audio,
        );
        let service = async {
            let msg = peer.next().await.unwrap().unwrap().into_text().unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&msg).unwrap()["type"],
                "CloseStream"
            );
            assert_eq!(pending.load(Ordering::Relaxed), bytes);
            peer.send(Message::Text(r#"{"type":"Metadata","duration":60}"#.into()))
                .await
                .unwrap();
            while pending.load(Ordering::Relaxed) != 0 {
                tokio::task::yield_now().await;
            }
            drain_live_audio(&send, 0).await.unwrap();
        };
        let (outcome, ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(actor, service)
        })
        .await
        .unwrap();
        outcome.unwrap();
    }

    #[tokio::test]
    async fn phone_flushes_a_muted_nova_utterance_and_releases_confirmed_audio() {
        use serde_json::json;
        let (client, mut peer) = loopback().await;
        let (send, commands) = mpsc::channel(2);
        let (notes, mut observed) = mpsc::unbounded_channel();
        let started = std::time::Instant::now();
        let events = RealtimeEventSink {
            frontend: Arc::new(|_| panic!("Live leaked into dictation")),
            live: Some((
                started,
                Arc::new(move |kind, text, _, _, timing| {
                    let (at, speaker) = timing.unwrap();
                    notes
                        .send(format!(
                            "{kind}/{at}/{}/{}",
                            speaker.unwrap(),
                            text.unwrap()
                        ))
                        .unwrap();
                }),
            )),
        };
        let pending = Arc::new(AtomicU64::new(3200));
        let audio =
            AudioJournal::empty(JournalStorage::Memory(Default::default(), pending.clone()));
        send.send(RealtimeCommand::Append(
            vec![7; 3200],
            started + Duration::from_millis(2100),
        ))
        .await
        .unwrap();
        let actor = run_with_audio(
            Default::default(),
            RealtimeDialect::Deepgram,
            ("test".into(), client),
            commands,
            &events,
            "phone",
            audio,
        );
        let service = async {
            assert_eq!(
                peer.next().await.unwrap().unwrap(),
                Message::Binary(vec![7; 3200].into())
            );
            let flush = peer.next().await.unwrap().unwrap().into_text().unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&flush).unwrap()["type"],
                "Finalize"
            );
            let caption = json!({"type":"Results","start":0,"duration":0.1,"is_final":true,
                "channel":{"alternatives":[{"transcript":"Hi","words":[{"start":0.01,"word":"Hi","speaker":0}]}]}});
            peer.send(Message::Text(caption.to_string().into()))
                .await
                .unwrap();
            assert_eq!(observed.recv().await.unwrap(), "final/2010/1·1/Hi");
            let (finish, reply) = oneshot::channel();
            send.send(RealtimeCommand::Finish(finish, None))
                .await
                .unwrap();
            reply.await.unwrap().unwrap();
        };
        let (outcome, ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(actor, service)
        })
        .await
        .unwrap();
        outcome.unwrap();
        assert_eq!(pending.load(Ordering::Relaxed), 0);
    }

    pub(super) async fn exercise_socket<F: std::future::Future<Output = ()>>(
        dialect: RealtimeDialect,
        size: usize,
        ends: [u64; 2],
        service: impl FnOnce(WebSocketStream<tokio::net::TcpStream>) -> F,
    ) -> (String, Vec<String>) {
        let (client, peer) = loopback().await;
        let (send, commands) = mpsc::channel(3);
        let (finish, result) = oneshot::channel();
        let started = std::time::Instant::now();
        // A 2 s microphone setup and 5 s mute are absent from the provider clock.
        for end_ms in ends {
            send.send(RealtimeCommand::Append(
                vec![7; size],
                started + Duration::from_millis(end_ms),
            ))
            .await
            .unwrap();
        }
        send.send(RealtimeCommand::Finish(finish, None))
            .await
            .unwrap();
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
        // Supply the connected loopback socket directly. Production endpoint
        // validation stays strict, and a failed fixture cannot contact a real account.
        let mut config = crate::app_settings::SpeechToTextConfig::default();
        if dialect == RealtimeDialect::Mistral {
            config.api_style = "mistral_realtime_asr".into();
            config.model = "voxtral-mini-transcribe-realtime-3-0".into();
        }
        let actor = run(
            config,
            dialect,
            "test".into(),
            client,
            commands,
            &events,
            "meeting",
        );
        let (outcome, ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(actor, service(peer))
        })
        .await
        .unwrap();
        outcome.unwrap();
        drop(events);
        let received: Vec<_> = std::iter::from_fn(|| observed.try_recv().ok()).collect();

        (result.await.unwrap().unwrap(), received)
    }

    #[tokio::test]
    async fn tencent_meeting_sends_binary_pcm_and_waits_for_last_speaker_after_end() {
        use serde_json::json;
        let (text, received) = exercise_socket(
            RealtimeDialect::Tencent,
            6400,
            [2200, 7400],
            |mut peer| async move {
                let frame = |value: Value| Message::Text(value.to_string().into());
                let pcm = Message::Binary(vec![7; 6400].into());
                assert_eq!(peer.next().await.unwrap().unwrap(), pcm);
                let caption =
                    |item: Value| frame(json!({"code":0,"sentences":{"sentence_list":[item]}}));
                peer.send(caption(json!({
                "sentence_type":0,"sentence_id":0,"sentence":"你","speaker_id":-1,"start_time":10
            }))).await.unwrap();
                let first = caption(json!({
                    "sentence_type":1,"sentence_id":0,"sentence":"你好",
                    "speaker_id":0,"start_time":10,"end_time":200
                }));
                peer.send(first.clone()).await.unwrap();
                peer.send(first).await.unwrap();
                assert_eq!(peer.next().await.unwrap().unwrap(), pcm);
                assert_eq!(
                    peer.next().await.unwrap().unwrap(),
                    frame(json!({"type":"end"}))
                );
                peer.send(caption(json!({
                    "sentence_type":1,"sentence_id":1,"sentence":"收到",
                    "speaker_id":1,"start_time":210,"end_time":390
                })))
                .await
                .unwrap();
                peer.send(frame(json!({"code":0,"final":1}))).await.unwrap();
            },
        )
        .await;
        assert_eq!(text, "你好 收到");
        assert_eq!(
            received,
            [
                "interim/audio-0/2010/?/你",
                "final/audio-0/2010/1·1/你好",
                "final/audio-6400/7210/1·2/收到",
            ]
        );
    }

    #[test]
    fn qwen_30_sentences_keep_streaming_after_the_first_final() {
        let mut transcript = RealtimeTranscript::default();
        for (begin_time, text, final_result) in [
            (170, "第一句", false),
            (170, "第一句。", true),
            (1400, "第二句正在", false),
            (1400, "第二句正在继续。", true),
        ] {
            // Qwen Audio 3.0 identifies sentences by begin_time; sentence_id
            // is present in newer task dialects but is not universal.
            let event = serde_json::json!({
                "header": {"event": "result-generated"},
                "payload": {"output": {"sentence": {
                    "begin_time": begin_time, "text": text,
                    "sentence_end": final_result
                }}}
            });
            match parse_server_event(RealtimeDialect::DashScopeTask, &event) {
                ParsedRealtimeServerEvent::Interim {
                    utterance_id, text, ..
                } => transcript.update(utterance_id.as_deref(), &text, false, false),
                ParsedRealtimeServerEvent::Final { utterance_id, text } => {
                    transcript.update(utterance_id.as_deref(), &text, false, true)
                }
                other => panic!("unexpected sentence event: {other:?}"),
            };
            if begin_time == 1400 {
                assert_eq!(transcript.snapshot(), format!("第一句。 {text}"));
            }
        }
        assert_eq!(transcript.finish().unwrap(), "第一句。 第二句正在继续。");
    }

    #[test]
    fn websocket_query_credentials_are_redacted_from_provider_diagnostics() {
        let config = crate::app_settings::SpeechToTextConfig {
            api_key: "secret +value".into(),
            base_url: Some("https://generativelanguage.googleapis.com".into()),
            ..Default::default()
        };
        let url = gemini_endpoint(&config).unwrap();
        let error = provider_diagnostic(&config, format!("{url} {}", config.api_key));
        assert!(!error.contains("secret"));
        assert!(error.contains("[redacted]"));
    }
    #[tokio::test]
    async fn dashscope_replays_new_ids_without_duplicating_live_sentences_or_dictation() {
        use serde_json::json;
        for (dialect, live) in [
            (RealtimeDialect::DashScope, true),
            (RealtimeDialect::DashScopeTask, true),
            (RealtimeDialect::DashScope, false),
            (RealtimeDialect::DashScopeTask, false),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let task = dialect == RealtimeDialect::DashScopeTask;
            let config = crate::app_settings::SpeechToTextConfig {
                api_key: "fixture".into(),
                base_url: Some(format!("http://{}", listener.local_addr().unwrap())),
                model: if task {
                    crate::dashscope_speech::QWEN_AUDIO_4_ASR
                } else {
                    "fixture"
                }
                .into(),
                language: Some("zh-CN en_US".into()),
                ..Default::default()
            };
            let (send, commands) = mpsc::channel(2);
            let (notify, mut received) = mpsc::unbounded_channel();
            let dictation = notify.clone();
            let callback: LiveTranscriptCallback = Arc::new(move |kind, text, _, id, timing| {
                if let (Some(text), Some(id)) = (text, id) {
                    if task {
                        let label = timing.and_then(|(_, speaker)| speaker);
                        match (kind, text) {
                            ("final", "A.") => assert_eq!(label, Some("1·7")),
                            ("final", "B.") => assert_eq!(label, Some("2·7")),
                            _ => assert!(label.is_none()),
                        }
                    }
                    notify.send(format!("{kind}/{id}/{text}")).unwrap();
                }
            });
            let events = RealtimeEventSink {
                frontend: Arc::new(move |event| {
                    assert!(!live, "Live leaked into dictation");
                    if event.kind == "final" || matches!(event.text, Some("A. B" | "A. B.")) {
                        dictation
                            .send(format!("{}/{}", event.kind, event.text.unwrap()))
                            .unwrap();
                    }
                }),
                live: live.then_some((std::time::Instant::now(), callback)),
            };
            let actor = async {
                let socket = connect(&config, dialect, "fixture", live).await.unwrap();
                run(
                    config,
                    dialect,
                    "fixture".into(),
                    socket,
                    commands,
                    &events,
                    "meeting",
                )
                .await
            };
            let service = async {
                let frame = |value: Value| Message::Text(value.to_string().into());
                send.send(RealtimeCommand::append(vec![7; 3200]))
                    .await
                    .unwrap();
                for epoch in 0..2 {
                    let mut peer =
                        tokio_tungstenite::accept_async(listener.accept().await.unwrap().0)
                            .await
                            .unwrap();
                    let setup: Value = serde_json::from_str(
                        &peer.next().await.unwrap().unwrap().into_text().unwrap(),
                    )
                    .unwrap();
                    let header =
                        |event: &str| json!({"event":event,"task_id":setup["header"]["task_id"]});
                    if task {
                        let parameters = &setup["payload"]["parameters"];
                        assert_eq!(setup["payload"]["model"], "qwen-audio-4-asr-streaming");
                        assert_eq!(parameters["intermediate_result_enabled"], true);
                        assert_eq!(parameters["language_hints"], json!(["zh", "en"]));
                        assert!(parameters.get("speaker_diarization_enabled").is_none());
                        assert!(parameters.get("disfluency_removal_enabled").is_none());
                    }
                    peer.send(frame(if task {
                        json!({"header":header("task-started")})
                    } else {
                        json!({"type":"session.updated"})
                    }))
                    .await
                    .unwrap();
                    let audio = peer.next().await.unwrap().unwrap();
                    if task {
                        assert_eq!(audio, Message::Binary(vec![7; 3200].into()));
                    } else {
                        let event: Value =
                            serde_json::from_str(&audio.into_text().unwrap()).unwrap();
                        assert_eq!(event["audio"], BASE64.encode([7; 3200]));
                        // VAD's automatic commit must not block explicit session.finish.
                        peer.send(frame(json!({"type":"input_audio_buffer.committed","item_id":format!("{epoch}-0")}))).await.unwrap();
                    }
                    let sentence = |index: usize, text: &str, complete: bool| {
                        let id = format!("{epoch}-{index}");
                        frame(if task {
                            json!({"header":header("result-generated"),"payload":{"output":{
                                "sentence":{"sentence_id":id,"text":text,"sentence_end":complete,"speaker_id":"7"},
                                "text":"alternative formatting","stash":{"text":"unconfirmed"}
                            }}})
                        } else if complete {
                            json!({"type":"conversation.item.input_audio_transcription.completed","item_id":id,"transcript":text})
                        } else {
                            json!({"type":"conversation.item.input_audio_transcription.text","item_id":id,"text":text})
                        })
                    };
                    for event in [
                        sentence(0, "A", false),
                        sentence(0, "A.", true),
                        sentence(0, "A.", true),
                        sentence(0, "late", false),
                        sentence(1, "B", false),
                    ] {
                        peer.send(event).await.unwrap();
                    }
                    // Only 100 ms of PCM. No further microphone input or finish yet.
                    if !live {
                        assert_eq!(received.recv().await.unwrap(), "interim/A. B");
                    } else if epoch == 0 {
                        for expected in [
                            "interim/audio-0-0/A",
                            "final/audio-0-0/A.",
                            "interim/audio-0-1/B",
                        ] {
                            assert_eq!(received.recv().await.unwrap(), expected);
                        }
                    }
                    if epoch == 0 {
                        peer.close(None).await.unwrap();
                        continue;
                    }
                    peer.send(sentence(1, "B.", true)).await.unwrap();
                    assert_eq!(
                        received.recv().await.unwrap(),
                        if live {
                            "final/audio-0-1/B."
                        } else {
                            "interim/A. B."
                        }
                    );
                    let (finish, result) = oneshot::channel();
                    send.send(RealtimeCommand::Finish(finish, None))
                        .await
                        .unwrap();
                    let end: Value = serde_json::from_str(
                        &peer.next().await.unwrap().unwrap().into_text().unwrap(),
                    )
                    .unwrap();
                    if task {
                        assert_eq!(end["header"]["action"], "finish-task");
                    } else {
                        assert_eq!(end["type"], "session.finish");
                    }
                    peer.send(frame(if task {
                        json!({"header":header("task-finished")})
                    } else {
                        json!({"type":"session.finished"})
                    }))
                    .await
                    .unwrap();
                    assert_eq!(result.await.unwrap().unwrap(), "A. B.");
                    if !live {
                        assert_eq!(received.recv().await.unwrap(), "final/A. B.");
                    }
                    assert!(received.try_recv().is_err());
                }
            };
            let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async {
                tokio::join!(actor, service)
            })
            .await
            .unwrap();
            result.unwrap();
        }
    }

    #[tokio::test]
    async fn audio_checkpoint_replays_only_unconfirmed_pcm_after_reconnect() {
        let mut journal = AudioJournal::new().unwrap();
        journal.append(&[1, 0, 2, 0, 3, 0]).await.unwrap();
        journal.sent = 4;
        journal.confirm(4).await.unwrap();
        journal.append(&[4, 0]).await.unwrap();
        journal.sent = journal.confirmed;
        assert_eq!(journal.next(1024).await.unwrap(), [3, 0, 4, 0]);
        journal.sent = 8;
        journal.confirm(8).await.unwrap();
        journal.append(&[5, 0]).await.unwrap();
        assert_eq!(journal.next(1024).await.unwrap(), [5, 0]);
    }
    #[test]
    fn provider_session_rotation_is_not_a_recording_duration_limit() {
        assert!(should_rotate(
            RealtimeDialect::OpenAi,
            Duration::from_secs(60 * 60)
        ));
        assert!(!should_rotate(
            RealtimeDialect::DashScope,
            Duration::from_secs(24 * 60 * 60)
        ));
        assert!(!should_rotate(
            RealtimeDialect::DashScopeTask,
            Duration::from_secs(24 * 60 * 60)
        ));
        let mut vad = UtteranceBoundary::default();
        let speech: Vec<u8> = (0..2_400).flat_map(|_| 1000_i16.to_le_bytes()).collect();
        assert!(!vad.append(&speech, 24_000));
        assert!(!vad.append(&vec![0; 24_000 / 5], 24_000));
        assert!(vad.append(&vec![0; 24_000], 24_000));
    }
}
