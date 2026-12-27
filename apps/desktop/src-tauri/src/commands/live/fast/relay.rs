//! The voice connection listens. Only the control bar's regular agent can
//! act. A single-use handoff joins the two lifetimes across renderer IPC.
use super::*;
use nexa_core::agent::CancellationToken;
use nexa_core::live_analysis::voice_input::Event;
use serde_json::json;

#[derive(Default)]
struct Gate {
    turn: u64,
    hearing: bool,
    began: Option<Instant>,
    sealed: Option<Instant>,
    ready: Option<Instant>,
    first_connection_ms: Option<u64>,
    revoke_ms: u64,
    closed: bool,
    offered: Option<Offer>,
    running: Option<Running>,
}

struct Offer {
    ticket: String,
    text: String,
    read_only: bool,
    at: Instant,
}

struct Running {
    turn: String,
    cancel: CancellationToken,
}

/// Only the preferences pinned by the native host may accompany a transcript.
/// The status renderer never sees this record. A late IPC request cannot add
/// hidden LLM context, change the inference target or grant extra abilities.
pub(super) struct Policy {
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
        if let Some(active) = self.running.take() {
            // Stop the Win32 worker even if the renderer or HTTP stream
            // is busy. A partially delivered action is never replayed.
            nexa_core::tools::computer_use_tool::stop_desktop_session(conversation, &active.turn);
            active.cancel.cancel();
        }
    }

    fn begin(&mut self, conversation: &str, turn: u64) -> bool {
        if self.closed || turn <= self.turn {
            return false;
        }
        let now = Instant::now();
        self.revoke(conversation);
        self.revoke_ms = now.elapsed().as_millis() as u64;
        self.began = Some(now);
        self.sealed = None;
        self.turn = turn;
        self.hearing = true;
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
                format!("允许本次「边说边看」使用麦克风和屏幕吗？语音由 {model} 转写。说话时 Nexa 会在本机临时准备当前显示器的画面，可能包含其他应用。只有操作模型获准观察后才会接收画面。切换应用时会重新检查。使用模型会消耗额度。按停止即可结束。\n\nAllow microphone transcription by {model} and local preparation of the active display during speech? Only the selected visual model can receive authorized screen images. Usage counts against your model allowance. Stop ends the session.")
            } else {
                format!("Allow {model} to transcribe microphone audio until you stop listening? The configured control bar agent receives the transcript and handles screen access and actions under your existing permissions.")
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
                    (gate.hearing && !gate.closed).then_some(gate.turn)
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
                            if !listener.gate.lock().unwrap().hearing {
                                return true;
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
    pub(super) fn typed(&self, cutoff: u64, text: String) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() || text.chars().count() > 4000 || !self.visible() {
            return Err(ENDED.into());
        }
        let mut gate = self.gate.lock().unwrap();
        if gate.closed || gate.turn > cutoff {
            return Err(ENDED.into());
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
        if !gate.closed && gate.hearing && gate.turn == turn && gate.sealed.is_none() {
            gate.sealed = Some(Instant::now());
            let _ = self
                .updates
                .send(json!({"kind":"recognizing","connecting":gate.ready.is_none()}));
        }
    }
    fn voice_preview(&self, turn: u64, preview: &nexa_core::live_analysis::voice_input::Preview) {
        let gate = self.gate.lock().unwrap();
        if !gate.closed && gate.hearing && gate.turn == turn {
            let _ = self.updates.send(json!({"kind":"preview","hint":preview}));
        }
    }
    fn voice_input(&self, event: Event) {
        if let Event::Partial { turn, text } = &event {
            self.voice_preview(*turn, &nexa_core::live_analysis::voice_input::preview(text));
            return;
        }
        let mut gate = self.gate.lock().unwrap();
        if gate.closed {
            return;
        }
        let update = match event {
            Event::Begin { turn } if gate.begin(&self.conversation, turn) => {
                #[cfg(windows)]
                if let Some(buffer) = &self.preparation {
                    buffer.begin(turn);
                }
                json!({"kind":"interrupt"})
            }
            Event::Final {
                turn,
                text,
                read_only,
            } if gate.hearing && gate.turn == turn => {
                if !self.mic.lock().unwrap().current() || !self.visible() {
                    return;
                }
                gate.offer(text, read_only)
            }
            Event::Stop { turn } if gate.turn == turn && gate.hearing => {
                #[cfg(windows)]
                if let Some(buffer) = &self.preparation {
                    buffer.clear();
                }
                gate.hearing = false;
                json!({"kind":"interrupt"})
            }
            Event::Discarded { turn } if gate.turn == turn && gate.hearing => {
                #[cfg(windows)]
                if let Some(buffer) = &self.preparation {
                    buffer.clear();
                }
                gate.hearing = false;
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
    pub(crate) read_only: bool,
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
    let read_only = listener
        .gate
        .lock()
        .unwrap()
        .claim(ticket, message)
        .ok_or(ENDED)?;
    Ok(Claim {
        listener,
        ticket: ticket.into(),
        read_only,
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
                buffer.bind(gate.turn, turn);
            }
            gate.running = Some(Running {
                turn: turn.into(),
                cancel,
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert!(gate.begin("fixture", 1));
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
        assert!(gate.begin("fixture", 2));
        gate.sealed = Some(Instant::now());
        let hot = gate.offer("next".into(), true);
        assert!(hot["timing"].get("voiceConnectMs").is_none());
        assert!(hot["timing"].get("connectionOverlapMs").is_none());
    }

    #[test]
    fn handoff_is_bound_to_exact_words_once_and_cannot_outlive_a_correction() {
        let mut gate = Gate::default();
        assert!(gate.begin("bar", 1));
        let a = gate.offer("read this".into(), true);
        let id = a["ticket"].as_str().unwrap();
        assert_eq!(gate.claim(id, "click this"), None);
        assert_eq!(gate.claim(id, "read this"), Some(true));
        assert_eq!(gate.claim(id, "read this"), None);
        let token = CancellationToken::new();
        gate.running = Some(Running {
            turn: "first".into(),
            cancel: token.clone(),
        });
        assert!(!gate.begin("bar", 1));
        assert!(!token.is_cancelled());
        assert!(gate.begin("bar", 2));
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
        assert!(!gate.begin("bar", 3));
    }
}
