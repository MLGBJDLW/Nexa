//! Desktop-only Fast input. This owner has no public frame ingress, chat
//! archive, voice playback, task delegation, or background continuation.
use super::*;
use crate::desktop_control_status::panel;
use nexa_core::approval::ToolApprovalMode;
use nexa_core::live_analysis::control_session;
use nexa_core::live_analysis::control_session::{sensitive_action, EditIntent};
#[cfg(windows)]
use nexa_core::tools::computer_use_tool::fast_live::Desktop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use tauri::Webview;

const OWNER: &str = "desktop-fast";
const ENDED: &str = "Nexa Mode voice control stopped.";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FastVoiceRequest {
    owner: String,
    capture_id: String,
    #[serde(default)]
    live_view: bool,
    conversation_id: String,
    connection_id: String,
    model: String,
    protocol: NativeLiveProtocol,
    #[serde(default)]
    instructions: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FastVoiceReady {
    id: String,
    sample_rate: u32,
    app_name: String,
    text_input: bool,
    shared_agent: bool,
    sharing: bool,
}

fn main_view(view: &Webview) -> Result<(), String> {
    if view.label() == "main" && view.window().label() == "main" {
        Ok(())
    } else {
        Err("Only the main desktop window can own Nexa Mode voice control.".into())
    }
}

fn route(
    config: DbAgentConfig,
    model: String,
    protocol: NativeLiveProtocol,
) -> Result<NativeLiveConfig, String> {
    let available = connection(&config);
    if available.external_agent
        || !available
            .duplex_models
            .get(&protocol)
            .is_some_and(|models| models.contains(&model.as_str()))
        || !protocol.supports_function_tools(&model)
        || protocol.is_voice_only(&model)
    {
        return Err(
            "Choose a visual realtime model with native tools in Nexa Mode settings.".into(),
        );
    }
    Ok(NativeLiveConfig {
        model,
        protocol,
        api_key: config.api_key,
        base_url: protocol.connection_endpoint(config.base_url.as_deref(), None)?,
    })
}

pub(super) struct Active {
    id: String,
    mic: Arc<Mutex<Microphone>>,
    relay: Option<Arc<relay::Listener>>,
    owner: String,
    capture: String,
}

mod relay;
pub(crate) use relay::claim_command;

#[derive(Default)]
struct Microphone {
    latest: Option<Instant>,
    unconfirmed: Option<Instant>,
}
impl Microphone {
    fn current(&self) -> bool {
        self.latest
            .is_some_and(|at| at.elapsed() < Duration::from_millis(1600))
    }
}

mod tab;
enum Surface {
    #[cfg(windows)]
    Native(Arc<Desktop>),
    Browser(tab::Tab),
}

impl Surface {
    fn select(app: &AppHandle, conversation: &str) -> Result<Self, String> {
        #[cfg(windows)]
        let desktop = Some(Self::Native(Arc::new(Desktop::default())));
        #[cfg(not(windows))]
        let desktop: Option<Self> = None;
        match desktop {
            Some(desktop) => Ok(desktop),
            None => tab::Tab::open(app, conversation).map(Self::Browser),
        }
    }

    fn app_name(&self) -> &str {
        match self {
            #[cfg(windows)]
            Self::Native(_) => "Windows desktop",
            Self::Browser(_) => "Nexa Browser Workspace",
        }
    }
}

struct Host {
    prior: Vec<(String, String)>,
    updates: tauri::ipc::Channel<serde_json::Value>,
    desktop: DesktopLiveTools,
    permission: ToolApprovalMode,
    owner: String,
    capture_id: String,
    target: Surface,
    refresh: tokio::sync::Notify,
    published: tokio::sync::watch::Sender<Option<Instant>>,
    stale_notice: AtomicBool,
    mic: Arc<Mutex<Microphone>>,
}

impl Host {
    fn check(&self) -> Result<(), String> {
        let app = &self.desktop.app;
        if !panel::permits_fast_voice(app, &self.owner, Some(&self.capture_id))
            || !app
                .state::<AppState>()
                .db
                .load_computer_use_mode()
                .is_ok_and(|mode| mode.is_fast())
            || app
                .state::<AppState>()
                .db
                .load_app_config()
                .map_or(true, |cfg| cfg.tool_approval_mode != self.permission)
        {
            return Err(ENDED.into());
        }
        Ok(())
    }

    fn delayed(&self) {
        if !self.stale_notice.swap(true, Ordering::AcqRel) {
            let _ = self
                .updates
                .send(serde_json::json!({"kind":"screenDelayed"}));
        }
    }

    async fn watch(self: &Arc<Self>, manager: &LiveSessionManager, id: &str) -> Result<(), String> {
        let start = Instant::now();
        let repeat = manager.snapshot(OWNER, id)?.model == "gemini-live-duplex-1";
        let mut last_image: Option<Instant> = None;
        let mut dirty = false;
        let mut quiet_samples = 0u8;
        let mut next_sample = start;
        #[cfg(windows)]
        let mut failures = 0;
        let period = if matches!(self.target, Surface::Browser(_)) {
            480
        } else {
            125
        };
        let mut tick = tokio::time::interval(Duration::from_millis(period));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            // One continuous producer. A speech edge can bring the next tick
            // forward but an action never owns, resets or pauses capture.
            let urgent = tokio::select! {
                _ = tick.tick() => false,
                _ = self.refresh.notified() => true,
            };
            let (_, phase) = manager.input_state(OWNER, id)?;
            if phase.is_terminal() || phase == LivePhase::Stopping {
                return Ok(());
            }
            if !panel::permits_fast_voice(&self.desktop.app, &self.owner, Some(&self.capture_id)) {
                return Err(ENDED.into());
            }
            // Only received microphone packets can renew this lease.
            {
                let mic = self.mic.lock().unwrap();
                if mic.latest.is_none() && start.elapsed() < Duration::from_secs(25) {
                    continue;
                }
                if !mic.current() {
                    return Err(ENDED.into());
                }
            }
            match &self.target {
                Surface::Browser(tab) => tab.check_focus()?,
                #[cfg(windows)]
                Surface::Native(_) => {}
            }
            let now = Instant::now();
            // Retain the lease and stop checks on every tick. Once the
            // desktop is static, skip expensive bitmap reads. A speech edge
            // or post-action refresh always bypasses this delay.
            if !urgent && !dirty && now < next_sample {
                match &self.target {
                    #[cfg(windows)]
                    Surface::Native(screen) if screen.refresh_due() => {}
                    _ => continue,
                }
            }
            let (jpeg, changed, tab_number) = match &self.target {
                #[cfg(windows)]
                Surface::Native(desktop) => {
                    let camera = desktop.clone();
                    let host = self.clone();
                    // Configuration reads can wait on SQLite. Keep both
                    // permission checks under the capture watchdog and off
                    // the audio/socket executor. Never retry a revocation.
                    let mut sample = tauri::async_runtime::spawn_blocking(move || {
                        host.check()?;
                        let frame = camera.sample();
                        host.check()?;
                        Ok::<_, String>(frame)
                    });
                    let captured = tokio::select! {
                        result=&mut sample=>result,
                        _=tokio::time::sleep(Duration::from_millis(750))=>{
                            self.delayed();
                            tokio::time::timeout(Duration::from_secs(2),sample).await
                                .map_err(|_|"Desktop capture stopped responding. Restart sharing.")?
                        }
                    }
                    .map_err(|_| "Desktop capture worker stopped.")??;
                    let view = match captured {
                        Ok(view) => {
                            failures = 0;
                            view
                        }
                        Err(error) => {
                            failures += 1;
                            self.delayed();
                            if failures >= 4 {
                                return Err(error);
                            }
                            continue;
                        }
                    };
                    (view.0, view.1, None)
                }
                Surface::Browser(tab) => {
                    self.check()?;
                    let Ok(_guard) = tab.gate.try_lock() else {
                        continue;
                    };
                    let frame = tab.sample(false).await?;
                    self.check()?;
                    (frame.jpeg, frame.changed, Some(frame.number))
                }
            };
            if !self.mic.lock().unwrap().current() {
                return Err(ENDED.into());
            }
            quiet_samples = if changed || urgent {
                0
            } else {
                quiet_samples.saturating_add(1)
            };
            let delay = match (self.browser_surface(), quiet_samples) {
                (true, n) if n >= 2 => 900,
                (true, _) | (false, 0..=7) => 0,
                (false, 8..=15) => 240,
                _ => 480,
            };
            next_sample = now + Duration::from_millis(delay);
            if self.stale_notice.swap(false, Ordering::AcqRel) {
                let _ = self.updates.send(serde_json::json!({"kind":"frameReady"}));
            }
            // Sampling and publication have separate clocks. Drop intermediate
            // frames, never the final change in a burst. Unchanged pixels need
            // only a heartbeat except on protocols with their own cadence.
            dirty |= changed;
            let interval = if repeat {
                930
            } else if dirty {
                375
            } else {
                2500
            };
            if !urgent
                && last_image.is_some_and(|at| at.elapsed() < Duration::from_millis(interval))
            {
                continue;
            }
            match &self.target {
                #[cfg(windows)]
                Surface::Native(w) => {
                    let Some(number) = w.publish_latest() else {
                        continue;
                    };
                    manager.desktop_frame(OWNER, id, number, &jpeg)?;
                }
                Surface::Browser(_) => {
                    manager.desktop_frame(OWNER, id, tab_number.ok_or(ENDED)?, &jpeg)?
                }
            }
            // In-flight and skipped captures must not satisfy a refresh.
            self.published.send_replace(Some(now));
            dirty = false;
            last_image = Some(now);
        }
    }
}

#[async_trait::async_trait]
impl LiveToolBridge for Host {
    fn panel_dialogue(&self) -> &[(String, String)] {
        &self.prior
    }
    fn remember_panel_answer(&self, id: &str, words: &str, answer: &str) {
        if panel::permits_fast_voice(&self.desktop.app, &self.owner, Some(&self.capture_id)) {
            crate::commands::panel_dialogue::remember(
                &self.desktop.conversation,
                self.desktop.direct.dialogue_after.load(Ordering::Acquire),
                id,
                words,
                answer,
            );
        }
    }
    fn voice_preview(&self, _turn: u64, preview: &voice_input::Preview) {
        if panel::permits_fast_voice(&self.desktop.app, &self.owner, Some(&self.capture_id)) {
            let _ = self
                .updates
                .send(serde_json::json!({"kind":"preview","hint":preview}));
        }
    }
    fn fast_answer(&self, text: &str) {
        if text.is_empty() {
            self.mic.lock().unwrap().unconfirmed = None;
            self.refresh.notify_one();
        }
        if panel::permits_fast_voice(&self.desktop.app, &self.owner, Some(&self.capture_id)) {
            let _ = self
                .updates
                .send(serde_json::json!({"kind":"answer","text":text}));
        }
    }
    async fn wait_for_control_frame(&self, since: Instant) -> bool {
        let mut published = self.published.subscribe();
        if !published.borrow().is_some_and(|at| at >= since) {
            self.refresh.notify_one();
            if published
                .wait_for(|at| at.is_some_and(|at| at >= since))
                .await
                .is_err()
            {
                return false;
            }
        }
        self.mic.lock().is_ok_and(|mic| mic.current())
            && panel::permits_fast_voice(&self.desktop.app, &self.owner, Some(&self.capture_id))
    }
    async fn next_control_view(&self) -> Option<control_session::View> {
        self.check().ok()?;
        if !self.mic.lock().ok()?.current() {
            return None;
        }
        let view = match &self.target {
            #[cfg(windows)]
            Surface::Native(desktop) => desktop.readback().await.ok()?,
            Surface::Browser(tab) => {
                let _guard = tab.gate.lock().await;
                self.check().ok()?;
                tab.sample(true).await.ok()?
            }
        };
        self.check().ok()?;
        self.mic.lock().ok()?.current().then_some(view)
    }
    fn control_field_key(&self, _args: &serde_json::Value) -> Option<blake3::Hash> {
        #[cfg(windows)]
        if let Surface::Native(screen) = &self.target {
            return screen.field_key(_args);
        }
        None
    }
    fn control_view_metadata(&self, frame: u64) -> Option<serde_json::Value> {
        match &self.target {
            #[cfg(windows)]
            Surface::Native(screen) => screen.frame_metadata(frame),
            Surface::Browser(tab) => tab.metadata(frame),
        }
    }
    fn fast_control(&self) -> bool {
        true
    }
    fn browser_surface(&self) -> bool {
        matches!(self.target, Surface::Browser(_))
    }
    fn fast_status(&self, state: fast_control::SpeechStatus) {
        if state == fast_control::SpeechStatus::Unconfirmed {
            self.mic.lock().unwrap().unconfirmed = Some(Instant::now());
            return;
        }
        if panel::permits_fast_voice(&self.desktop.app, &self.owner, Some(&self.capture_id)) {
            let _ = self
                .updates
                .send(serde_json::json!({"kind":"speech","state":state}));
        }
    }
    async fn finish_control_turn(&self) {
        self.desktop.direct.finish_fast_action().await;
    }
    fn allows_desktop_open(&self) -> bool {
        cfg!(windows)
            && !self.browser_surface()
            && self.desktop.direct.contains("desktop_automation")
    }
    fn definitions(&self) -> Vec<nexa_core::llm::ToolDefinition> {
        vec![fast_control::definition()]
    }
    async fn execute(&self, _: &str, _: &str, _: serde_json::Value) -> Result<String, String> {
        Err("Wait for a spoken request.".into())
    }
    async fn execute_for_speech(
        &self,
        call_id: &str,
        name: &str,
        args: serde_json::Value,
        speech: Option<(String, String)>,
    ) -> Result<String, String> {
        self.check()?;
        let (_, words) = speech.as_ref().ok_or(ENDED)?;
        if name != "computer_use" || !self.mic.lock().unwrap().current() {
            return Err(ENDED.into());
        }
        let intent = EditIntent::read(&args);
        let review_action = sensitive_action(words, &args);
        let draft_input = control_session::draft_input(&args);
        let gesture = args["action"].as_str().unwrap_or_default().to_owned();
        let _tab_guard = match &self.target {
            Surface::Browser(tab) => Some(tab.gate.lock().await),
            #[cfg(windows)]
            Surface::Native(_) => None,
        };
        let mut button_submit = false;
        let action = match &self.target {
            #[cfg(windows)]
            Surface::Native(screen) => {
                if gesture == "look" {
                    if let Some(wait) = args["wait_ms"].as_u64() {
                        let watch = nexa_core::browser_runtime::ForegroundInputWatch::start()
                            .map_err(|_| ENDED)?;
                        tokio::time::sleep(Duration::from_millis(wait.min(1200))).await;
                        self.check()?;
                        if watch.changed() || !self.mic.lock().unwrap().current() {
                            return Err(ENDED.into());
                        }
                    }
                    screen
                        .look(&args)
                        .map_err(|_| control_session::STALE_VIEW)?;
                    self.refresh.notify_one();
                    return Ok(control_session::INSPECTED.into());
                }
                if matches!(gesture.as_str(), "open_app" | "open_url")
                    && !self.allows_desktop_open()
                {
                    return Err("App and URL launch are disabled.".into());
                }
                let window = screen.receiver(&args).map(|w| w.0);
                let global = matches!(
                    args["key_sequence"].as_str(),
                    Some(
                        "win"
                            | "alt+tab"
                            | "volume_up"
                            | "volume_down"
                            | "volume_mute"
                            | "media_play_pause"
                    )
                );
                if window.is_none()
                    && !global
                    && !matches!(gesture.as_str(), "open_app" | "open_url")
                {
                    self.refresh.notify_one();
                    return Err(control_session::STALE_VIEW.into());
                }
                args
            }
            Surface::Browser(tab) => match tab.action(call_id, args).await {
                Ok((action, submit)) => {
                    button_submit = submit;
                    action
                }
                Err(code) => {
                    self.refresh.notify_one();
                    self.fast_status(fast_control::SpeechStatus::TargetChanged);
                    return Err(code);
                }
            },
        };
        // Native voice and text go through the same workspace guard in
        // tool dispatch. Browser-only sessions still use the native dialog.
        let review_draft = button_submit || intent == Some(EditIntent::Submit);
        if self.browser_surface() && (review_draft || review_action) {
            use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
            let (tx, rx) = tokio::sync::oneshot::channel();
            let op = action["key_sequence"].as_str().unwrap_or(&gesture);
            let request: String = words
                .chars()
                .filter(|c| !c.is_control())
                .take(160)
                .collect();
            let prompt = if review_draft {
                if request
                    .chars()
                    .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
                {
                    format!("Nexa Mode · {op}\n{request}\n\n请核对当前收件人和草稿。允许执行这一次发送操作吗？")
                } else {
                    format!("Nexa Mode · {op}\n{request}\n\nCheck the visible recipient and draft. Allow this single submission?")
                }
            } else {
                format!("Nexa Mode · {op}\n{request}\n\nThis may send, delete, overwrite or commit a transaction. Allow this single action?")
            };
            self.desktop
                .app
                .dialog()
                .message(prompt)
                .title("Confirm sensitive desktop action")
                .buttons(MessageDialogButtons::OkCancel)
                .show(move |yes| {
                    let _ = tx.send(yes);
                });
            if !tokio::time::timeout(nexa_core::approval::TOOL_APPROVAL_TIMEOUT, rx)
                .await
                .is_ok_and(|answer| answer.unwrap_or(false))
            {
                return Err("The user declined the action.".into());
            }
        }
        self.check()?;
        if !self.mic.lock().unwrap().current() {
            return Err(ENDED.into());
        }
        let desktop = &self.desktop;
        let result = desktop
            .direct
            .execute(desktop, call_id, "computer_use", action, speech)
            .await;
        self.refresh.notify_one();
        if result
            .as_deref()
            .is_ok_and(|v| v == control_session::NOT_FOUND)
        {
            return Err(control_session::NOT_FOUND.into());
        }
        let draft_written = result.is_ok() && draft_input;
        let gesture = match result.as_deref() {
            Ok(control_session::OPENED) => "opening",
            Ok(control_session::REUSED) => "activated",
            _ => gesture.as_str(),
        };
        if panel::permits_fast_voice(&desktop.app, &self.owner, Some(&self.capture_id)) {
            let _ = self
                .updates
                .send(serde_json::json!({"kind":"action","gesture":gesture,"draft":draft_written,"ok":result.is_ok()}));
        }
        self.mic.lock().unwrap().unconfirmed = result
            .as_ref()
            .err()
            .filter(|e| {
                !e.contains(control_session::STALE_VIEW)
                    && !e.contains(control_session::NOT_FOUND)
                    && !e.contains(control_session::NO_EDITOR)
            })
            .map(|_| Instant::now());
        result
            .map(|s| {
                if button_submit {
                    return control_session::BUTTON_SUBMITTED.to_owned();
                }
                if matches!(
                    s.as_str(),
                    control_session::OPENED
                        | control_session::REUSED
                        | control_session::HOVER_WITHHELD
                        | control_session::HIGHLIGHTED
                        | control_session::SUBMITTED
                        | control_session::SWITCHED
                        | control_session::TAB_SENT
                ) {
                    s
                } else {
                    "Input delivered. Observe the image for its effect.".into()
                }
            })
            .map_err(|e| {
                if e.contains(control_session::STALE_VIEW) {
                    control_session::STALE_VIEW.into()
                } else if e.contains(control_session::NO_EDITOR) {
                    control_session::NO_EDITOR.into()
                } else {
                    "Input unconfirmed. Do not repeat it.".into()
                }
            })
    }
}

#[tauri::command]
pub async fn start_fast_voice_cmd(
    app: AppHandle,
    webview: Webview,
    request: FastVoiceRequest,
    updates: tauri::ipc::JavaScriptChannelId,
) -> Result<FastVoiceReady, String> {
    main_view(&webview)?;
    {
        let (primary, profile) = panel::claim_fast_voice(
            &app,
            &request.owner,
            &request.capture_id,
            &request.conversation_id,
            request.live_view,
        )
        .ok_or(ENDED)?;
        if request.connection_id != profile.connection_id
            || request.protocol != profile.protocol
            || request.model != profile.model
            || request.instructions != profile.instructions
        {
            return Err(ENDED.into());
        }
        let updates: tauri::ipc::Channel<serde_json::Value> = updates.channel_on(webview);
        let target = Surface::select(&app, &request.conversation_id)?;
        let cid = request.conversation_id.clone();
        let account = profile.connection_id.clone();
        let instructions = profile.instructions.clone();
        if instructions.chars().count() > 4000 {
            return Err("Nexa Mode instructions must fit within 4000 characters.".into());
        }
        // Spatial decisions belong to the selected visual actor. Even
        // during opt-in live viewing, never give a transcription model
        // input authority over the desktop.
        let relay = cfg!(windows) && voice_input::supported(profile.protocol, &profile.model);
        let choice = profile.fast_model.clone();
        let (saved, mode, permission, archived, preferences, (after, prior), recognizer, actor) =
            app.state::<AppState>()
                .db_executor
                .read(move |db| {
                    let settings = db.load_app_config()?;
                    let speech = &settings.speech_to_text;
                    let recognizer = (speech.connection_id.as_deref() == Some(account.as_str())
                        && matches!(
                            (request.protocol, speech.api_style.as_str()),
                            (
                                NativeLiveProtocol::OpenAiRealtime,
                                "openai_realtime_transcription"
                            ) | (NativeLiveProtocol::QwenRealtime, "dashscope_realtime_asr")
                        ))
                    .then(|| speech.model.trim().to_owned())
                    .filter(|s| !s.is_empty());
                    Ok((
                        db.get_live_connection(&account)?,
                        db.load_computer_use_mode()?,
                        settings.tool_approval_mode,
                        db.get_conversation(&cid)?.archived_at.is_some(),
                        db.preview_chat_disclosure(instructions.trim())?.0,
                        crate::commands::panel_dialogue::snapshot(db, &cid)?,
                        recognizer,
                        if relay {
                            Some(crate::commands::agent_chat::resolve_voice_actor(
                                db,
                                &primary,
                                choice.as_ref(),
                            )?)
                        } else {
                            None
                        },
                    ))
                })
                .await
                .map_err(|e| e.to_string())?
                .value;
        if !mode.is_fast() || archived || permission == ToolApprovalMode::DenyAll {
            return Err(ENDED.into());
        }
        let native = route(saved, request.model, request.protocol)?;
        // The selected desktop model is resolved by the normal Agent turn.
        // Only an isolated tab or a transport without correlated transcripts
        // still needs the native multimodal bridge below.
        if let Some(actor) = actor {
            if request.live_view {
                let permissions = DesktopLiveTools::new(
                    &app,
                    &request.conversation_id,
                    VoiceAgentMode {
                        execution_mode: nexa_core::agent::AgentExecutionMode::Normal,
                        power_mode: Default::default(),
                        collaboration_mode: Default::default(),
                    },
                    direct::Route::Fast,
                )?;
                if !permissions.direct.contains("computer_observe") {
                    return Err("Desktop observation is disabled.".into());
                }
            }
            let listener = Arc::new(relay::Listener::new(
                app.clone(),
                request.owner,
                request.capture_id,
                request.conversation_id,
                updates,
                permission,
                recognizer,
                request.live_view,
                relay::Policy {
                    actor,
                    profile,
                    disclosed: preferences,
                },
            ));
            listener.authorize(&native.model).await?;
            return connect(
                &app,
                native,
                voice_input::options(listener.clone()),
                VoiceHost::Listener(listener),
            )
            .await;
        }
        let mut desktop = DesktopLiveTools::new(
            &app,
            &request.conversation_id,
            VoiceAgentMode {
                execution_mode: nexa_core::agent::AgentExecutionMode::Normal,
                power_mode: Default::default(),
                collaboration_mode: Default::default(),
            },
            direct::Route::Fast,
        )?;
        let permitted = match &target {
            #[cfg(windows)]
            Surface::Native(screen) => {
                desktop.direct.camera = Some(screen.clone());
                desktop.direct.contains("computer_observe")
                    && desktop.direct.contains("computer_control")
            }
            Surface::Browser(tab) => {
                desktop.browser_scope = Some(tab.owner_conversation().to_owned());
                desktop.direct.contains("browser_session")
            }
        };
        if !permitted {
            return Err("Computer Use is disabled.".into());
        }
        let app_name = target.app_name().to_owned();
        desktop
            .direct
            .dialogue_after
            .store(after, Ordering::Release);
        let host = Arc::new(Host {
            prior,
            refresh: Default::default(),
            published: tokio::sync::watch::channel(None).0,
            stale_notice: AtomicBool::new(false),
            updates,
            desktop,
            permission,
            owner: request.owner,
            target,
            capture_id: request.capture_id,
            mic: Arc::default(),
        });
        // The panel's display update and this command use separate IPC calls.
        // Accept only the matching microphone gesture, including after a slow dialog.
        for _ in 0..16 {
            if panel::permits_fast_voice(&app, &host.owner, Some(&host.capture_id)) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        host.check()?;
        // Sharing all displays is a separate, session-scoped choice, even
        // when ordinary tool approvals are set to Allow All.
        {
            use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
            let (tx, rx) = tokio::sync::oneshot::channel();
            let scope = match &host.target {
                #[cfg(windows)]
                Surface::Native(_) => "the entire Windows desktop, including all displays and visible apps, even when you switch windows",
                Surface::Browser(_) => "the selected Nexa Browser tab",
            };
            let disclosure=match &host.target {
                #[cfg(windows)]
                Surface::Native(_) => format!("允许 {} 在本次会话中持续接收麦克风音频、所有显示器的桌面画面和最近最多五轮对话，并直接执行电脑操作吗？切换应用后仍会共享，可能产生模型费用。操作仍受现有权限与审批约束。按停止即可结束共享。\n\nAllow the same model to receive microphone audio, images of {} and up to five recent exchanges, and control the desktop directly? Model usage may incur charges. Existing approval rules apply. Stop ends sharing.", native.model, scope),
                Surface::Browser(_)=>format!("Allow {} to receive microphone audio, images of {} and up to five recent exchanges from this bar until Nexa Mode stops? Input still follows your approval settings.",native.model,scope),
            };
            app.dialog()
                .message(disclosure)
                .title("Nexa Mode")
                .buttons(MessageDialogButtons::OkCancel)
                .show(move |allow| {
                    let _ = tx.send(allow);
                });
            if !rx.await.unwrap_or(false) {
                return Err(ENDED.into());
            }
        }
        host.check()?;
        #[cfg(windows)]
        let _ = tauri::async_runtime::spawn_blocking(
            nexa_core::tools::computer_use_tool::restore_fast_panel_focus,
        )
        .await;
        if matches!(host.target, Surface::Browser(_)) {
            app.get_webview_window("main")
                .ok_or(ENDED)?
                .set_focus()
                .map_err(|e| e.to_string())?;
        }
        let mut options = fast_control::options(host.clone());
        options.purpose = preferences;
        connect(&app, native, options, VoiceHost::Direct(host, app_name)).await
    }
}

enum VoiceHost {
    Listener(Arc<relay::Listener>),
    Direct(Arc<Host>, String),
}

async fn connect(
    app: &AppHandle,
    native: NativeLiveConfig,
    options: LiveOptions,
    host: VoiceHost,
) -> Result<FastVoiceReady, String> {
    let (mic, relay, app_name, owner, capture) = match &host {
        VoiceHost::Listener(h) => (
            h.mic.clone(),
            Some(h.clone()),
            "Windows desktop".to_string(),
            h.owner.clone(),
            h.capture.clone(),
        ),
        VoiceHost::Direct(h, name) => (
            h.mic.clone(),
            None,
            name.clone(),
            h.owner.clone(),
            h.capture_id.clone(),
        ),
    };
    let text_input = relay.is_some();
    let sharing = relay.as_ref().is_none_or(|listener| listener.live_view);
    let live = app.state::<LiveState>().inner().clone();
    let manager = live.manager.clone();
    let connecting_since = Instant::now();
    let opened = {
        let mut active = live.fast.lock().unwrap();
        if !panel::permits_fast_voice(app, &owner, Some(&capture)) {
            return Err(ENDED.into());
        }
        if active.is_some() {
            return Err("Nexa Mode voice control is already active.".into());
        }
        let opened = manager.start(OWNER, LiveRoute::Native(native), options)?;
        *active = Some(Active {
            id: opened.id.clone(),
            mic,
            relay,
            owner,
            capture,
        });
        opened
    };
    let id = opened.id.clone();
    let task = manager.clone();
    tauri::async_runtime::spawn(async move {
        let result = match host {
            VoiceHost::Listener(h) => {
                let result = h.watch(&task, &id, connecting_since).await;
                h.close();
                result
            }
            VoiceHost::Direct(h, _) => h.watch(&task, &id).await,
        };
        if let Err(reason) = result {
            task.fail(OWNER, &id, &reason);
        }
        let mut active = live.fast.lock().unwrap();
        if active.as_ref().is_some_and(|link| link.id == id) {
            *active = None;
        }
    });
    let mut pending = PendingLiveStart {
        manager: manager.clone(),
        owner: OWNER.into(),
        id: opened.id.clone(),
        armed: true,
    };
    loop {
        let view = manager.snapshot(OWNER, &opened.id)?;
        if view.phase.is_terminal() || view.phase == LivePhase::Stopping {
            return Err(view.error.unwrap_or_else(|| ENDED.into()));
        }
        if text_input || view.phase != LivePhase::Connecting {
            pending.armed = false;
            return Ok(FastVoiceReady {
                id: opened.id,
                sample_rate: opened.sample_rate,
                text_input: text_input || opened.text_input,
                shared_agent: text_input,
                sharing,
                app_name,
            });
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

#[tauri::command]
pub fn dismiss_fast_voice_offer_cmd(
    app: AppHandle,
    webview: Webview,
    session_id: String,
    ticket: String,
) -> Result<bool, String> {
    main_view(&webview)?;
    let listener = app
        .state::<LiveState>()
        .fast
        .lock()
        .unwrap()
        .as_ref()
        .filter(|binding| binding.id == session_id)
        .and_then(|binding| binding.relay.clone());
    Ok(listener.is_some_and(|listener| listener.dismiss_offer(&ticket)))
}

#[tauri::command]
pub async fn fast_voice_text_cmd(
    app: AppHandle,
    webview: Webview,
    session_id: String,
    text: String,
) -> Result<(), String> {
    main_view(&webview)?;
    let live = app.state::<LiveState>();
    let relay = live
        .fast
        .lock()
        .unwrap()
        .as_ref()
        .filter(|binding| {
            binding.id == session_id
                && binding.mic.lock().unwrap().current()
                && panel::consume_voice_text(&app, &binding.owner, &binding.capture, &text)
        })
        .ok_or(ENDED)?
        .relay
        .clone();
    if let Some(listener) = relay {
        let cutoff = live.manager.interrupt_voice_input(OWNER, &session_id)?;
        return listener.typed(cutoff, text);
    }
    let (text, _) = app
        .state::<AppState>()
        .db_executor
        .read(move |db| db.preview_chat_disclosure(&text))
        .await
        .map_err(|_| "Unable to apply the chat privacy settings")?
        .value;
    #[cfg(windows)]
    let _ = tauri::async_runtime::spawn_blocking(
        nexa_core::tools::computer_use_tool::restore_fast_panel_focus,
    )
    .await;
    live.manager.text(OWNER, &session_id, text).await
}

#[tauri::command]
pub async fn fast_voice_audio_cmd(
    app: AppHandle,
    webview: Webview,
    request: tauri::ipc::Request<'_>,
) -> Result<&'static str, String> {
    main_view(&webview)?;
    // WebRTC supplies echo-cancelled microphone PCM. System output level
    // says nothing about who is speaking. Never await a speaker probe here.
    let (id, pcm) = pcm_request(request)?;
    let live = app.state::<LiveState>();
    let status = {
        let active = live.fast.lock().unwrap();
        let Some(link) = active.as_ref().filter(|link| {
            link.id == id && panel::permits_fast_voice(&app, &link.owner, Some(&link.capture))
        }) else {
            return Err(live
                .manager
                .snapshot(OWNER, &id)?
                .error
                .unwrap_or_else(|| ENDED.into()));
        };
        let mut mic = link.mic.lock().unwrap();
        mic.latest = Some(Instant::now());
        if mic
            .unconfirmed
            .is_some_and(|at| at.elapsed() < Duration::from_secs(3))
        {
            "unconfirmed"
        } else {
            "listening"
        }
    };
    if let Err(error) = live.manager.audio(OWNER, &id, pcm) {
        return Err(live.manager.snapshot(OWNER, &id)?.error.unwrap_or(error));
    }
    Ok(status)
}

#[tauri::command]
pub async fn stop_fast_voice_cmd(
    app: AppHandle,
    webview: Webview,
    session_id: String,
) -> Result<(), String> {
    main_view(&webview)?;
    let live = app.state::<LiveState>();
    // Reopening immediately after Stop must not wait for the old sampler
    // tick. A delayed stop can only retire the session it was issued for.
    let retired = {
        let mut active = live.fast.lock().unwrap();
        if active.as_ref().is_some_and(|link| link.id == session_id) {
            active.take()
        } else {
            None
        }
    };
    if let Some(link) = retired {
        if let Some(listener) = link.relay {
            listener.close();
        }
    }
    live.manager.stop(OWNER, &session_id).await.map(|_| ())
}
