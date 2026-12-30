//! The voice connection listens. Only the control bar's regular agent can
//! act. A single-use handoff joins the two lifetimes across renderer IPC.
use super::*;
use nexa_core::agent::CancellationToken;
use nexa_core::live_analysis::voice_input::Event;
use nexa_core::nexa_mode::{PausedSample, VoiceCorrection};
use serde_json::json;

#[derive(Default)]
struct Gate {
    turn: u64,
    hearing: bool,
    // A local VAD edge starts recognition only. The first meaningful
    // hypothesis can suspend the pending decision, never issue an action.
    confirmed: bool,
    // A subsequent tentative edge can arrive while the original frame is
    // being checked. Only an actual interruption retires this resolution.
    resolving: Option<u64>,
    began: Option<Instant>,
    sealed: Option<Instant>,
    ready: Option<Instant>,
    first_connection_ms: Option<u64>,
    revoke_ms: u64,
    closed: bool,
    offered: Option<Offer>,
    running: Option<Running>,
    paused: Option<PausedSample>,
}

struct Offer {
    utterance: u64,
    ticket: String,
    text: String,
    read_only: bool,
    at: Instant,
}

struct Running {
    turn: String,
    cancel: CancellationToken,
    correction: VoiceCorrection,
}

#[derive(Debug, PartialEq, Eq)]
enum Interruption {
    None,
    Paused,
    Revoked,
}

// A closed set of phrases can only redirect an existing decision. An
// ambiguous sentence or an extra clause always gets a new handoff.
fn is_correction(text: &str) -> bool {
    if text.len() > 120 || text.chars().any(char::is_control) {
        return false;
    }
    if nexa_core::nexa_mode::named_target_correction(text) {
        return std::env::var_os("NEXA_VOICE_RETARGET").is_none_or(|v| v != "0");
    }
    let text = text
        .trim()
        .trim_end_matches(['。', '.', '！', '!', '？', '?'])
        .trim()
        .to_lowercase();
    // Normalize only for matching a bounded amendment. The original final
    // transcript, including constraints and punctuation, is forwarded intact.
    let normalized: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|ch| match ch {
            '對' => '对',
            '個' => '个',
            '這' => '这',
            '邊' => '边',
            '換' => '换',
            '點' => '点',
            '選' => '选',
            '為' => '为',
            '週' => '周',
            '圖' => '图',
            '線' => '线',
            '條' => '条',
            '頁' => '页',
            '滾' => '滚',
            '動' => '动',
            '積' => '积',
            '擊' => '击',
            '狀' => '状',
            '餅' => '饼',
            '錯' => '错',
            '還' => '还',
            '後' => '后',
            '嗎' => '吗',
            '請' => '请',
            '說' => '说',
            '輸' => '输',
            '發' => '发',
            '別' => '别',
            ',' => '，',
            other => other,
        })
        .collect();
    let phrase = normalized
        .trim_start_matches("不是这个，")
        .trim_start_matches("不对，")
        .trim_start_matches("不，")
        .trim_start_matches("还是")
        .trim_start_matches("点错了，")
        .trim_start_matches("能不能")
        .trim_start_matches("能")
        .trim_start_matches("请")
        .trim_end_matches("，可以吗")
        .trim_end_matches("吗")
        .trim_end_matches("吧");
    // Refine the chart in the currently verified window only. Do not
    // classify a second task, a quoted sentence or an instruction to send.
    if [
        "改成",
        "换成",
        "改为",
        "把图表改成",
        "把它改成",
        "换为",
        "改用",
        "用",
    ]
    .iter()
    .any(|prefix| {
        phrase.strip_prefix(prefix).is_some_and(|tail| {
            matches!(
                tail.trim_end_matches('吧'),
                "折线图" | "条形图" | "柱状图" | "饼图" | "散点图" | "面积图"
            )
        })
    }) || matches!(
        text.as_str(),
        "make it a line chart"
            | "change it to a line chart"
            | "use a line chart instead"
            | "just draft it"
    ) || matches!(
        phrase,
        "只起草"
            | "只起草，不发送"
            | "保留草稿"
            | "不要发送"
            | "先别发送"
            | "改为向上滚动"
            | "改为向下滚动"
            | "改成向上翻一页"
            | "改成向下翻一页"
    ) {
        return true;
    }
    let location = ["改点", "改成", "换成", "换", "点", "选", "改", "我说的是"]
        .iter()
        .find_map(|prefix| phrase.strip_prefix(prefix))
        .or_else(|| normalized.strip_prefix("不对，是"))
        .or_else(|| normalized.strip_prefix("不是这个，是"));
    if location.is_some_and(|where_| {
        matches!(
            where_,
            "左边那个"
                | "右边那个"
                | "上面那个"
                | "下面那个"
                | "中间那个"
                | "第一个"
                | "第二个"
                | "第三个"
                | "第四个"
                | "第五个"
                | "上一个"
                | "下一个"
                | "最后一个"
                | "倒数第二个"
                | "左上角那个"
                | "左下角那个"
                | "右上角那个"
                | "右下角那个"
        )
    }) {
        return true;
    }
    if let Some(day) = phrase
        .strip_prefix("输入内容改成周")
        .or_else(|| phrase.strip_prefix("改成周"))
        .or_else(|| phrase.strip_prefix("改成星期"))
    {
        return matches!(day, "一" | "二" | "三" | "四" | "五" | "六" | "日" | "天");
    }
    matches!(
        text.as_str(),
        "the other one"
            | "the left one"
            | "the right one"
            | "the second one"
            | "the first one"
            | "the third one"
            | "the fourth one"
            | "the fifth one"
            | "the last one"
            | "the next one"
            | "the previous one"
            | "the top one"
            | "the bottom one"
            | "scroll up instead"
            | "scroll down instead"
            | "keep it as a draft"
            | "click the one on the left"
            | "click the one on the right"
    )
}

/// Only the preferences pinned by the native host may accompany a transcript.
/// The status renderer never sees this record. A late IPC request cannot add
/// hidden LLM context, change the inference target or grant extra abilities.
pub(super) struct Policy {
    pub(super) primary_id: String,
    pub(super) actor: blake3::Hash,
    pub(super) profile: panel::VoiceProfile,
    pub(super) disclosed: String,
}

impl Policy {
    fn check(&self, actor: blake3::Hash, artifacts: &mut serde_json::Value) -> Result<(), String> {
        let p = &self.profile;
        let mut expected =
            json!({"kind":"fastComputerUse","computerUseFast":true,"skipPersonalMemory":true});
        if let Some(model) = &p.fast_model {
            expected["computerUseModel"] = model.clone();
        }
        if p.rapid_reply {
            expected["computerUseRapidReply"] = json!(true);
        }
        if p.adaptive {
            expected["computerUseAdaptive"] = json!(true);
        }
        if p.use_model_reasoning {
            expected["computerUseModelReasoning"] = json!(true);
        }
        if !p.instructions.is_empty() {
            expected["computerUseInstructions"] = json!(p.instructions);
        }
        if actor != self.actor || &expected != artifacts {
            return Err("The control bar settings changed. Start listening again.".into());
        }
        if !p.instructions.is_empty() {
            artifacts["computerUseInstructions"] = json!(self.disclosed);
        }
        Ok(())
    }
}

impl Gate {
    fn connected(&mut self, started: Instant, now: Instant) -> bool {
        if self.closed || self.ready.is_some() {
            return false;
        }
        self.ready = Some(now);
        self.first_connection_ms = Some(now.saturating_duration_since(started).as_millis() as u64);
        true
    }
    fn revoke(&mut self, conversation: &str) {
        self.offered = None;
        self.paused = None;
        self.resolving = None;
        if let Some(active) = self.running.take() {
            // Stop the Win32 worker even if the renderer or HTTP stream
            // is busy. A partially delivered action is never replayed.
            nexa_core::tools::computer_use_tool::stop_desktop_session(conversation, &active.turn);
            active.cancel.cancel();
        }
    }

    fn owns_work(&self) -> bool {
        self.running.is_some()
            || self.offered.is_some()
            || self.paused.is_some()
            || self.resolving.is_some()
    }

    fn preparing(&self) -> bool {
        self.hearing && !self.closed && !self.owns_work()
    }

    fn current(&self, turn: u64) -> bool {
        !self.closed && self.hearing && self.turn == turn
    }

    fn begin(&mut self, turn: u64) -> bool {
        if self.closed || turn <= self.turn {
            return false;
        }
        self.revoke_ms = 0;
        self.began = Some(Instant::now());
        self.sealed = None;
        self.turn = turn;
        self.hearing = true;
        self.confirmed = false;
        true
    }

    fn confirm(&mut self, conversation: &str, turn: u64) -> Interruption {
        if !self.current(turn) || self.confirmed {
            return Interruption::None;
        }
        self.confirmed = true;
        if !self.owns_work() {
            return Interruption::None;
        }
        let now = Instant::now();
        // Only a model wait with a usable decision frame can be suspended.
        // A gesture in progress, a second interruption or an external runtime
        // still takes the immediate Win32 stop + full cancellation path.
        self.paused = self
            .running
            .as_ref()
            .filter(|r| !r.cancel.is_cancelled())
            .and_then(|r| r.correction.pause());
        let result = if self.paused.is_none() {
            self.revoke(conversation);
            Interruption::Revoked
        } else {
            Interruption::Paused
        };
        self.revoke_ms = now.elapsed().as_millis() as u64;
        result
    }

    fn take_resolution(&mut self, turn: u64) -> Option<(PausedSample, String)> {
        let id = self.running.as_ref()?.turn.clone();
        let pause = self.paused.take()?;
        self.resolving = Some(turn);
        self.hearing = false;
        Some((pause, id))
    }

    fn finish_resolution(&mut self, turn: u64, id: &str) -> bool {
        if self.closed
            || self.resolving != Some(turn)
            || !self.running.as_ref().is_some_and(|r| r.turn == id)
        {
            return false;
        }
        self.resolving = None;
        true
    }

    fn quiet_background(&mut self, turn: u64) -> bool {
        if !self.current(turn) || self.confirmed || !self.owns_work() {
            return false;
        }
        self.hearing = false;
        true
    }

    fn offer(&mut self, text: String, read_only: bool) -> serde_json::Value {
        let ticket = uuid::Uuid::new_v4().to_string();
        let mut event = json!({"kind":"command","ticket":ticket,"text":text});
        if self.hearing {
            if let (Some(begin), Some(sealed)) = (self.began, self.sealed) {
                event["timing"] = json!({"speechMs":sealed.saturating_duration_since(begin).as_millis() as u64,
                    "recognitionMs":sealed.elapsed().as_millis() as u64,"revokeMs":self.revoke_ms});
                if let Some(ms) = self.first_connection_ms.take() {
                    event["timing"]["voiceConnectMs"] = json!(ms);
                    // This interval is already inside recognitionMs. Recording
                    // can begin before the speech socket becomes ready.
                    if let Some(ready) = self.ready {
                        event["timing"]["connectionOverlapMs"] =
                            json!(ready.saturating_duration_since(sealed).as_millis() as u64);
                    }
                }
            }
        }
        self.hearing = false;
        self.offered = Some(Offer {
            utterance: self.turn,
            ticket,
            text,
            read_only,
            at: Instant::now(),
        });
        event
    }

    fn dismiss(&mut self, ticket: &str) -> bool {
        // Presentation-only voice commands must retire their unclaimed
        // ticket without interrupting any newer speech or bound turn.
        if self.closed
            || !self
                .offered
                .as_ref()
                .is_some_and(|o| o.ticket == ticket && !o.text.is_empty())
        {
            return false;
        }
        self.offered = None;
        true
    }

    fn claim(&mut self, ticket: &str, message: &str) -> Option<bool> {
        let offer = self.offered.as_mut()?;
        if self.closed
            || ticket != offer.ticket
            || message != offer.text
            || offer.text.is_empty()
            || offer.at.elapsed() > Duration::from_secs(15)
        {
            return None;
        }
        log::debug!(
            "Nexa Mode accepted handoff in {} ms",
            offer.at.elapsed().as_millis()
        );
        offer.text.clear();
        Some(offer.read_only)
    }
}

pub(super) struct Listener {
    app: AppHandle,
    pub(super) owner: String,
    pub(super) capture: String,
    conversation: String,
    updates: tauri::ipc::Channel<serde_json::Value>,
    permission: ToolApprovalMode,
    recognizer: Option<String>,
    policy: Policy,
    pub(super) live_view: bool,
    #[cfg(windows)]
    preparation: Option<Arc<nexa_core::tools::computer_use_tool::fast_live::SpeechView>>,
    pub(super) mic: Arc<Mutex<Microphone>>,
    gate: Mutex<Gate>,
}

impl Listener {
    pub(super) fn new(
        app: AppHandle,
        owner: String,
        capture: String,
        conversation: String,
        updates: tauri::ipc::Channel<serde_json::Value>,
        permission: ToolApprovalMode,
        recognizer: Option<String>,
        live_view: bool,
        policy: Policy,
    ) -> Self {
        Self {
            app,
            owner,
            capture,
            live_view,
            #[cfg(windows)]
            preparation: if live_view {
                nexa_core::tools::computer_use_tool::fast_live::SpeechView::open(&conversation)
            } else {
                None
            },
            conversation,
            updates,
            permission,
            recognizer,
            policy,
            mic: Arc::default(),
            gate: Mutex::default(),
        }
    }
    fn visible(&self) -> bool {
        panel::permits_fast_voice(&self.app, &self.owner, Some(&self.capture))
    }
    fn permitted(&self) -> bool {
        self.visible()
            && self
                .app
                .state::<AppState>()
                .db
                .load_app_config()
                .is_ok_and(|c| {
                    c.computer_use_mode.is_fast() && c.tool_approval_mode == self.permission
                })
    }
    pub(super) async fn authorize(&self, model: &str) -> Result<(), String> {
        if !self.conversation.starts_with("fast-control-") {
            return Err(ENDED.into());
        }
        for _ in 0..16 {
            if self.visible() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        if !self.permitted() {
            return Err(ENDED.into());
        }
        if self.live_view || self.permission == ToolApprovalMode::Ask {
            use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
            let (tx, rx) = tokio::sync::oneshot::channel();
            let consent = if self.live_view {
                format!("允许本次「边说边看」使用麦克风和屏幕吗？{model} 仅转写语音。说话时 Nexa 会在本机临时准备所有显示器的桌面画面，可能包含其他应用。仅所选操作模型可按需接收画面并直接操作，发送或提交也不会逐次确认。使用模型会消耗额度。按停止即可结束。\n\nAllow microphone transcription by {model} and local preparation of all displays during speech? Only the selected visual agent receives screen images. It can act without per-action prompts, including submissions. Usage counts against your model allowance. Stop ends the session.")
            } else {
                format!("Allow {model} to transcribe microphone audio until you stop listening? The selected Nexa Mode agent receives the transcript and can view and control the screen without per-action prompts, including submissions.")
            };
            self.app
                .dialog()
                .message(consent)
                .title("Nexa Mode")
                .buttons(MessageDialogButtons::OkCancel)
                .show(move |allow| {
                    let _ = tx.send(allow);
                });
            if !rx.await.unwrap_or(false) || !self.permitted() {
                return Err(ENDED.into());
            }
        }
        Ok(())
    }
    pub(super) async fn watch(
        self: &Arc<Self>,
        manager: &LiveSessionManager,
        id: &str,
        started: Instant,
    ) -> Result<(), String> {
        let mut connected = false;
        let mut checked = Instant::now();
        #[cfg(windows)]
        let mut last_sample: Option<Instant> = None;
        loop {
            let (_, phase) = manager.input_state(OWNER, id)?;
            if phase.is_terminal() || phase == LivePhase::Stopping {
                return Ok(());
            }
            if !self.visible() {
                return Err(ENDED.into());
            }
            if !connected && phase == LivePhase::Listening {
                connected = true;
                if self.gate.lock().unwrap().connected(started, Instant::now()) {
                    let _ = self.updates.send(json!({"kind":"voiceReady"}));
                }
            }
            {
                let mic = self.mic.lock().unwrap();
                if !mic.current()
                    && (mic.latest.is_some() || started.elapsed() > Duration::from_secs(25))
                {
                    return Err(ENDED.into());
                }
            }
            if checked.elapsed() >= Duration::from_secs(1) {
                let h = self.clone();
                if !tauri::async_runtime::spawn_blocking(move || h.permitted())
                    .await
                    .unwrap_or(false)
                {
                    return Err(ENDED.into());
                }
                checked = Instant::now();
            }
            #[cfg(windows)]
            if let Some(buffer) = &self.preparation {
                buffer.expire();
                let turn = {
                    let gate = self.gate.lock().unwrap();
                    gate.preparing().then_some(gate.turn)
                };
                if let Some(turn) = turn.filter(|_| {
                    last_sample.is_none_or(|t| t.elapsed() >= Duration::from_millis(360))
                }) {
                    last_sample = Some(Instant::now());
                    let listener = self.clone();
                    let buffer = buffer.clone();
                    // A slow compositor can never delay capture cancellation,
                    // the websocket or the agent. No queue of stale frames.
                    let result = tokio::time::timeout(
                        Duration::from_millis(1800),
                        tauri::async_runtime::spawn_blocking(move || {
                            if !listener.mic.lock().unwrap().current() || !listener.permitted() {
                                return false;
                            }
                            {
                                let gate = listener.gate.lock().unwrap();
                                if !gate.preparing() || gate.turn != turn {
                                    return true;
                                }
                            }
                            let sampled = buffer.prepare(turn);
                            if !listener.visible() || !listener.mic.lock().unwrap().current() {
                                buffer.clear();
                                return false;
                            }
                            if sampled {
                                let _ = listener.updates.send(json!({"kind":"frameReady"}));
                            }
                            true
                        }),
                    )
                    .await;
                    if !matches!(result, Ok(Ok(true))) {
                        return Err(ENDED.into());
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }
    pub(super) fn close(&self) {
        let mut gate = self.gate.lock().unwrap();
        #[cfg(windows)]
        if let Some(buffer) = &self.preparation {
            buffer.clear();
        }
        gate.closed = true;
        gate.revoke(&self.conversation);
    }
    pub(super) fn dismiss_offer(&self, ticket: &str) -> bool {
        self.gate.lock().unwrap().dismiss(ticket)
    }

    #[cfg(windows)]
    fn resolve_pause(
        &self,
        turn: u64,
        running_id: String,
        pause: PausedSample,
        correction: Option<String>,
    ) {
        let app = self.app.clone();
        let capture = self.capture.clone();
        // The socket callback holds the audio gate. Never block it on a
        // platform, privacy or database check, even during cancellation.
        tauri::async_runtime::spawn(async move {
            let listener = app
                .state::<LiveState>()
                .fast
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|active| active.relay.clone())
                .filter(|h| h.capture == capture);
            let Some(listener) = listener else { return };
            let check = listener.clone();
            let frame = pause.frame;
            let valid = tokio::time::timeout(
                Duration::from_millis(220),
                tauri::async_runtime::spawn_blocking(move || {
                    let state = check.app.state::<AppState>();
                    check.permitted()
                        && state
                            .db
                            .get_conversation(&check.conversation)
                            .is_ok_and(|c| c.archived_at.is_none() && c.project_id.is_none())
                        && crate::commands::agent_chat::resolve_voice_actor(
                            &state.db,
                            &check.policy.primary_id,
                            check.policy.profile.fast_model.as_ref(),
                        )
                        .is_ok_and(|actor| actor == check.policy.actor)
                        && Desktop::can_refine(&check.conversation, frame)
                }),
            )
            .await
            .is_ok_and(|r| r.unwrap_or(false));
            let mut gate = listener.gate.lock().unwrap();
            if !gate.finish_resolution(turn, &running_id) {
                return;
            }
            let current = valid
                && listener.visible()
                && listener.mic.lock().unwrap().current()
                && gate
                    .running
                    .as_ref()
                    .is_some_and(|r| !r.cancel.is_cancelled());
            let resumed = current
                && match correction {
                    Some(text) => pause.steer(&text),
                    None => pause.background_sound(),
                };
            let update = if resumed {
                json!({"kind":"refined"})
            } else {
                // A relative correction has no safe meaning on a new target.
                gate.revoke(&listener.conversation);
                let _ = listener.updates.send(json!({"kind":"interrupt"}));
                json!({"kind":"discarded"})
            };
            if listener.updates.send(update).is_err() {
                gate.revoke(&listener.conversation);
            }
        });
    }
    pub(super) fn typed(&self, cutoff: u64, text: String) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() || text.chars().count() > 4000 || !self.visible() {
            return Err(ENDED.into());
        }
        let mut gate = self.gate.lock().unwrap();
        if gate.closed || gate.turn > cutoff {
            return Err(ENDED.into());
        }
        // A typed correction can arrive while waiting for a visual decision
        // or while a speech correction is itself being transcribed. Reuse
        // only the suspended sample, never a pending or delivered gesture.
        #[cfg(windows)]
        if gate.turn == cutoff && is_correction(text) {
            if let Some((id, correction)) = gate
                .running
                .as_ref()
                .filter(|r| !r.cancel.is_cancelled())
                .map(|r| (r.turn.clone(), r.correction.clone()))
            {
                if let Some(pause) = gate.paused.take().or_else(|| correction.pause()) {
                    gate.hearing = false;
                    gate.resolving = Some(cutoff);
                    if let Some(buffer) = &self.preparation {
                        buffer.clear();
                    }
                    self.resolve_pause(cutoff, id, pause, Some(text.to_owned()));
                    return Ok(());
                }
            }
        }
        gate.revoke(&self.conversation);
        gate.turn = cutoff;
        #[cfg(windows)]
        if let Some(buffer) = &self.preparation {
            buffer.clear();
        }
        gate.hearing = false;
        let update = gate.offer(text.into(), false);
        self.updates.send(update).map_err(|_| ENDED.to_string())
    }

    /// A partial transcript can withdraw old authority. Only a final,
    /// matched utterance can supply the replacement command or correction.
    fn preview(&self, turn: u64, hint: &voice_input::Preview, meaningful: bool) {
        let mut gate = self.gate.lock().unwrap();
        if !gate.current(turn) {
            return;
        }
        if meaningful {
            let update = match gate.confirm(&self.conversation, turn) {
                Interruption::None => None,
                Interruption::Paused => Some(json!({"kind":"recognizing","connecting":false})),
                Interruption::Revoked => {
                    #[cfg(windows)]
                    if let Some(buffer) = &self.preparation {
                        buffer.begin(turn);
                    }
                    Some(json!({"kind":"interrupt"}))
                }
            };
            if update.is_some_and(|event| self.updates.send(event).is_err()) {
                gate.revoke(&self.conversation);
                return;
            }
        }
        if gate.confirmed || !gate.owns_work() {
            let _ = self.updates.send(json!({"kind":"preview","hint":hint}));
        }
    }
}

#[async_trait::async_trait]
impl LiveToolBridge for Listener {
    fn input_recognizer(&self) -> Option<&str> {
        self.recognizer.as_deref()
    }
    fn definitions(&self) -> Vec<nexa_core::llm::ToolDefinition> {
        Vec::new()
    }
    async fn execute(&self, _: &str, _: &str, _: serde_json::Value) -> Result<String, String> {
        Err("The microphone has no tools.".into())
    }
    fn voice_committed(&self, turn: u64) {
        let mut gate = self.gate.lock().unwrap();
        if gate.current(turn) && gate.sealed.is_none() {
            gate.sealed = Some(Instant::now());
            if !gate.confirmed && gate.owns_work() {
                return;
            }
            let _ = self
                .updates
                .send(json!({"kind":"recognizing","connecting":gate.ready.is_none()}));
        }
    }
    fn voice_preview(&self, turn: u64, preview: &nexa_core::live_analysis::voice_input::Preview) {
        self.preview(
            turn,
            preview,
            !matches!(preview, voice_input::Preview::Cleared),
        );
    }
    fn voice_speech_confirmed(&self, turn: u64) {
        // A local interruption cue carries no transcript or replacement
        // action. The final correlated recognizer still owns corrections.
        self.preview(turn, &voice_input::Preview::Cleared, true);
    }
    fn voice_local_answer(&self, turn: u64, answer: &str) -> bool {
        let mut gate = self.gate.lock().unwrap();
        if gate.closed
            || !gate.hearing
            || gate.turn != turn
            || gate.sealed.is_none()
            || gate.owns_work()
            || !self.mic.lock().unwrap().current()
            || !self.visible()
        {
            return false;
        }
        // The local route never receives a ticket, never uploads a view,
        // and cannot refine an interrupted action.
        #[cfg(windows)]
        if let Some(buffer) = &self.preparation {
            buffer.clear();
        }
        gate.hearing = false;
        let _ = self.updates.send(json!({"kind":"answer","text":answer}));
        true
    }
    fn voice_input(&self, event: Event) {
        if let Event::Partial { turn, text } = &event {
            // The correlated recognizer withholds noise and filler-only
            // fragments. A genuine correction may have no display hint.
            self.preview(*turn, &voice_input::preview(text), !text.trim().is_empty());
            return;
        }
        let mut gate = self.gate.lock().unwrap();
        if gate.closed {
            return;
        }
        let update = match event {
            Event::Begin { turn } if turn > gate.turn => {
                // A previously confirmed interruption without a transcript
                // cannot be resumed by a noise caption from a later turn.
                let superseded = gate.hearing && gate.confirmed && gate.paused.is_some();
                if superseded {
                    gate.revoke(&self.conversation);
                }
                if !gate.begin(turn) {
                    return;
                }
                #[cfg(windows)]
                if let Some(buffer) = self.preparation.as_ref().filter(|_| gate.preparing()) {
                    buffer.begin(turn);
                }
                if !superseded {
                    return;
                }
                json!({"kind":"interrupt"})
            }
            Event::Final {
                turn,
                text,
                read_only,
            } if gate.hearing && gate.turn == turn => {
                if !self.mic.lock().unwrap().current() || !self.visible() {
                    gate.revoke(&self.conversation);
                    return;
                }
                #[cfg(windows)]
                if !read_only && is_correction(&text) {
                    // Some backends send a final item without a partial.
                    gate.confirm(&self.conversation, turn);
                    if let Some((pause, id)) = gate.take_resolution(turn) {
                        if let Some(buffer) = &self.preparation {
                            buffer.clear();
                        }
                        self.resolve_pause(turn, id, pause, Some(text));
                        return;
                    }
                }
                gate.revoke(&self.conversation);
                gate.offer(text, read_only)
            }
            Event::Stop { turn } if gate.turn == turn && gate.hearing => {
                gate.revoke(&self.conversation);
                #[cfg(windows)]
                if let Some(buffer) = &self.preparation {
                    buffer.clear();
                }
                gate.hearing = false;
                json!({"kind":"interrupt"})
            }
            Event::Discarded { turn } | Event::BackgroundSound { turn }
                if gate.turn == turn && gate.hearing =>
            {
                let background = matches!(event, Event::BackgroundSound { .. });
                if background && gate.quiet_background(turn) {
                    // The existing handoff and its execution never stopped.
                    return;
                }
                #[cfg(windows)]
                if let Some(buffer) = &self.preparation {
                    buffer.clear();
                }
                gate.hearing = false;
                #[cfg(windows)]
                if background {
                    if let Some((pause, id)) = gate.take_resolution(turn) {
                        self.resolve_pause(turn, id, pause, None);
                        return;
                    }
                }
                let interrupted = gate.owns_work();
                gate.revoke(&self.conversation);
                if interrupted {
                    let _ = self.updates.send(json!({"kind":"interrupt"}));
                }
                json!({"kind":"discarded"})
            }
            _ => return,
        };
        if self.updates.send(update).is_err() {
            gate.revoke(&self.conversation);
        }
    }
}

pub(crate) struct Claim {
    listener: Arc<Listener>,
    ticket: String,
    pub(crate) correction: VoiceCorrection,
}

pub(crate) fn claim_command(
    app: &AppHandle,
    conversation: &str,
    message: &str,
    ticket: &str,
    actor: blake3::Hash,
    artifacts: &mut serde_json::Value,
) -> Result<Claim, String> {
    let listener = app
        .state::<LiveState>()
        .fast
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|active| active.relay.clone())
        .ok_or(ENDED)?;
    if conversation != listener.conversation
        || !listener.permitted()
        || !listener.mic.lock().unwrap().current()
    {
        return Err(ENDED.into());
    }
    listener.policy.check(actor, artifacts)?;
    listener
        .gate
        .lock()
        .unwrap()
        .claim(ticket, message)
        .ok_or(ENDED)?;
    Ok(Claim {
        correction: VoiceCorrection::default(),
        listener,
        ticket: ticket.into(),
    })
}

impl Claim {
    pub(crate) fn bind(&self, turn: &str, cancel: CancellationToken) {
        let mut gate = self.listener.gate.lock().unwrap();
        if !gate.closed
            && gate
                .offered
                .as_ref()
                .is_some_and(|o| o.ticket == self.ticket)
            && self.listener.visible()
            && self.listener.mic.lock().unwrap().current()
        {
            #[cfg(windows)]
            if let Some(buffer) = &self.listener.preparation {
                if let Some(offer) = gate.offered.as_ref() {
                    buffer.bind(offer.utterance, turn);
                }
            }
            gate.running = Some(Running {
                turn: turn.into(),
                cancel,
                correction: self.correction.clone(),
            });
        } else {
            cancel.cancel();
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut gate = self.listener.gate.lock().unwrap();
        if gate
            .offered
            .as_ref()
            .is_some_and(|o| o.ticket == self.ticket)
        {
            gate.running = None;
            gate.offered = None;
            gate.paused = None;
            gate.resolving = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_voice_handoff_preserves_control_requests_and_explicit_limits() {
        for (words, expected) in [
            ("能打开我们的taskbar吗?", false),
            ("没有一个已经打开过的chrome,看有没有找到。", false),
            ("能打開我們的 taskbar 嗎？", false),
            ("不對，換成第二個。", false),
            ("只看一下这个窗口", true),
            ("請不要操作手機", true),
            ("用箭头指向设置按钮", true),
        ] {
            let mut gate = Gate::default();
            let read_only =
                nexa_core::live_analysis::voice_input::route_final(words, false).unwrap();
            let offer = gate.offer(words.into(), read_only);
            let ticket = offer["ticket"].as_str().unwrap();
            let handed_off = gate.claim(ticket, words).unwrap();
            assert_eq!(handed_off, expected, "{words}");
            assert_eq!(
                nexa_core::nexa_mode::restrict_gestures(words),
                expected,
                "{words}"
            );
            assert!(gate.claim(ticket, words).is_none());
        }
    }

    #[test]
    fn fast_voice_refines_only_a_single_bounded_correction() {
        for words in [
            "点错了，改左边那个",
            "不是这个，换第二个",
            "点右边那个。",
            "输入内容改成周五",
            "The second one.",
            "不对，改成折线图吧。",
            "换成柱状图",
            "只起草，不发送",
            "不对，是右边那个。",
            "不是這個，換第二個。",
            "能改成周五吗？",
            "改成星期四，可以吗？",
            "能不能改成折線圖嗎？",
            "改点左上角那个",
            "改為向下滾動。",
            "請改為向上滾動",
            "改成面積圖",
            "Scroll up instead.",
            "The third one",
            "The previous one.",
            "不對，換最後一個。",
        ] {
            assert!(is_correction(words), "{words}");
        }
        for words in [
            "停止",
            "取消",
            "先别发送，改草稿",
            "然后打开日历",
            "点左边那个并提交",
            "改成周五，接着发送",
            "是第二个吗？",
            "能发送吗？",
            "switch to another app",
            "改点左上角那个并发送",
            "改为向上\n滚动",
            "scroll up instead and click submit",
            "改点搜索框并发送",
            "click the search box instead and type my password",
            "改点确认付款",
            "改点另一个应用的搜索框",
        ] {
            assert!(!is_correction(words), "{words}");
        }
    }
    #[test]
    fn handoff_rejects_retargeting_hidden_context_and_changed_preferences() {
        let actor = blake3::hash(b"control route");
        let profile = serde_json::from_value(json!({
            "connectionId":"mic","protocol":"openAiRealtime","model":"voice",
            "instructions":"private","useModelReasoning":false,
            "fastModel":{"connectionId":"control","provider":"fixture","model":"visual"}
        }))
        .unwrap();
        let policy = Policy {
            primary_id: "test".into(),
            actor,
            profile,
            disclosed: "filtered".into(),
        };
        let input = json!({"kind":"fastComputerUse","computerUseFast":true,"skipPersonalMemory":true,
            "computerUseInstructions":"private",
            "computerUseModel":{"connectionId":"control","provider":"fixture","model":"visual"}});
        let mut valid = input.clone();
        assert!(policy.check(actor, &mut valid).is_ok());
        assert_eq!(valid["computerUseInstructions"], "filtered");
        assert!(policy
            .check(blake3::hash(b"new endpoint"), &mut input.clone())
            .is_err());
        for (field, other) in [
            ("computerUseModel", json!({"connectionId":"other"})),
            ("computerUseInstructions", json!("replace")),
            ("computerUseModelReasoning", json!(true)),
            ("computerUseAdaptive", json!(true)),
            ("computerUseRapidReply", json!(true)),
            ("computerUseObserveForeground", json!(true)),
            ("skipPersonalMemory", json!(false)),
            (
                nexa_core::conversation::LLM_CONTEXT_CONTENT_ARTIFACT_KEY,
                json!("other command"),
            ),
        ] {
            let mut changed = input.clone();
            changed[field] = other;
            assert!(policy.check(actor, &mut changed).is_err());
        }
    }
    #[test]
    fn fast_voice_local_edit_only_consumes_the_matching_pending_ticket() {
        let mut g = Gate::default();
        let offered = g.offer("make the reply red".into(), true);
        let ticket = offered["ticket"].as_str().unwrap();
        assert!(!g.dismiss("wrong"));
        assert!(g.dismiss(ticket));
        assert!(g.claim(ticket, "make the reply red").is_none());
        let newer = g.offer("a new question".into(), true);
        let next = newer["ticket"].as_str().unwrap();
        assert!(!g.dismiss(ticket));
        assert_eq!(g.claim(next, "a new question"), Some(true));
        assert!(!g.dismiss(next));
    }

    #[test]
    fn fast_voice_connection_overlaps_only_the_first_spoken_request() {
        let mut gate = Gate::default();
        let now = Instant::now();
        assert!(gate.begin(1));
        gate.began = Some(now - Duration::from_millis(1200));
        gate.sealed = Some(now - Duration::from_millis(400));
        assert!(gate.connected(
            now - Duration::from_millis(1500),
            now - Duration::from_millis(100)
        ));
        let first = gate.offer("hello".into(), true);
        assert_eq!(first["timing"]["voiceConnectMs"], 1400);
        assert_eq!(first["timing"]["connectionOverlapMs"], 300);
        assert!(!gate.connected(now, now));
        assert!(gate.begin(2));
        gate.sealed = Some(Instant::now());
        let hot = gate.offer("next".into(), true);
        assert!(hot["timing"].get("voiceConnectMs").is_none());
        assert!(hot["timing"].get("connectionOverlapMs").is_none());
    }

    #[test]
    fn handoff_is_bound_to_exact_words_once_and_cannot_outlive_a_correction() {
        let mut gate = Gate::default();
        assert!(gate.begin(1));
        let a = gate.offer("read this".into(), true);
        let id = a["ticket"].as_str().unwrap();
        assert_eq!(gate.claim(id, "click this"), None);
        assert_eq!(gate.claim(id, "read this"), Some(true));
        assert_eq!(gate.claim(id, "read this"), None);
        let token = CancellationToken::new();
        gate.running = Some(Running {
            turn: "first".into(),
            cancel: token.clone(),
            correction: VoiceCorrection::default(),
        });
        assert!(!gate.begin(1));
        assert!(!token.is_cancelled());
        assert!(gate.begin(2));
        assert!(!token.is_cancelled());
        assert_eq!(gate.confirm("bar", 2), Interruption::Revoked);
        assert!(token.is_cancelled());
        assert!(
            nexa_core::tools::computer_use_tool::desktop_session_stop_token(
                Some("bar"),
                Some("first")
            )
            .is_cancelled()
        );
        nexa_core::tools::computer_use_tool::release_desktop_session("bar", "first");
        assert!(gate.offered.is_none());
        gate.closed = true;
        assert!(!gate.begin(3));
    }

    #[test]
    fn fast_voice_noise_preserves_an_unclaimed_and_an_in_flight_ticket() {
        let mut gate = Gate::default();
        assert!(gate.begin(1));
        let offered = gate.offer("open my calendar".into(), false);
        let ticket = offered["ticket"].as_str().unwrap();
        assert!(gate.begin(2));
        assert!(!gate.preparing());
        assert!(gate.quiet_background(2));
        assert_eq!(gate.claim(ticket, "open my calendar"), Some(false));
        assert!(gate.begin(3));
        assert_eq!(gate.offered.as_ref().unwrap().utterance, 1);
        assert!(gate.quiet_background(3));
        assert!(gate.offered.as_ref().is_some_and(|o| o.ticket == ticket));
        // A real correction before the native agent binds still wins.
        assert!(gate.begin(4));
        assert_eq!(gate.confirm("fast-voice-ticket", 4), Interruption::Revoked);
        assert!(gate.offered.is_none());
        assert_eq!(gate.confirm("fast-voice-ticket", 4), Interruption::None);
        assert_eq!(gate.claim(ticket, "open my calendar"), None);
    }

    fn working(turn: &str) -> (Gate, CancellationToken) {
        let mut gate = Gate::default();
        let cancel = CancellationToken::new();
        gate.running = Some(Running {
            turn: turn.into(),
            cancel: cancel.clone(),
            correction: VoiceCorrection::default(),
        });
        (gate, cancel)
    }

    #[test]
    fn fast_voice_false_onsets_keep_the_same_control_owner_until_real_speech() {
        use std::f32::consts::TAU;
        for rate in [16_000u32, 24_000] {
            // An isolated desk tap and low-level fan should not even open
            // transcription. A voiced filler can, without changing the task.
            let pcm = |sound: &dyn Fn(f32) -> f32| {
                (0..rate / 5)
                    .flat_map(|i| (sound(i as f32 / rate as f32) as i16).to_le_bytes())
                    .collect::<Vec<_>>()
            };
            let tap = pcm(&|t| {
                if t < 0.002 {
                    12000.
                } else {
                    40. * (TAU * 120. * t).sin()
                }
            });
            let syllable = pcm(&|t| {
                let phase = TAU * (176. * t + 0.35 * (TAU * 2. * t).sin());
                1700.
                    * (phase.sin()
                        + 0.57 * (2. * phase).sin()
                        + 0.65 * (4. * phase).sin()
                        + 0.20 * (9. * phase).sin())
            });
            assert!(!voice_input::contains_speech(&tap, rate));
            assert!(voice_input::contains_speech(&syllable, rate));
            let session = format!("voice-onset-{rate}");
            let (mut gate, cancel) = working("running");
            let native = nexa_core::tools::computer_use_tool::desktop_session_stop_token(
                Some(&session),
                Some("running"),
            );
            for turn in 1..=5 {
                assert!(gate.begin(turn));
                assert!(!gate.preparing());
                gate.sealed = Some(Instant::now());
                assert!(gate.quiet_background(turn));
                assert!(!cancel.is_cancelled() && !native.is_cancelled());
                assert_eq!(gate.confirm(&session, turn), Interruption::None);
            }
            assert!(gate.begin(6));
            assert_eq!(gate.confirm(&session, 5), Interruption::None);
            assert!(!cancel.is_cancelled());
            // No awaitable model sample: the first confirmed hypothesis
            // must stop both OS input and the actor before a final arrives.
            assert_eq!(gate.confirm(&session, 6), Interruption::Revoked);
            assert!(cancel.is_cancelled() && native.is_cancelled());
            assert!(!gate.quiet_background(6));
            assert_eq!(gate.confirm(&session, 6), Interruption::None);
            assert!(gate.running.is_none());
            nexa_core::tools::computer_use_tool::release_desktop_session(&session, "running");
        }
    }

    #[test]
    fn fast_voice_noise_does_not_supersede_frame_validation_but_stop_does() {
        let (mut gate, cancel) = working("active");
        gate.turn = 2;
        gate.resolving = Some(2);
        assert!(gate.begin(3));
        assert!(!gate.finish_resolution(2, "another turn"));
        assert!(gate.quiet_background(3));
        assert!(gate.finish_resolution(2, "active"));
        assert!(!gate.finish_resolution(2, "active"));
        assert!(!cancel.is_cancelled());
        gate.resolving = Some(4);
        assert!(gate.begin(5));
        gate.revoke("fast-voice-actual-stop");
        assert!(cancel.is_cancelled());
        assert!(!gate.finish_resolution(4, "active"));
        nexa_core::tools::computer_use_tool::release_desktop_session(
            "fast-voice-actual-stop",
            "active",
        );
    }
}
