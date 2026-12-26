//! Input-only voice transport for the desktop controller. A microphone edge
//! invalidates earlier work before any network round trip. Only a matching
//! completed transcript can enter the separate, configured visual agent.
use super::{
    fast_control::Floor,
    fast_speech::{self, Intent},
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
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
    if !matches!(fast_speech::classify(&s), Intent::Other)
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
    if let Some(n) = crate::nexa_mode::quick_reply(&s).filter(|v| {
        v.len() <= 16
            && v.bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'/' | b'.'))
            && s.contains([
                '+', '*', '/', '÷', '×', '＋', '加', '减', '減', '乘', '除', '-',
            ])
    }) {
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

/// Some(true) is an observation-only question. Ambiguity must never
/// promote a question or an aside to an input-capable request.
pub fn route_final(text: &str, selection_context: bool) -> Option<bool> {
    if !matches!(fast_speech::classify(text), Intent::Other) || fast_speech::confirmation(text) {
        return None;
    }
    if crate::nexa_mode::answer_only(text)
        || crate::nexa_mode::desktop_intent(text) == crate::nexa_mode::DesktopIntent::Guide
    {
        return Some(true);
    }
    if fast_speech::selector(text) {
        return selection_context.then_some(false);
    }
    let phrase = fast_speech::compact(text);
    let directive = [
        "帮我",
        "请你",
        "麻烦你",
        "给我",
        "请把",
        "再点",
        "能不能打开",
        "canyouplease",
        "please",
    ]
    .iter()
    .any(|word| phrase.contains(word));
    let question = fast_speech::question(text);
    if question && !directive {
        return Some(true);
    }
    if fast_speech::actionable(text) {
        Some(false)
    } else {
        question.then_some(true)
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
    prefix: Vec<u8>,
    open: bool,
    turn: u64,
    retired: u64,
    last_request: Option<Instant>,
    local: Option<fast_speech::Listener>,
    hint: Option<Preview>,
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
            gate.prefix.clear();
            gate.hint = None;
            gate.retired = gate.turn;
            gate.local.take()
        };
        drop(local);
    }
    fn local_update(&self, g: &mut Gate, input: Option<(&[u8], bool, u32)>) -> bool {
        let Some(local) = g.local.as_mut() else {
            return false;
        };
        let stopped = if let Some((pcm, begin, rate)) = input {
            if begin {
                local.reset();
            }
            local.feed(pcm, begin, rate)
        } else {
            local.poll()
        };
        if stopped {
            g.retired = g.turn;
            g.hint = None;
            if let Some(host) = self.bridge.upgrade() {
                host.voice_input(Event::Stop { turn: g.turn });
            }
            return true;
        }
        if let Some(text) = local.take_preview() {
            let next = preview(&text);
            if g.hint.as_ref() != Some(&next) && (next != Preview::Cleared || g.hint.is_some()) {
                if let Some(host) = self.bridge.upgrade() {
                    host.voice_preview(g.turn, &next);
                }
                g.hint = Some(next);
            }
        }
        false
    }

    // Run on capture, not the websocket task. Even a stalled write cannot
    // postpone the user's interruption. Gate serializes the event order.
    pub(super) fn audio(&self, pcm: Vec<u8>, rate: u32) -> Option<Chunk> {
        let mut g = self.gate.lock().unwrap();
        let begin = g.floor.audio(&pcm, rate, true, true).begin;
        let end = g.floor.take_commit();
        if begin {
            g.turn += 1;
            g.open = true;
            g.hint = None;
            self.bridge
                .upgrade()?
                .voice_input(Event::Begin { turn: g.turn });
        }
        let active = g.open;
        if end {
            if g.turn > g.retired {
                self.bridge.upgrade()?.voice_committed(g.turn);
            }
            g.open = false;
        }
        if !active {
            // A cold local decoder may emit its last hypothesis while the
            // final transcript is still in flight. Never send silent packets.
            if g.turn > g.retired {
                self.local_update(&mut g, None);
            }
            g.prefix.extend_from_slice(&pcm);
            let excess = g
                .prefix
                .len()
                .saturating_sub(rate as usize * 2 * 160 / 1000);
            g.prefix.drain(..excess);
            return None;
        }
        if g.turn <= g.retired {
            return None;
        }
        let pcm = if begin {
            let mut prefix = std::mem::take(&mut g.prefix);
            prefix.extend_from_slice(&pcm);
            prefix
        } else {
            pcm
        };
        let captured = Instant::now();
        // Feed the local helper while the network connection is warming up.
        // It only receives the same authorized, already gated PCM. No second
        // microphone, screenshot, action offer, or extra provider call.
        if self.local_update(&mut g, Some((&pcm, begin, rate))) {
            return None;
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
        if !complete {
            if !text.is_empty() {
                host.voice_input(Event::Partial {
                    turn,
                    text: text.into(),
                });
            }
            return;
        }
        g.retired = turn;
        g.hint = None;
        let selectable = g
            .last_request
            .take()
            .is_some_and(|t| t.elapsed() < Duration::from_secs(45))
            && fast_speech::selector(text)
            && !fast_speech::confirmation(text);
        let event = if matches!(fast_speech::classify(text), Intent::Stop) {
            Event::Stop { turn }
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
        g.prefix.clear();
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
    waiting: VecDeque<Commit>,
    early: VecDeque<NativeEvent>,
    recent: VecDeque<String>,
}
impl Transcripts {
    fn commit(&mut self, turn: u64) -> Result<(), String> {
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
            // Never promote a fragment when the final transcript is empty.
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
        let slot = match config.protocol {
            NativeLiveProtocol::OpenAiRealtime => {
                &mut setup["session"]["audio"]["input"]["transcription"]
            }
            NativeLiveProtocol::QwenRealtime => &mut setup["session"]["input_audio_transcription"],
            _ => return Err("No correlated transcription support".into()),
        };
        slot["model"] = json!(model);
    }
    if config.protocol == NativeLiveProtocol::OpenAiRealtime {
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
            _=session.cancel.cancelled()=>return Ok(()),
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
            }
            item=input.recv()=>{
                let Some(Input::Speech(chunk))=item else{return Err("Voice input channel closed".into())};
                if !cap.current(chunk.turn){continue}
                if chunk.captured.elapsed()>Duration::from_secs(10){
                    return Err("Microphone input expired before transcription".into())
                }
                if dirty&&chunk.begin{native::send(&mut socket,json!({"type":"input_audio_buffer.clear"})).await?;}
                native::send(&mut socket,protocol::audio(config.protocol,&chunk.pcm)).await?;
                dirty = !chunk.end;
                if chunk.end{
                    transcripts.commit(chunk.turn)?;
                    native::send(&mut socket,json!({"type":"input_audio_buffer.commit"})).await?;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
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
            cap.audio(vec![8; 48 * 80], 24000);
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
            cap.audio(vec![8; 48 * 80], 24000);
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
                for _ in 0..15 {manager.audio("mic",id,vec![8;ms*40]).unwrap();}
                assert_eq!(host.try_recv().unwrap(),Event::Begin{turn:1});
                manager.audio("mic",id,vec![0;ms*560]).unwrap();
                assert_eq!(manager.interrupt_voice_input("mic",id).unwrap(),1);
                tx.send(packet(json!({"type":"session.updated"}))).await.unwrap();
                while manager.input_state("mic",id).unwrap().1!=LivePhase::Listening{tokio::time::sleep(Duration::from_millis(5)).await;}
                assert!(!sess.text_input);
                assert!(manager.text("mic",id,"无效".into()).await.is_err());
                assert!(manager.desktop_frame("mic",id,1,"").is_err());
                for turn in 2..=4{
                    manager.audio("mic",id,vec![8;ms*90]).unwrap();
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
                tx.send(words("c","改成周五")).await.unwrap();
                tx.send(commit("c")).await.unwrap();
                tx.send(words("c","重复")).await.unwrap();
                assert_eq!(host.recv().await.unwrap(),Event::Final{turn:4,text:"改成周五".into(),read_only:false});
                assert!(tokio::time::timeout(Duration::from_millis(70),rx.next()).await.is_err());
                assert!(host.try_recv().is_err());
                assert!(manager.snapshot("mic",id).unwrap().entries.is_empty());
            }).await.unwrap();
            manager.stop("mic", id).await.unwrap();
        }
    }
}
