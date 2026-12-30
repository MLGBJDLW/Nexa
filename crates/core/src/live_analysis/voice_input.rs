//! Input-only voice transport for the desktop controller. A microphone edge
//! begins a candidate utterance, not a cancellation. Only a matching
//! completed transcript can enter the separate, configured visual agent.
use super::{
    fast_control::Floor,
    fast_speech::{self, Evidence, Intent},
    native,
    protocol::{self, Decoder, NativeEvent},
    socket::Socket,
    Input, LiveMode, LiveOptions, LivePhase, LiveSessionManager, LiveToolBridge, NativeLiveConfig,
    NativeLiveProtocol, Session, MAX_ENTRY_CHARS,
};
use serde_json::json;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

/// Check a headerless mono PCM16 recording before sending it for transcription.
/// Accept the same two sample rates used by the live capture paths.
pub fn contains_speech(pcm: &[u8], sample_rate: u32) -> bool {
    if !matches!(sample_rate, 16_000 | 24_000) || !pcm.len().is_multiple_of(2) {
        return false;
    }
    let mut detector = super::speech_gate::Detector::default();
    pcm.as_chunks::<2>()
        .0
        .iter()
        .any(|bytes| detector.push(i16::from_le_bytes(*bytes), sample_rate, false) == Some(true))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Acoustic candidate only. No speech content has been established.
    Begin {
        turn: u64,
    },
    Partial {
        turn: u64,
        text: String,
    },
    Final {
        turn: u64,
        text: String,
        read_only: bool,
    },
    Stop {
        turn: u64,
    },
    BackgroundSound {
        turn: u64,
    },
    Discarded {
        turn: u64,
    },
}

/// No interim transcript, tool arguments, app names, frames or permission
/// tokens are exposed by a preview. It has no conversion to a final event.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum Preview {
    Calculation(String),
    Application,
    Pointing,
    Selection,
    Search,
    Edit,
    Cleared,
}

pub fn preview(text: &str) -> Preview {
    if text.is_empty() || text.len() > 440 || text.contains(['\r', '\n']) {
        return Preview::Cleared;
    }
    let s = text.trim().to_lowercase();
    if fast_speech::evidence(&s, false) != Evidence::Words
        || !matches!(fast_speech::classify(&s), Intent::Other)
        || [
            "等等", "不对", "取消", "先别", "先停", "算了", "改成", "改为", "其实", "算错", "刪除",
            "删除", "付款", "发送", "wait", "don't", "cancel", "instead", "delete", "send ",
            "pay ",
        ]
        .iter()
        .any(|w| s.contains(w))
    {
        return Preview::Cleared;
    }
    if let Some(n) = calculation(&s) {
        return Preview::Calculation(n);
    }
    if !fast_speech::actionable(&s) && !fast_speech::question(&s) {
        return Preview::Cleared;
    }
    if crate::nexa_mode::desktop_intent(&s) == crate::nexa_mode::DesktopIntent::Guide {
        return Preview::Pointing;
    }
    if s.starts_with("打开") || s.starts_with("打開") || s.starts_with("open ") {
        return Preview::Application;
    }
    if [
        "填进", "填入", "输入", "輸入", "写入", "写上", "type ", "fill ",
    ]
    .iter()
    .any(|w| s.contains(w))
    {
        return Preview::Edit;
    }
    if ["检索", "搜索", "搜一下", "search "]
        .iter()
        .any(|w| s.contains(w))
    {
        return Preview::Search;
    }
    if ["选择", "选中", "点击", "點擊", "click ", "select "]
        .iter()
        .any(|w| s.contains(w))
    {
        return Preview::Selection;
    }
    Preview::Cleared
}

fn calculation(text: &str) -> Option<String> {
    crate::nexa_mode::quick_reply(text).filter(|v| {
        v.len() <= 16
            && v.bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'/' | b'.'))
            && text.contains([
                '+', '*', '/', '÷', '×', '＋', '加', '减', '減', '乘', '除', '-',
            ])
    })
}

/// Some(true) restricts this request to answers or visual guidance. Do
/// not infer that restriction from an ASR question mark or filler words.
pub fn route_final(text: &str, selection_context: bool) -> Option<bool> {
    if !matches!(fast_speech::classify(text), Intent::Other) || fast_speech::confirmation(text) {
        return None;
    }
    if crate::nexa_mode::answer_only(text)
        || crate::nexa_mode::guidance_only(text)
        || crate::nexa_mode::observation_only(text)
    {
        return Some(true);
    }
    if fast_speech::selector(text) {
        return selection_context.then_some(false);
    }
    if fast_speech::actionable(text) {
        Some(false)
    } else {
        fast_speech::question(text).then_some(true)
    }
}

/// Preload the optional local decoder only. Never opens a recording
/// device, publishes the screen, or contacts a model provider.
#[cfg(windows)]
pub async fn prepare_local_decoder(protocol: NativeLiveProtocol) {
    fast_speech::warm(protocol.sample_rate()).await;
}

pub fn options(bridge: Arc<dyn LiveToolBridge>) -> LiveOptions {
    LiveOptions {
        input_only: true,
        voice_conversation: true,
        tool_bridge: Some(bridge),
        ..Default::default()
    }
}

/// Only transports with correlated audio commit and final ASR item IDs.
pub fn supported(protocol: NativeLiveProtocol, model: &str) -> bool {
    if protocol == NativeLiveProtocol::OpenRouterRealtime {
        return super::openrouter::correlated(model) && protocol.supports_frame_input(model);
    }
    matches!(
        protocol,
        NativeLiveProtocol::OpenAiRealtime | NativeLiveProtocol::QwenRealtime
    ) && !protocol.is_translation(model)
        && !protocol.is_voice_only(model)
}

pub(super) fn capture(
    options: &LiveOptions,
    mode: LiveMode,
    model: &str,
) -> Result<Option<Capture>, String> {
    if !options.input_only {
        return Ok(None);
    }
    let protocol = match mode {
        LiveMode::OpenAiRealtime => NativeLiveProtocol::OpenAiRealtime,
        LiveMode::OpenRouterRealtime => NativeLiveProtocol::OpenRouterRealtime,
        LiveMode::QwenRealtime => NativeLiveProtocol::QwenRealtime,
        _ => return Err("This connection cannot provide correlated voice input".into()),
    };
    if !supported(protocol, model)
        || options.chat_tools
        || !options.voice_conversation
        || !options.history.is_empty()
        || options.conversation_id.is_some()
        || options.archive_db.is_some()
        || options.meeting.is_some()
        || !options.purpose.is_empty()
    {
        return Err("Voice input requires an isolated microphone session".into());
    }
    let bridge = options
        .tool_bridge
        .as_ref()
        .ok_or("No voice input recipient")?;
    Ok(Some(Capture {
        gate: Mutex::new(Gate {
            local: Some(fast_speech::Listener::new(protocol.sample_rate())),
            ..Default::default()
        }),
        bridge: Arc::downgrade(bridge),
    }))
}

// A retained terminal snapshot must not keep the desktop host alive.
pub(super) struct Capture {
    gate: Mutex<Gate>,
    bridge: Weak<dyn LiveToolBridge>,
}

#[derive(Default)]
struct Gate {
    floor: Floor,
    turn: u64,
    retired: u64,
    last_request: Option<Instant>,
    local: Option<fast_speech::Listener>,
    hint: Option<Preview>,
    sealed: Option<Instant>,
    shadow: Option<(blake3::Hash, u64)>,
    // Once there were words (or an unreliable speech marker), a later
    // noise caption cannot silently undo the user's possible correction.
    heard_words: bool,
    correction_signalled: bool,
}

struct Comparison {
    matched: bool,
    local_ms: u64,
    remote_ms: u64,
}

impl Gate {
    fn local_evidence(&mut self, text: &str, complete: bool, bridge: &Weak<dyn LiveToolBridge>) {
        if self.turn <= self.retired {
            return;
        }
        let evidence = fast_speech::evidence(text, complete);
        self.heard_words |= matches!(evidence, Evidence::Words | Evidence::Unclear);
        if !self.correction_signalled
            && evidence == Evidence::Words
            && fast_speech::local_correction(text)
        {
            self.correction_signalled = true;
            if let Some(host) = bridge.upgrade() {
                host.voice_speech_confirmed(self.turn);
            }
        }
    }
    // Only final results from the same already-authorized audio are compared.
    // A digest lives in memory until the remote final or retirement. Neither
    // digest nor transcript is exported or used to decide an action.
    fn record_local(&mut self, text: &str) {
        if let Some(at) = self.sealed {
            self.shadow = Some((
                blake3::hash(text.trim().as_bytes()),
                at.elapsed().as_millis() as u64,
            ));
        }
    }

    fn compare(&mut self, turn: u64, remote: &str) -> Option<Comparison> {
        if turn != self.turn {
            return None;
        }
        let (local, local_ms) = self.shadow.take()?;
        let remote = remote.trim();
        let remote_ms = self.sealed?.elapsed().as_millis() as u64;
        (!remote.is_empty()).then(|| Comparison {
            matched: local == blake3::hash(remote.as_bytes()),
            local_ms,
            remote_ms,
        })
    }
}

pub(super) struct Chunk {
    captured: Instant,
    turn: u64,
    pcm: Vec<u8>,
    begin: bool,
    end: bool,
}

impl Capture {
    pub(super) fn close(&self) {
        // Completed snapshots outlive sockets. Do not keep a local recognizer
        // process or the previous syllable alive with their metadata.
        let local = {
            let mut gate = self.gate.lock().unwrap_or_else(|e| e.into_inner());
            gate.floor.clear_audio();
            gate.hint = None;
            gate.retired = gate.turn;
            gate.shadow = None;
            gate.sealed = None;
            gate.local.take()
        };
        drop(local);
    }
    fn local_update(&self, g: &mut Gate, input: Option<(&[u8], bool)>) -> bool {
        let Some(local) = g.local.as_mut() else {
            return false;
        };
        let stopped = if let Some((pcm, begin)) = input {
            if begin {
                local.reset();
            }
            local.feed(pcm, begin)
        } else {
            local.poll()
        };
        if stopped {
            g.retired = g.turn;
            g.hint = None;
            g.last_request = None;
            g.shadow = None;
            g.sealed = None;
            if let Some(host) = self.bridge.upgrade() {
                host.voice_input(Event::Stop { turn: g.turn });
            }
            return true;
        }
        let complete = local.take_final();
        if let Some(text) = local.take_preview() {
            g.local_evidence(&text, false, &self.bridge);
            let next = preview(&text);
            if g.hint.as_ref() != Some(&next) && (next != Preview::Cleared || g.hint.is_some()) {
                if let Some(host) = self.bridge.upgrade() {
                    host.voice_preview(g.turn, &next);
                }
                g.hint = Some(next);
            }
        }
        complete.is_some_and(|text| {
            g.local_evidence(&text, true, &self.bridge);
            g.record_local(&text);
            self.local_answer(g, &text)
        })
    }

    fn local_answer(&self, g: &mut Gate, text: &str) -> bool {
        // No local transcript may create an action offer, initiate a model
        // request or supply a correction. Race the remote recognizer only
        // for a complete, deterministic request in this exact turn. The
        // host receives a generated answer, never the recognized words.
        if g.turn <= g.retired
            || g.correction_signalled
            || !matches!(fast_speech::classify(text), Intent::Other)
        {
            return false;
        }
        let Some(answer) = crate::nexa_mode::quick_reply(text) else {
            return false;
        };
        if !self
            .bridge
            .upgrade()
            .is_some_and(|host| host.voice_local_answer(g.turn, &answer))
        {
            return false;
        }
        g.retired = g.turn;
        g.hint = None;
        g.last_request = None;
        true
    }

    // Run on capture, not the websocket task. Even a stalled write cannot
    // postpone the user's interruption. Gate serializes the event order.
    pub(super) fn audio(&self, pcm: Vec<u8>, rate: u32) -> Option<Chunk> {
        let mut g = self.gate.lock().unwrap();
        let edge = g.floor.audio(&pcm, rate, true, true);
        let begin = edge.begin;
        let pcm = g.floor.speech_pcm(pcm, rate, &edge);
        let end = g.floor.take_commit();
        if begin {
            g.turn += 1;
            g.heard_words = false;
            g.correction_signalled = false;
            g.hint = None;
            g.sealed = None;
            g.shadow = None;
            self.bridge
                .upgrade()?
                .voice_input(Event::Begin { turn: g.turn });
        }
        if end && g.turn > g.retired {
            g.sealed = Some(Instant::now());
            self.bridge.upgrade()?.voice_committed(g.turn);
        }
        let Some(pcm) = pcm else {
            // A cold local decoder may emit its last hypothesis while the
            // final transcript is still in flight. Never send silent packets.
            if g.turn > g.retired {
                self.local_update(&mut g, None);
            }
            return None;
        };
        if g.turn <= g.retired {
            return None;
        }
        let captured = Instant::now();
        // Feed the local helper while the network connection is warming up.
        // It only receives the same authorized, already gated PCM. No second
        // microphone, screenshot, action offer, or extra provider call.
        if self.local_update(&mut g, Some((&pcm, begin))) {
            return None;
        }
        if end {
            if let Some(local) = &mut g.local {
                local.finish();
            }
        }
        Some(Chunk {
            captured,
            turn: g.turn,
            pcm,
            begin,
            end,
        })
    }

    fn current(&self, turn: u64) -> bool {
        let g = self.gate.lock().unwrap();
        g.turn == turn && turn > g.retired
    }

    fn notify(&self, turn: u64, words: &str, complete: bool) {
        let mut g = self.gate.lock().unwrap();
        if g.turn != turn || turn <= g.retired {
            return;
        }
        let Some(host) = self.bridge.upgrade() else {
            return;
        };
        let text = words.trim();
        let evidence = fast_speech::evidence(text, complete);
        if !complete && evidence != Evidence::Stop {
            if matches!(evidence, Evidence::Words | Evidence::Unclear) {
                g.heard_words = true;
            }
            if evidence == Evidence::Words {
                host.voice_input(Event::Partial {
                    turn,
                    text: text.into(),
                });
            }
            return;
        }
        g.retired = turn;
        g.hint = None;
        g.shadow = None;
        g.sealed = None;
        // A caption is neither a new request nor a reason to lose the
        // previous selection context. Silence and failed ASR stay separate.
        if evidence == Evidence::Ambient && !g.heard_words {
            host.voice_input(Event::BackgroundSound { turn });
            return;
        }
        let selectable = g
            .last_request
            .take()
            .is_some_and(|t| t.elapsed() < Duration::from_secs(45))
            && fast_speech::selector(text)
            && !fast_speech::confirmation(text);
        let event = if evidence == Evidence::Stop {
            Event::Stop { turn }
        } else if evidence != Evidence::Words {
            Event::Discarded { turn }
        } else if let Some(read_only) = route_final(text, selectable) {
            if !read_only {
                g.last_request = Some(Instant::now());
            }
            Event::Final {
                turn,
                text: text.into(),
                read_only,
            }
        } else {
            Event::Discarded { turn }
        };
        host.voice_input(event)
    }
}

impl LiveSessionManager {
    /// Bind a native recorder only to a live input-only control session.
    /// Ordinary calls, meetings and screen sharing have their own audio owners.
    pub fn voice_input_sample_rate(&self, owner: &str, id: &str) -> Result<u32, String> {
        let session = self.session(owner, id)?;
        let state = session.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        if session.microphone.is_none()
            || session.cancel.is_cancelled()
            || state.phase.is_terminal()
            || state.phase == LivePhase::Stopping
        {
            return Err("Voice input session unavailable".into());
        }
        Ok(state.sample_rate)
    }

    /// A typed correction or Stop revokes the current syllable, queued PCM,
    /// in-flight ASR and its tail, but does not close the microphone.
    pub fn interrupt_voice_input(&self, owner: &str, id: &str) -> Result<u64, String> {
        let session = self.session(owner, id)?;
        let capture = session
            .microphone
            .as_ref()
            .ok_or("Not a voice input session")?;
        let mut g = capture.gate.lock().unwrap();
        g.retired = g.turn;
        g.last_request = None;
        g.hint = None;
        g.shadow = None;
        g.sealed = None;
        // Muting mid-word must close the utterance as well as discarding
        // its audio. The next syllable starts a new turn immediately.
        g.floor = Floor::default();
        Ok(g.retired)
    }
}

struct Commit {
    turn: u64,
    at: Instant,
    id: Option<String>,
    text: String,
}

// FIFO binds manual commits to the provider's item IDs. Keep a retired
// commit in the queue until acknowledged, so late ASR cannot be reassigned.
#[derive(Default)]
struct Transcripts {
    ack_ms: Option<u64>,
    final_ms: Option<u64>,
    comparison: Option<Comparison>,
    waiting: VecDeque<Commit>,
    early: VecDeque<NativeEvent>,
    recent: VecDeque<String>,
}
impl Transcripts {
    fn commit(&mut self, turn: u64) -> Result<(), String> {
        // A new microphone edge has already revoked older turns. Once an
        // item ID is known, recent[] rejects its late final/duplicate ACK.
        // Keep all unacknowledged slots in order for the FIFO binding.
        self.waiting
            .retain(|item| item.id.is_none() || item.turn >= turn);
        if self.waiting.len() >= 8 {
            return Err("Voice transcription fell behind".into());
        }
        self.waiting.push_back(Commit {
            turn,
            at: Instant::now(),
            id: None,
            text: String::new(),
        });
        Ok(())
    }
    fn accept(
        &mut self,
        event: NativeEvent,
        packet: &serde_json::Value,
        cap: &Capture,
    ) -> Result<(), String> {
        match event {
            NativeEvent::AudioCommitted => {
                let id = packet["item_id"]
                    .as_str()
                    .filter(|id| !id.is_empty() && id.len() <= 256)
                    .ok_or("Missing voice commit ID")?;
                let id = format!("input:{id}");
                if self.recent.contains(&id) {
                    return Ok(());
                }
                let Some(commit) = self.waiting.iter_mut().find(|c| c.id.is_none()) else {
                    return Ok(());
                };
                if cap.current(commit.turn) {
                    self.ack_ms = Some(commit.at.elapsed().as_millis() as u64);
                }
                commit.id = Some(id.clone());
                if self.recent.len() >= 64 {
                    self.recent.pop_front();
                }
                self.recent.push_back(id);
                for e in std::mem::take(&mut self.early) {
                    self.transcript(e, cap)?;
                }
            }
            NativeEvent::Entry { role: "user", .. } => self.transcript(event, cap)?,
            _ => {}
        }
        Ok(())
    }
    fn transcript(&mut self, event: NativeEvent, cap: &Capture) -> Result<(), String> {
        let NativeEvent::Entry {
            ref id,
            ref text,
            append,
            complete,
            ..
        } = event
        else {
            return Ok(());
        };
        if id.len() > 262 || text.chars().count() > MAX_ENTRY_CHARS {
            return Err("Voice input exceeds limit".into());
        }
        let Some(index) = self.waiting.iter().position(|c| c.id.as_ref() == Some(id)) else {
            if !self.recent.contains(id)
                && self.waiting.iter().any(|c| c.id.is_none())
                && self.early.len() < 32
            {
                self.early.push_back(event);
            }
            return Ok(());
        };
        let item = &mut self.waiting[index];
        if complete {
            self.comparison = cap.gate.lock().unwrap().compare(item.turn, text);
            // Never promote a fragment when the final transcript is empty.
            if cap.current(item.turn) && !text.trim().is_empty() {
                self.final_ms = Some(item.at.elapsed().as_millis() as u64);
            }
            cap.notify(item.turn, text, true);
            self.waiting.remove(index);
        } else if cap.current(item.turn) {
            if !append {
                item.text.clear();
            }
            item.text.push_str(text);
            if item.text.chars().count() > MAX_ENTRY_CHARS {
                return Err("Voice input exceeds limit".into());
            }
            cap.notify(item.turn, &item.text, false);
        }
        Ok(())
    }
}

pub(super) fn configure_recognizer(
    protocol: NativeLiveProtocol,
    setup: &mut serde_json::Value,
    model: &str,
) {
    // WebSocket clients cannot substitute another ASR service for the
    // transcriber in an Omni session. Keep the model from its protocol profile.
    if protocol == NativeLiveProtocol::OpenAiRealtime && !model.trim().is_empty() {
        setup["session"]["audio"]["input"]["transcription"]["model"] = json!(model.trim());
    }
}

pub(super) async fn run(
    session: &Session,
    cap: &Capture,
    config: &NativeLiveConfig,
    options: LiveOptions,
    mut socket: Socket,
    mut input: mpsc::Receiver<Input>,
) -> Result<(), String> {
    let host = options.tool_bridge.ok_or("Missing voice input bridge")?;
    let mut setup = config.setup("", false, false);
    if let Some(model) = host.input_recognizer() {
        configure_recognizer(config.protocol, &mut setup, model);
    }
    if matches!(
        config.protocol,
        NativeLiveProtocol::OpenAiRealtime | NativeLiveProtocol::OpenRouterRealtime
    ) {
        setup["session"]["audio"]["input"]["turn_detection"] = serde_json::Value::Null;
    }
    let mut decoder = Decoder::new(false);
    native::handshake(&mut socket, config, &mut decoder, setup).await?;
    let mut transcripts = Transcripts::default();
    let mut dirty = false;
    let mut watchdog = tokio::time::interval(Duration::from_secs(1));
    session.phase(LivePhase::Listening, None);
    loop {
        tokio::select! {
            _=session.cancel.cancelled()=>{
                if config.protocol == NativeLiveProtocol::OpenRouterRealtime {
                    let _ = tokio::time::timeout(Duration::from_secs(2), socket.close(None)).await;
                }
                return Ok(());
            },
            _=watchdog.tick()=>{
                if let Some(first)=transcripts.waiting.front().filter(|c|c.at.elapsed()>Duration::from_secs(15)){
                    // An unacknowledged commit cannot be dropped safely.
                    if first.id.is_none(){return Err("Voice input acknowledgement timed out".into())}
                    cap.notify(first.turn,"",true);
                    transcripts.waiting.pop_front();
                }
            }
            packet=native::receive(&mut socket,config)=>{
                let packet=packet?;
                let ty=packet["type"].as_str().unwrap_or_default();
                if ty=="conversation.item.input_audio_transcription.failed"{
                    // A failed item belongs to one utterance. In particular
                    // a late failure must not cancel a newer correction.
                    let id=packet["item_id"].as_str().filter(|s|!s.is_empty() && s.len()<=256)
                        .ok_or("Missing transcription item ID")?;
                    transcripts.transcript(NativeEvent::Entry{
                        id:format!("input:{id}"), role:"user", text:String::new(),
                        append:false,complete:true,
                    },cap)?;
                    continue;
                }
                if !matches!(ty,"input_audio_buffer.committed"|"conversation.item.input_audio_transcription.delta"|"conversation.item.input_audio_transcription.completed"|"error"){continue}
                for event in decoder.parse(config.protocol,&packet){
                    if session.cancel.is_cancelled(){return Ok(())}
                    if let NativeEvent::Error(e)=event{return Err(config.safe_error(&e))}
                    transcripts.accept(event,&packet,cap)?;
                }
                let ack=transcripts.ack_ms.take();
                let final_ms=transcripts.final_ms.take();
                let comparison=transcripts.comparison.take();
                if ack.is_some() || final_ms.is_some() || comparison.is_some() {
                    session.transport(|m|{
                        if ack.is_some(){m.last_commit_ack_ms=ack;}
                        if final_ms.is_some(){m.last_transcript_ms=final_ms;}
                        if let Some(pair)=comparison {
                            m.local_transcript_pairs=m.local_transcript_pairs.saturating_add(1);
                            m.local_transcript_matches=m.local_transcript_matches.saturating_add(u64::from(pair.matched));
                            m.last_paired_local_ms=Some(pair.local_ms);
                            m.last_paired_remote_ms=Some(pair.remote_ms);
                        }
                    });
                }
            }
            item=input.recv()=>{
                let Some(Input::Speech(chunk))=item else{return Err("Voice input channel closed".into())};
                if !cap.current(chunk.turn){continue}
                if chunk.captured.elapsed()>Duration::from_secs(10){
                    return Err("Microphone input expired before transcription".into())
                }
                if dirty && chunk.begin {
                    native::send(&mut socket,json!({"type":"input_audio_buffer.clear"})).await?;
                    dirty = false;
                    if !cap.current(chunk.turn) { continue; }
                }
                let queued = chunk.captured.elapsed().as_millis() as u64;
                native::send(&mut socket,protocol::audio(config.protocol,&chunk.pcm)).await?;
                dirty = true;
                // A correction can retire the utterance during socket backpressure.
                // Never commit those bytes or append the next caller to them.
                if chunk.end && cap.current(chunk.turn) {
                    transcripts.commit(chunk.turn)?;
                    native::send(&mut socket,json!({"type":"input_audio_buffer.commit"})).await?;
                    dirty = false;
                    session.transport(|m|m.last_audio_queue_ms=Some(queued));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::speech_gate::{pcm, voice};
    use super::*;
    use crate::live_analysis::{tests::fixture_live_socket, LiveRoute};
    use futures::{SinkExt, StreamExt};
    use serde_json::Value;
    use tokio_tungstenite::tungstenite::Message;
    struct Recipient(mpsc::UnboundedSender<Event>);
    #[async_trait::async_trait]
    impl LiveToolBridge for Recipient {
        fn definitions(&self) -> Vec<crate::llm::ToolDefinition> {
            panic!("No tools in microphone session")
        }
        async fn execute(&self, _: &str, _: &str, _: Value) -> Result<String, String> {
            panic!("Unexpected tool")
        }
        fn voice_input(&self, event: Event) {
            self.0.send(event).unwrap();
        }
    }

    #[test]
    fn voice_input_slow_finals_do_not_end_live_corrections_or_shift_the_ack_queue() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let opts = options(Arc::new(Recipient(tx)));
        let cap = capture(&opts, LiveMode::OpenAiRealtime, "fixture")
            .unwrap()
            .unwrap();
        let mut pending = Transcripts::default();
        for turn in 1..=32 {
            cap.gate.lock().unwrap().turn = turn;
            pending.commit(turn).unwrap();
            assert_eq!(pending.waiting.len(), 1);
            pending
                .accept(
                    NativeEvent::AudioCommitted,
                    &json!({"item_id":turn.to_string()}),
                    &cap,
                )
                .unwrap();
        }
        pending.commit(33).unwrap();
        pending.commit(34).unwrap();
        for id in ["32", "33", "34"] {
            pending
                .accept(NativeEvent::AudioCommitted, &json!({"item_id":id}), &cap)
                .unwrap();
        }
        assert_eq!(pending.waiting[0].id.as_deref(), Some("input:33"));
        assert_eq!(pending.waiting[1].id.as_deref(), Some("input:34"));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn voice_input_shadow_scores_only_correlated_final_words_without_handling_commands() {
        let mut g = Gate {
            turn: 2,
            ..Gate::default()
        };
        g.record_local("打开 Chrome");
        assert!(g.shadow.is_none());
        g.sealed = Some(Instant::now());
        for (local, remote, expected) in [
            ("打开 Chrome", "打开 Chrome", true),
            ("打开日历", "打开日历然后点击暂停", false),
            ("", "打开日历", false),
        ] {
            g.record_local(local);
            assert!(g.compare(1, remote).is_none());
            let pair = g.compare(2, remote).unwrap();
            assert_eq!(pair.matched, expected);
            assert!(pair.remote_ms >= pair.local_ms);
            assert!(g.compare(2, remote).is_none());
        }
        g.record_local("执行");
        assert!(g.compare(2, "").is_none());
        assert!(g.shadow.is_none());
        assert_eq!(g.retired, 0);
        assert!(g.last_request.is_none());
    }

    #[test]
    fn local_answer_seals_only_one_complete_request_and_never_forwards_words() {
        struct Display(mpsc::UnboundedSender<String>);
        #[async_trait::async_trait]
        impl LiveToolBridge for Display {
            fn definitions(&self) -> Vec<crate::llm::ToolDefinition> {
                vec![]
            }
            async fn execute(&self, _: &str, _: &str, _: Value) -> Result<String, String> {
                panic!("a local answer has no tools")
            }
            fn voice_local_answer(&self, turn: u64, answer: &str) -> bool {
                assert!((1..=4).contains(&turn));
                self.0.send(answer.to_owned()).unwrap();
                true
            }
            fn voice_input(&self, _: Event) {
                panic!("late remote transcript caused a second handoff")
            }
        }
        let (tx, mut rx) = mpsc::unbounded_channel();
        let opts = options(Arc::new(Display(tx)));
        let cap = capture(&opts, LiveMode::OpenAiRealtime, "fixture")
            .unwrap()
            .unwrap();
        {
            let mut gate = cap.gate.lock().unwrap();
            gate.turn = 1;
            for words in [
                "",
                "打开日历",
                "一加一然后点击",
                "三加四并发送",
                "把1+1填进去",
            ] {
                assert!(!cap.local_answer(&mut gate, words));
            }
            assert!(cap.local_answer(&mut gate, "一加一等于几"));
            assert!(!cap.local_answer(&mut gate, "一加二等于几"));
        }
        cap.notify(1, "打开日历", true);
        assert_eq!(rx.try_recv().unwrap(), "2");
        for (turn, text) in [
            (2, "1.5小时等于多少分钟"),
            (3, "今天星期几"),
            (4, "能听到我说话吗"),
        ] {
            let mut gate = cap.gate.lock().unwrap();
            gate.turn = turn;
            assert!(!cap.local_answer(&mut gate, &format!("{text}，然后发送")));
            assert!(cap.local_answer(&mut gate, text));
            assert_eq!(
                rx.try_recv().unwrap(),
                crate::nexa_mode::quick_reply(text).unwrap()
            );
            drop(gate);
            cap.notify(turn, "打开日历", true);
        }
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn fast_hints_are_ephemeral_and_never_carry_raw_words() {
        assert_eq!(preview("一加一"), Preview::Calculation("2".into()));
        assert_eq!(preview("三加四乘五"), Preview::Calculation("23".into()));
        assert_eq!(preview("打开计算器"), Preview::Application);
        assert_eq!(preview("在画布上选中五角星"), Preview::Selection);
        assert_eq!(preview("请用箭头指向这个按钮"), Preview::Pointing);
        for text in [
            "一加一，不对",
            "等一下",
            "先停一下",
            "取消",
            "一加一然后发送",
            "打开计算器，算了",
        ] {
            assert_eq!(preview(text), Preview::Cleared, "{text}");
        }
        let packet = serde_json::to_string(&preview("搜索 SIMULATED_PRIVATE_QUERY")).unwrap();
        assert!(!packet.to_lowercase().contains("private"));
        assert!(route_final("请用箭头指向这个按钮", false) == Some(true));
    }

    #[test]
    fn constraint_survives_both_transcript_orders_without_becoming_an_action() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let opts = options(Arc::new(Recipient(tx)));
        let cap = capture(&opts, LiveMode::OpenAiRealtime, "fixture")
            .unwrap()
            .unwrap();
        for (i, words) in [
            "修改右边的内容，先不要发送。",
            "先不要发送，修改右边的内容",
            "先不要发送。",
        ]
        .into_iter()
        .enumerate()
        {
            let turn = i as u64 + 1;
            cap.audio(voice(24_000, 80), 24000);
            assert_eq!(rx.try_recv().unwrap(), Event::Begin { turn });
            cap.audio(vec![0; 48 * 560], 24000);
            cap.notify(turn, words, true);
            let expected = if i == 2 {
                Event::Discarded { turn }
            } else {
                Event::Final {
                    turn,
                    text: words.into(),
                    read_only: false,
                }
            };
            assert_eq!(rx.try_recv().unwrap(), expected);
        }
    }

    #[test]
    fn fast_voice_polite_commands_and_corrections_do_not_become_plan_turns() {
        for words in [
            "能打开我们的taskbar吗?",
            "没有一个已经打开过的chrome,看有没有找到。",
            "能打開我們的 taskbar 嗎？",
            "沒有一個已經打開過的 Chrome，看有沒有找到。",
            "能不能切到上一个窗口？",
            "能改成周五吗？",
            "不是這個，換第二個。",
            "不用新开窗口，能不能切到 Chrome？",
            "请帮我打开通知中心，看一下有没有新消息。",
            "Can you open the taskbar?",
            "Could you switch to the previous app?",
        ] {
            let read_only = route_final(words, false).expect("recognized request");
            assert!(!read_only, "{words}");
            assert!(!crate::nexa_mode::restrict_gestures(words), "{words}");
        }
        for words in [
            "只看一下当前窗口",
            "不要操作，看看是否有通知",
            "請不要操作手機",
            "只回答，如何打开微信",
            "用箭头指向设置按钮，我自己点",
            "如果点击会怎么样？",
            "How do I click that?",
        ] {
            assert_eq!(route_final(words, false), Some(true), "{words}");
        }
        for words in [
            "我自己来",
            "我自己來",
            "停止",
            "Let me take over",
            "小王，点一下设置",
            "第二个",
        ] {
            assert_eq!(route_final(words, false), None, "{words}");
        }
    }

    #[test]
    fn fast_voice_question_mark_keeps_the_confirmed_transcript_and_input_scope() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let opts = options(Arc::new(Recipient(tx)));
        let cap = capture(&opts, LiveMode::OpenAiRealtime, "fixture")
            .unwrap()
            .unwrap();
        for (index, words) in [
            "能打开我们的taskbar吗?",
            "没有一个已经打开过的chrome,看有没有找到。",
        ]
        .into_iter()
        .enumerate()
        {
            let turn = index as u64 + 1;
            cap.audio(voice(24_000, 80), 24000);
            assert_eq!(rx.try_recv().unwrap(), Event::Begin { turn });
            cap.audio(vec![0; 48 * 560], 24000);
            cap.notify(turn, words, true);
            assert_eq!(
                rx.try_recv().unwrap(),
                Event::Final {
                    turn,
                    text: words.into(),
                    read_only: false
                }
            );
        }
    }

    #[test]
    fn fast_voice_questions_without_asr_punctuation_have_no_input_authority() {
        for words in ["一加一等於雞", "一加一等于机。"] {
            assert_eq!(route_final(words, false), Some(true));
            assert!(crate::nexa_mode::answer_only(words));
        }
        for speech in [
            "一加一等于几",
            "一加一等於幾",
            "1+1等于几。",
            "只回答，如何打开微信",
            "請問十二除以三是多少",
        ] {
            assert_eq!(route_final(speech, false), Some(true), "{speech}");
        }
        assert_eq!(route_final("打开计算器", false), Some(false));
    }

    #[test]
    fn voice_input_background_and_stop_do_not_grant_control() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let opts = options(Arc::new(Recipient(tx)));
        assert!(!supported(NativeLiveProtocol::GeminiLive, "gemini-live-1"));
        let cap = capture(&opts, LiveMode::OpenAiRealtime, "gpt-realtime-2.1-mini")
            .unwrap()
            .unwrap();
        for (i, text) in [
            "小王，点击发送",
            "第二个",
            "停止",
            "怎么查看天气？",
            "打开日历",
            "第二个",
            "好",
        ]
        .into_iter()
        .enumerate()
        {
            let n = i as u64 + 1;
            cap.audio(voice(24_000, 80), 24000);
            assert_eq!(rx.try_recv().unwrap(), Event::Begin { turn: n });
            cap.audio(vec![0; 48 * 560], 24000);
            cap.notify(n, text, true);
            let event = rx.try_recv().unwrap();
            match i {
                2 => assert_eq!(event, Event::Stop { turn: n }),
                3..=5 => assert_eq!(
                    event,
                    Event::Final {
                        turn: n,
                        text: text.to_string(),
                        read_only: i == 3
                    }
                ),
                _ => assert_eq!(event, Event::Discarded { turn: n }),
            }
        }
    }

    #[tokio::test]
    async fn voice_input_only_associates_exactly_one_final_to_the_active_utterance() {
        for protocol in [
            NativeLiveProtocol::OpenAiRealtime,
            NativeLiveProtocol::QwenRealtime,
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let (client, server) =
                tokio::join!(fixture_live_socket(format!("ws://{addr}")), async {
                    tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await
                });
            let (manager, (events, mut host)) =
                (LiveSessionManager::default(), mpsc::unbounded_channel());
            let sess = manager
                .start(
                    "mic",
                    LiveRoute::NativeSocket {
                        config: NativeLiveConfig {
                            protocol,
                            base_url: None,
                            model: protocol.default_model().to_owned(),
                            api_key: "fixture".into(),
                        },
                        socket: Box::new(client.unwrap()),
                    },
                    options(Arc::new(Recipient(events))),
                )
                .unwrap();
            let id = &sess.id;
            assert_eq!(
                manager.voice_input_sample_rate("mic", id).unwrap(),
                protocol.sample_rate()
            );
            assert!(manager.voice_input_sample_rate("other", id).is_err());
            let (mut tx, rx) = server.unwrap().split();
            let mut rx =
                rx.map(|m| serde_json::from_str::<Value>(m.unwrap().to_text().unwrap()).unwrap());
            let packet = |v: Value| Message::text(v.to_string());
            let commit =
                |key: &str| packet(json!({"type":"input_audio_buffer.committed","item_id":key}));
            let words = |key: &str, s: &str| {
                packet(
                    json!({"type":"conversation.item.input_audio_transcription.completed","item_id":key,"transcript":s}),
                )
            };
            let ms = protocol.sample_rate() as usize / 500;
            tokio::time::timeout(Duration::from_secs(6),async{
                tx.send(packet(json!({"type":"session.created"}))).await.unwrap();
                let setup=rx.next().await.unwrap();
                assert!(!setup.to_string().contains("computer_use"));
                assert!(!setup.to_string().contains("server_vad"));
                // The user can begin while connecting, and can revoke the
                // entire buffered phrase before the service is available.
                for _ in 0..15 {manager.audio("mic",id,voice(protocol.sample_rate(),40)).unwrap();}
                assert_eq!(host.try_recv().unwrap(),Event::Begin{turn:1});
                // Mute during speech, with no silence or end edge before
                // the interruption. The first word after resume must survive.
                assert_eq!(manager.interrupt_voice_input("mic",id).unwrap(),1);
                tx.send(packet(json!({"type":"session.updated"}))).await.unwrap();
                while manager.input_state("mic",id).unwrap().1!=LivePhase::Listening{tokio::time::sleep(Duration::from_millis(5)).await;}
                assert!(!sess.text_input);
                assert!(manager.text("mic",id,"无效".into()).await.is_err());
                assert!(manager.desktop_frame("mic",id,1,"").is_err());
                for turn in 2..=4{
                    manager.audio("mic",id,voice(protocol.sample_rate(),90)).unwrap();
                    assert_eq!(host.try_recv().unwrap(), Event::Begin{turn});
                    assert_eq!(rx.next().await.unwrap()["type"],"input_audio_buffer.append");
                    manager.audio("mic",id,vec![0;ms*560]).unwrap();
                    assert_eq!(rx.next().await.unwrap()["type"],"input_audio_buffer.append");
                    assert_eq!(rx.next().await.unwrap()["type"],"input_audio_buffer.commit");
                    if turn==2{
                        assert_eq!(manager.interrupt_voice_input("mic",id).unwrap(),2);
                        tx.send(commit("a")).await.unwrap();
                        tx.send(words("a","点发送")).await.unwrap();
                    }
                    if turn==3{
                        tx.send(packet(json!({"type":"conversation.item.input_audio_transcription.delta","item_id":"b","delta":"打开","text":"打开"}))).await.unwrap();
                        tx.send(commit("b")).await.unwrap();
                        assert_eq!(host.recv().await.unwrap(),Event::Partial{turn,text:"打开".into()});
                    }
                }
                tx.send(packet(json!({"type":"conversation.item.input_audio_transcription.failed","item_id":"b"}))).await.unwrap();
                tx.send(words("b","打开邮件")).await.unwrap();
                manager.session("mic",id).unwrap().microphone.as_ref().unwrap()
                    .gate.lock().unwrap().record_local("点发送");
                tx.send(words("c","改成周五")).await.unwrap();
                tx.send(commit("c")).await.unwrap();
                tx.send(words("c","重复")).await.unwrap();
                assert_eq!(host.recv().await.unwrap(),Event::Final{turn:4,text:"改成周五".into(),read_only:false});
                assert!(tokio::time::timeout(Duration::from_millis(70),rx.next()).await.is_err());
                assert!(host.try_recv().is_err());
                let final_state = manager.snapshot("mic",id).unwrap();
                assert!(final_state.entries.is_empty());
                let timing = &final_state.metrics.transport;
                assert!(timing.setup_ms.is_some());
                assert!(timing.last_audio_queue_ms.is_some());
                assert!(timing.last_commit_ack_ms.is_some());
                assert!(timing.last_transcript_ms.is_some());
                assert_eq!(timing.local_transcript_pairs,1);
                assert_eq!(timing.local_transcript_matches,0);
                assert!(timing.last_paired_local_ms.is_some());
                assert!(timing.last_paired_remote_ms >= timing.last_paired_local_ms);
                let report = serde_json::to_string(timing).unwrap();
                assert!(!report.contains("改成") && !report.contains("点发送") && !report.contains("fixture"));
            }).await.unwrap();
            manager.stop("mic", id).await.unwrap();
            assert!(manager.voice_input_sample_rate("mic", id).is_err());
        }
    }

    #[test]
    fn voice_input_partial_noise_never_pauses_and_a_real_stop_cannot_be_undone() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let opts = options(Arc::new(Recipient(tx)));
        let cap = capture(&opts, LiveMode::OpenAiRealtime, "fixture")
            .unwrap()
            .unwrap();
        for (index, (prefix, caption)) in [
            ("[noi", "[noise]"),
            ("（键", "（键盘声）"),
            ("[no", "[no speech]"),
            ("嗯", "嗯嗯"),
            ("u", "um"),
            ("h", "hmm"),
        ]
        .into_iter()
        .enumerate()
        {
            let turn = index as u64 + 1;
            cap.audio(voice(24_000, 80), 24_000);
            cap.audio(vec![0; 48 * 560], 24_000);
            assert_eq!(rx.try_recv().unwrap(), Event::Begin { turn });
            cap.notify(turn, prefix, false);
            assert!(rx.try_recv().is_err(), "{prefix}");
            cap.notify(turn, caption, true);
            assert_eq!(rx.try_recv().unwrap(), Event::BackgroundSound { turn });
        }
        for (index, text) in ["停", "等等", "先别动", "我自己来", "stop"]
            .into_iter()
            .enumerate()
        {
            let turn = index as u64 + 7;
            cap.audio(voice(24_000, 80), 24_000);
            cap.audio(vec![0; 48 * 560], 24_000);
            assert_eq!(rx.try_recv().unwrap(), Event::Begin { turn });
            cap.notify(turn, text, false);
            assert_eq!(rx.try_recv().unwrap(), Event::Stop { turn });
            cap.notify(turn, "[noise]", true);
            cap.notify(turn, "点发送", true);
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn voice_input_noise_chain_never_resumes_over_words_or_replays_a_stop() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let opts = options(Arc::new(Recipient(tx)));
        let cap = capture(&opts, LiveMode::OpenAiRealtime, "fixture")
            .unwrap()
            .unwrap();
        let noise = "[noise] 【键盘声】 (fan noise)";
        for (index, partial) in ["", "不对，换第二个", "[unknown]", "Nexa，先别动"]
            .into_iter()
            .enumerate()
        {
            let turn = index as u64 + 1;
            cap.audio(voice(24_000, 80), 24_000);
            cap.audio(vec![0; 48 * 560], 24_000);
            assert_eq!(rx.try_recv().unwrap(), Event::Begin { turn });
            for (end, _) in noise.char_indices().skip(1) {
                let fragment = &noise[..end];
                cap.notify(turn, fragment, false);
                assert!(rx.try_recv().is_err(), "{fragment}");
                assert_eq!(preview(fragment), Preview::Cleared);
            }
            if !partial.is_empty() {
                let words = format!("{noise} {partial}");
                cap.notify(turn, &words, false);
                match index {
                    1 => assert_eq!(rx.try_recv().unwrap(), Event::Partial { turn, text: words }),
                    2 => assert!(rx.try_recv().is_err()),
                    3 => assert_eq!(rx.try_recv().unwrap(), Event::Stop { turn }),
                    _ => unreachable!(),
                }
            }
            cap.notify(turn, noise, true);
            if index == 0 {
                assert_eq!(rx.try_recv().unwrap(), Event::BackgroundSound { turn });
            } else if index != 3 {
                assert_eq!(rx.try_recv().unwrap(), Event::Discarded { turn });
            }
            cap.notify(turn, "点击发送", true);
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn voice_input_streaming_noise_prefixes_do_not_emit_partial_or_preview() {
        for protocol in [
            NativeLiveProtocol::OpenAiRealtime,
            NativeLiveProtocol::QwenRealtime,
        ] {
            let (tx, mut rx) = mpsc::unbounded_channel();
            let opts = options(Arc::new(Recipient(tx)));
            let mode = if protocol == NativeLiveProtocol::OpenAiRealtime {
                LiveMode::OpenAiRealtime
            } else {
                LiveMode::QwenRealtime
            };
            let cap = capture(&opts, mode, "fixture").unwrap().unwrap();
            let mut pending = Transcripts::default();
            let mut decoder = Decoder::new(false);
            for (index, sound) in [
                "键盘声",
                "敲 键 盘 声。",
                "风扇声",
                "（呼吸声）",
                "背景，杂音",
                "[background noise]",
                "点击声",
            ]
            .into_iter()
            .enumerate()
            {
                let turn = index as u64 + 1;
                let id = turn.to_string();
                let rate = protocol.sample_rate();
                cap.audio(voice(rate, 80), rate);
                cap.audio(vec![0; rate as usize * 560 / 500], rate);
                assert_eq!(rx.try_recv().unwrap(), Event::Begin { turn });
                pending.commit(turn).unwrap();
                let mut deliver = |packet: Value| {
                    for event in decoder.parse(protocol, &packet) {
                        pending.accept(event, &packet, &cap).unwrap();
                    }
                };
                deliver(json!({"type":"input_audio_buffer.committed","item_id":id}));
                let mut prefix = String::new();
                for ch in sound.chars() {
                    prefix.push(ch);
                    assert_eq!(preview(&prefix), Preview::Cleared, "{prefix}");
                    deliver(
                        json!({"type":"conversation.item.input_audio_transcription.delta","item_id":id,"text":prefix,"delta":ch.to_string()}),
                    );
                    assert!(rx.try_recv().is_err(), "{protocol:?}: {prefix}");
                }
                deliver(
                    json!({"type":"conversation.item.input_audio_transcription.completed","item_id":id,"transcript":sound}),
                );
                assert_eq!(rx.try_recv().unwrap(), Event::BackgroundSound { turn });
            }
            let rate = protocol.sample_rate();
            let turn = 8;
            cap.audio(voice(rate, 80), rate);
            assert_eq!(rx.try_recv().unwrap(), Event::Begin { turn });
            cap.notify(turn, "点击", false);
            assert!(rx.try_recv().is_err());
            cap.notify(turn, "点击设置", false);
            assert_eq!(
                rx.try_recv().unwrap(),
                Event::Partial {
                    turn,
                    text: "点击设置".into()
                }
            );
            cap.notify(turn, "点击设置", true);
            assert_eq!(
                rx.try_recv().unwrap(),
                Event::Final {
                    turn,
                    text: "点击设置".into(),
                    read_only: false
                }
            );
        }
    }

    #[test]
    fn voice_input_filler_and_unbracketed_noise_are_not_control_commands() {
        for text in [
            "嗯。",
            "嗯呃",
            "键盘声",
            "敲键盘声",
            "咳嗽声",
            "风扇声",
            "背景杂音",
        ] {
            assert_eq!(
                fast_speech::evidence(text, true),
                Evidence::Ambient,
                "{text}"
            );
        }
        for text in [
            "打开静音",
            "帮我搜索键盘声",
            "关掉提示音",
            "不要弄错这个标签",
        ] {
            assert_eq!(fast_speech::evidence(text, true), Evidence::Words, "{text}");
        }
        assert_eq!(fast_speech::evidence("停", false), Evidence::Stop);
        assert_eq!(fast_speech::evidence("听不清", true), Evidence::Unclear);
    }

    #[test]
    fn voice_input_uncertain_transcript_must_not_resume_a_correction() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let opts = options(Arc::new(Recipient(tx)));
        let cap = capture(&opts, LiveMode::QwenRealtime, "qwen3-omni-flash-realtime")
            .unwrap()
            .unwrap();
        for (index, final_words) in ["[noise]", "", "   ", "[inaudible]", "[unclear]"]
            .into_iter()
            .enumerate()
        {
            let turn = index as u64 + 1;
            cap.audio(voice(16_000, 80), 16_000);
            cap.audio(vec![0; 32 * 560], 16_000);
            assert_eq!(rx.try_recv().unwrap(), Event::Begin { turn });
            cap.notify(turn - 1, "停", false);
            cap.notify(turn, "不是这个", false);
            assert_eq!(
                rx.try_recv().unwrap(),
                Event::Partial {
                    turn,
                    text: "不是这个".into()
                }
            );
            cap.notify(turn, final_words, true);
            assert_eq!(rx.try_recv().unwrap(), Event::Discarded { turn });
            cap.notify(turn, "点第一个", true);
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn voice_input_local_correction_reports_only_the_current_turn_once() {
        struct Pause(mpsc::UnboundedSender<u64>);
        #[async_trait::async_trait]
        impl LiveToolBridge for Pause {
            fn definitions(&self) -> Vec<crate::llm::ToolDefinition> {
                vec![]
            }
            async fn execute(&self, _: &str, _: &str, _: Value) -> Result<String, String> {
                panic!("no authority")
            }
            fn voice_speech_confirmed(&self, turn: u64) {
                self.0.send(turn).unwrap();
            }
            fn voice_input(&self, _: Event) {
                panic!("local words must not be forwarded")
            }
        }
        let (tx, mut rx) = mpsc::unbounded_channel();
        let host: Arc<dyn LiveToolBridge> = Arc::new(Pause(tx));
        let bridge = Arc::downgrade(&host);
        let mut gate = Gate {
            turn: 3,
            ..Default::default()
        };
        for words in ["[noise]", "嗯", "[no"] {
            gate.local_evidence(words, false, &bridge);
        }
        assert!(rx.try_recv().is_err());
        for words in ["不对", "点错了", "不是这个"] {
            gate.local_evidence(words, false, &bridge);
        }
        assert_eq!(rx.try_recv().unwrap(), 3);
        gate.retired = 3;
        gate.correction_signalled = false;
        gate.local_evidence("不要点", true, &bridge);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn speech_gate_only_explicit_noise_captions_can_resume_a_paused_request() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let opts = options(Arc::new(Recipient(tx)));
        let cap = capture(&opts, LiveMode::OpenAiRealtime, "fixture")
            .unwrap()
            .unwrap();
        for (index, words) in ["[noise]", "叮叮当当", "[inaudible]", "", "停"]
            .into_iter()
            .enumerate()
        {
            let turn = index as u64 + 1;
            cap.audio(voice(24_000, 100), 24_000);
            assert_eq!(rx.try_recv().unwrap(), Event::Begin { turn });
            cap.audio(vec![0; 48 * 560], 24_000);
            cap.notify(turn, words, true);
            assert_eq!(
                rx.try_recv().unwrap(),
                match index {
                    0 | 1 => Event::BackgroundSound { turn },
                    4 => Event::Stop { turn },
                    _ => Event::Discarded { turn },
                }
            );
        }
    }

    #[test]
    fn speech_gate_keeps_the_pending_turn_through_a_chime_and_preserves_short_stop_audio() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let opts = options(Arc::new(Recipient(tx)));
        let cap = capture(&opts, LiveMode::OpenAiRealtime, "fixture")
            .unwrap()
            .unwrap();
        cap.audio(voice(24_000, 100), 24_000).unwrap();
        assert_eq!(rx.try_recv().unwrap(), Event::Begin { turn: 1 });
        assert!(cap.audio(vec![0; 48 * 560], 24_000).unwrap().end);
        let chime = pcm(24_000, 480, |t| {
            9000. * (std::f32::consts::TAU * 1536. * t).sin()
        });
        for slice in chime.chunks(358) {
            assert!(cap.audio(slice.to_vec(), 24_000).is_none());
        }
        assert!(cap.current(1));
        assert!(rx.try_recv().is_err());
        let stop = voice(24_000, 80);
        let mut sent = Vec::new();
        for slice in stop.chunks(480) {
            if let Some(chunk) = cap.audio(slice.to_vec(), 24_000) {
                sent.extend(chunk.pcm);
            }
        }
        assert_eq!(rx.try_recv().unwrap(), Event::Begin { turn: 2 });
        assert!(sent.ends_with(&stop));
        assert!(sent.len() <= 48 * 400);
        cap.notify(2, "停", true);
        assert_eq!(rx.try_recv().unwrap(), Event::Stop { turn: 2 });
    }
}
