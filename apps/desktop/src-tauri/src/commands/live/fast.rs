//! Desktop-only Fast input. This owner has no public frame ingress, chat
//! archive, voice playback, task delegation, or background continuation.
use super::*;
use crate::desktop_control_status::panel;
use nexa_core::approval::ToolApprovalMode;
use nexa_core::live_analysis::control_session;
#[cfg(windows)]
use nexa_core::tools::computer_use_tool::fast_live::{Desktop, FrameHints};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VoicePath {
    SharedAgent,
    Native,
}

impl VoicePath {
    // A microphone-only gesture keeps the existing transcript handoff. A
    // visual gesture prefers the same realtime socket for audio and images.
    // If the transport has no correlated ASR (e.g. Gemini), the native path
    // still requires its own explicit screen-sharing consent before connect.
    fn select(live_view: bool, correlated_asr: bool, frames: bool) -> Result<Self, String> {
        if correlated_asr && (!live_view || !frames) {
            Ok(Self::SharedAgent)
        } else if frames {
            Ok(Self::Native)
        } else {
            Err("This realtime model cannot receive desktop images.".into())
        }
    }
}

fn route(
    config: DbAgentConfig,
    model: String,
    protocol: NativeLiveProtocol,
    live_view: bool,
    desktop: bool,
) -> Result<(NativeLiveConfig, VoicePath), String> {
    let available = connection(&config);
    if available.external_agent
        || !available
            .duplex_models
            .get(&protocol)
            .is_some_and(|models| models.contains(&model.as_str()))
        || !protocol.supports_function_tools(&model)
        || protocol.is_voice_only(&model)
        || (protocol == NativeLiveProtocol::OpenRouterRealtime
            && !voice_input::supported(protocol, &model))
    {
        return Err(
            "Choose a visual realtime model with native tools in Nexa Mode settings.".into(),
        );
    }
    // The connection's default chat model and the pinned text agent can
    // differ from the realtime model. Neither grants it frame access.
    let path = VoicePath::select(
        live_view,
        desktop && voice_input::supported(protocol, &model),
        protocol.supports_frame_input(&model),
    )?;
    let native = NativeLiveConfig {
        model,
        protocol,
        api_key: config.api_key,
        base_url: protocol.connection_endpoint(config.base_url.as_deref(), None)?,
    };
    Ok((native, path))
}

fn input_recognizer(
    speech: &nexa_core::app_settings::SpeechToTextConfig,
    account: &str,
    protocol: NativeLiveProtocol,
) -> Option<String> {
    // Omni only accepts its built-in transcriber, even if a separate ASR
    // model has been selected under the same Model Studio connection.
    (speech.connection_id.as_deref() == Some(account)
        && protocol == NativeLiveProtocol::OpenAiRealtime
        && speech.api_style == "openai_realtime_transcription")
        .then(|| speech.model.trim().to_owned())
        .filter(|s| !s.is_empty())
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

#[cfg(windows)]
#[derive(Default)]
enum ReadbackHints {
    #[default]
    Off,
    Requested,
    Ready(Box<FrameHints>),
}

#[cfg(windows)]
impl ReadbackHints {
    fn for_look(args: &serde_json::Value) -> Self {
        if args["action"] == "look" && args["view"] == "active" {
            Self::Requested
        } else {
            Self::Off
        }
    }
    fn take_request(&mut self) -> bool {
        matches!(std::mem::take(self), Self::Requested)
    }
}

// Only the next matching readback can establish a Start transition. Neither
// an accepted key nor a change of pixels grants permission to type.
#[cfg(windows)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum StartStep {
    #[default]
    Off,
    Win,
    SearchKey,
    StartClick,
    Query,
    Inspect,
    Probe,
}

#[cfg(windows)]
#[derive(Default)]
struct StartNavigation {
    pending: Option<(StartStep, u64)>,
    active: bool,
    typed: bool,
    frame: u64,
    source: u64,
    key_sent: bool,
    search_revealed: bool,
    surface: Option<&'static str>,
    ready: bool,
    transition: bool,
}

#[cfg(windows)]
impl StartNavigation {
    fn plan(&self, args: &serde_json::Value) -> Result<StartStep, &'static str> {
        use StartStep::*;
        let action = args["action"].as_str().unwrap_or_default();
        let key = args["key_sequence"].as_str().unwrap_or_default();
        if matches!(action, "open_app" | "open_url") {
            return Err("Use visible Start or the browser address bar. No input sent.");
        }
        if action == "press" && !fast_control::desktop_shortcut_allowed(key) {
            return Err("Unsupported desktop shortcut. No input sent.");
        }
        if action == "look" {
            return Ok(if self.active { Inspect } else { Probe });
        }
        if !self.active {
            return match (action, key) {
                ("press", "win") => Ok(Win),
                ("press", "win+s") => Err(control_session::STALE_VIEW),
                ("click", _) => Ok(Probe),
                _ => Ok(Off),
            };
        }
        if args["frame"].as_u64() != Some(self.frame) || self.surface.is_none() {
            return Err(control_session::STALE_VIEW);
        }
        match (action, key) {
            ("press", "escape" | "esc") => Ok(Probe),
            ("press", "win+s") if !self.search_revealed && (self.surface == Some("start")
                || (self.surface==Some("search") && !self.ready && !self.typed && self.key_sent && self.transition)) => Ok(SearchKey),
            ("highlight" | "move" | "scroll", _) => Ok(Inspect),
            ("click", _)
                if args["text"].is_null()
                    && args["intent"].is_null()
                    && args["modifiers"].is_null()
                    && args["button"].as_str().unwrap_or("left") == "left"
                    && args["click_count"].as_u64().unwrap_or(1) == 1 =>
            {
                Ok(if self.surface == Some("start") { StartClick } else { Probe })
            }
            ("type", _)
                if self.surface == Some("search")
                    && self.ready
                    && !self.typed
                    && args["submit"] != true
                    && args["intent"].is_null()
                    && args["text"].as_str().is_some_and(|s| {
                        !s.trim().is_empty()
                            && s.chars().count() <= 100
                            && !s.chars().any(char::is_control)
                            && !s.contains(['\\', '/', ':', '|', ';', '"', '<', '>'])
                    }) => Ok(Query),
            _ => Err("Inspect Start or Search. Type only in verified Search, then click a visible result. No input sent."),
        }
    }

    fn delivered(&mut self, step: StartStep, frame: u64) {
        self.pending = (step != StartStep::Off).then_some((step, frame));
    }

    fn observed(
        &mut self,
        frame: u64,
        surface: Option<&'static str>,
        ready: bool,
        app_visible: bool,
    ) {
        use StartStep::*;
        let Some((step, source)) = self.pending.take() else {
            return;
        };
        self.frame = frame;
        self.source = source;
        self.key_sent = matches!(step, Win | SearchKey);
        self.search_revealed = step == SearchKey || (self.search_revealed && step != Win);
        self.surface = surface.filter(|kind| frame > source && matches!(*kind, "start" | "search"));
        self.ready = self.surface == Some("search") && ready;
        // A delayed app launch can finish between the result click and
        // the next look. Only a newer, verified app view ends that wait.
        self.active = self.surface.is_some()
            || matches!(step, Win | SearchKey | Query)
            || (step == Inspect && !(app_visible && frame > source));
        self.typed = self.active && (step == Query || self.typed);
        self.transition = source != 0
            && matches!(
                (step, self.surface),
                (Win, Some("start" | "search")) | (SearchKey | StartClick, Some("search"))
            );
    }

    fn annotate(&self, frame: u64, metadata: &mut serde_json::Value) {
        if self.frame == frame && self.active && metadata["frame"] == frame {
            metadata["startSurface"] = serde_json::json!(self.surface);
            metadata["startSearchReady"] = serde_json::json!(self.ready);
            metadata["startKeySent"] = serde_json::json!(self.key_sent);
            metadata["startTransitionVerified"] = serde_json::json!(
                self.transition
                    && metadata["inputEpochMatched"] == true
                    && metadata["sameView"] == true
                    && metadata["baselineFrame"] == self.source
            );
        }
    }
}

struct Host {
    prior: Vec<(String, String)>,
    recognizer: Option<String>,
    updates: tauri::ipc::Channel<serde_json::Value>,
    desktop: DesktopLiveTools,
    permission: ToolApprovalMode,
    owner: String,
    capture_id: String,
    target: Surface,
    #[cfg(windows)]
    readback_hints: Mutex<ReadbackHints>,
    #[cfg(windows)]
    start_navigation: Mutex<StartNavigation>,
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
        let repeat = NativeLiveProtocol::GeminiLive
            .uses_live_interactions(&manager.snapshot(OWNER, id)?.model);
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
                    let Some((number, captured)) = w.publish_sample(&jpeg) else {
                        continue;
                    };
                    manager.captured_desktop_frame(OWNER, id, number, &jpeg, captured)?;
                }
                Surface::Browser(_) => manager.captured_desktop_frame(
                    OWNER,
                    id,
                    tab_number.ok_or(ENDED)?,
                    &jpeg,
                    now,
                )?,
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
    fn input_recognizer(&self) -> Option<&str> {
        self.recognizer.as_deref()
    }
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
            Surface::Native(desktop) => {
                // Consume before awaiting so a failed/cancelled readback
                // cannot add a UIA lookup to the next gesture.
                let probe = self
                    .readback_hints
                    .lock()
                    .is_ok_and(|mut pending| pending.take_request());
                let view = desktop.readback().await.ok()?;
                let pending = self.start_navigation.lock().ok()?.pending;
                if let Some((step, _)) = pending {
                    let screen = desktop.clone();
                    let frame = view.number;
                    let (surface, ready, app_visible) = tokio::task::spawn_blocking(move || {
                        let surface = screen.start_surface(frame);
                        (
                            surface,
                            surface == Some("search") && screen.start_search_ready(frame),
                            step == StartStep::Inspect
                                && surface.is_none()
                                && screen.non_shell_foreground(frame),
                        )
                    })
                    .await
                    .ok()?;
                    self.start_navigation
                        .lock()
                        .ok()?
                        .observed(frame, surface, ready, app_visible);
                }
                if probe {
                    self.check().ok()?;
                    if !self.mic.lock().ok()?.current() {
                        return None;
                    }
                    let db = self.desktop.app.state::<AppState>().db.clone();
                    let hints = desktop.probe_control_hints(view.number, &db).await;
                    if let Ok(mut pending) = self.readback_hints.lock() {
                        *pending = ReadbackHints::Ready(Box::new(hints));
                    }
                }
                view
            }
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
            Surface::Native(screen) => {
                let hints = self
                    .readback_hints
                    .lock()
                    .ok()
                    .map(|mut h| std::mem::take(&mut *h));
                let mut metadata = match hints {
                    Some(ReadbackHints::Ready(hints)) => screen.observation_metadata(frame, *hints),
                    _ => screen.frame_metadata(frame),
                }?;
                self.start_navigation
                    .lock()
                    .ok()?
                    .annotate(frame, &mut metadata);
                Some(metadata)
            }
            Surface::Browser(tab) => tab.metadata(frame),
        }
    }
    fn fast_control(&self) -> bool {
        true
    }
    fn browser_surface(&self) -> bool {
        matches!(self.target, Surface::Browser(_))
    }
    fn allows_desktop_open(&self) -> bool {
        !self.browser_surface()
            && self.permission != ToolApprovalMode::DenyAll
            && !self.desktop.mode.execution_mode.is_plan()
            && self.desktop.direct.contains("desktop_automation")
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
        #[cfg(windows)]
        if let Ok(mut navigation) = self.start_navigation.lock() {
            *navigation = StartNavigation::default();
        }
        #[cfg(windows)]
        if let Ok(mut pending) = self.readback_hints.lock() {
            *pending = ReadbackHints::Off;
        }
        self.desktop.direct.finish_fast_action().await;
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
        if speech.is_none() || name != "computer_use" || !self.mic.lock().unwrap().current() {
            return Err(ENDED.into());
        }
        let draft_input = control_session::draft_input(&args);
        let gesture = args["action"].as_str().unwrap_or_default().to_owned();
        let _tab_guard = match &self.target {
            Surface::Browser(tab) => Some(tab.gate.lock().await),
            #[cfg(windows)]
            Surface::Native(_) => None,
        };
        let mut button_submit = false;
        #[cfg(windows)]
        let mut start = None;
        let action = match &self.target {
            #[cfg(windows)]
            Surface::Native(screen) => {
                let step = self
                    .start_navigation
                    .lock()
                    .map_err(|_| ENDED)?
                    .plan(&args)?;
                let frame = args["frame"].as_u64().unwrap_or(0);
                if let Ok(mut pending) = self.readback_hints.lock() {
                    *pending = ReadbackHints::Off;
                }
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
                    if let Ok(mut pending) = self.readback_hints.lock() {
                        *pending = ReadbackHints::for_look(&args);
                    }
                    self.start_navigation
                        .lock()
                        .map_err(|_| ENDED)?
                        .delivered(step, frame);
                    self.refresh.notify_one();
                    return Ok(control_session::INSPECTED.into());
                }
                start = Some((step, frame));
                let window = screen.receiver(&args).map(|w| w.0);
                let global = gesture == "switch_app"
                    || matches!(
                        args["key_sequence"].as_str(),
                        Some(
                            "win"
                                | "win+s"
                                | "win+t"
                                | "win+n"
                                | "alt+tab"
                                | "volume_up"
                                | "volume_down"
                                | "volume_mute"
                                | "media_play_pause"
                        )
                    );
                if window.is_none() && !global {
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
        // The same Nexa Mode dispatch policy covers the browser and desktop.
        // Tab ownership and the microphone can change during action resolution.
        self.check()?;
        if !self.mic.lock().unwrap().current() {
            return Err(ENDED.into());
        }
        let desktop = &self.desktop;
        let result = desktop
            .direct
            .execute(desktop, call_id, "computer_use", action, speech)
            .await;
        #[cfg(windows)]
        if result.is_ok() {
            if let Some((step, frame)) = start {
                self.start_navigation
                    .lock()
                    .map_err(|_| ENDED)?
                    .delivered(step, frame);
            }
        }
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
                    && e.as_str() != control_session::DESKTOP_BLOCKED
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
                        | control_session::INSPECTED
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
                if e == control_session::DESKTOP_BLOCKED {
                    control_session::DESKTOP_BLOCKED.into()
                } else if e.contains(control_session::STALE_VIEW) {
                    control_session::STALE_VIEW.into()
                } else if e.contains(control_session::NOT_FOUND) {
                    control_session::NOT_FOUND.into()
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
        let cid = request.conversation_id.clone();
        let account = profile.connection_id.clone();
        let instructions = profile.instructions.clone();
        if instructions.chars().count() > 4000 {
            return Err("Nexa Mode instructions must fit within 4000 characters.".into());
        }
        let choice = profile.fast_model.clone();
        let primary_id = primary.clone();
        let (native, mode, permission, archived, preferences, (after, prior), recognizer, actor) =
            app.state::<AppState>()
                .db_executor
                .read(move |db| {
                    let settings = db.load_app_config()?;
                    let (native, path) = route(
                        db.get_live_connection(&account)?,
                        request.model,
                        request.protocol,
                        request.live_view,
                        cfg!(windows),
                    )
                    .map_err(nexa_core::error::CoreError::InvalidInput)?;
                    let recognizer =
                        input_recognizer(&settings.speech_to_text, &account, native.protocol);
                    Ok((
                        native,
                        db.load_computer_use_mode()?,
                        settings.tool_approval_mode,
                        db.get_conversation(&cid)?.archived_at.is_some(),
                        db.preview_chat_disclosure(instructions.trim())?.0,
                        crate::commands::panel_dialogue::snapshot(db, &cid)?,
                        recognizer,
                        if path == VoicePath::SharedAgent {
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
        // Only one host owns the microphone and desktop for the session.
        // The transcript path never publishes a frame to the speech socket.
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
                    primary_id,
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
        let target = Surface::select(&app, &request.conversation_id)?;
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
            recognizer,
            #[cfg(windows)]
            readback_hints: Default::default(),
            #[cfg(windows)]
            start_navigation: Default::default(),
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
                Surface::Native(_) => format!("允许实时模型 {} 在本次会话中接收麦克风音频、所有显示器的桌面画面和最近最多五轮对话，并直接操作电脑吗？切换应用后仍会共享，画面仅发给该实时模型。发送或提交也不会逐次确认。使用模型可能产生费用。按停止即可结束共享。\n\nAllow this realtime model to receive microphone audio, images of {} and up to five recent exchanges, and control the desktop without per-action prompts, including submissions? Only this model receives screen images. Model usage may incur charges. Stop ends sharing.", native.model, scope),
                Surface::Browser(_)=>format!("Allow {} to receive microphone audio, images of {} and up to five recent exchanges from this bar and control the tab without per-action prompts, including submissions? Stop ends sharing.",native.model,scope),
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
        let result = tokio::select! {
            result = async {
                match &host {
                    VoiceHost::Listener(h) => h.watch(&task, &id, connecting_since).await,
                    VoiceHost::Direct(h, _) => h.watch(&task, &id).await,
                }
            } => result,
            _ = nexa_core::tools::computer_use_tool::wait_for_desktop_stop_gesture() => {
                if let Some(active)=live.fast.lock().unwrap().as_ref().filter(|a| a.id==id) {
                    active.mic.lock().unwrap().latest=None;
                }
                if let VoiceHost::Listener(h)=&host { h.close(); }
                let _=task.stop(OWNER,&id).await;
                Ok(())
            },
        };
        if let VoiceHost::Listener(h) = &host {
            h.close();
        }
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
        // Fence any capture still in the compositor while stop retires the
        // manager session. No subsequent audio packet can renew this lease.
        link.mic.lock().unwrap().latest = None;
        if let Some(listener) = link.relay {
            listener.close();
        }
    }
    live.manager.stop(OWNER, &session_id).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use NativeLiveProtocol::{GeminiLive, OpenAiRealtime, QwenAudioLive, QwenRealtime};

    fn saved(provider: &str) -> DbAgentConfig {
        let base = (provider == "alibaba_model_studio")
            .then_some("https://workspace.cn-beijing.maas.aliyuncs.com/compatible-mode/v1");
        serde_json::from_value(serde_json::json!({
            "id":"voice", "name":"Voice", "provider":provider, "model":"text-only",
            "apiKey":"fixture", "isDefault":false, "createdAt":"", "updatedAt":"",
            "baseUrl":base
        }))
        .unwrap()
    }

    #[test]
    fn desktop_sharing_uses_the_selected_realtime_model_independently_of_chat() {
        for (provider, protocol, model) in [
            ("open_ai", OpenAiRealtime, "gpt-realtime-2.1"),
            (
                "alibaba_model_studio",
                QwenRealtime,
                "qwen3.8-omni-flash-realtime",
            ),
        ] {
            let (native, path) =
                route(saved(provider), model.into(), protocol, true, true).unwrap();
            assert_eq!(path, VoicePath::Native);
            assert_eq!(native.protocol, protocol);
            assert_eq!(native.model, model);
            assert_eq!(native.api_key, "fixture");
            let (_, mic) = route(saved(provider), model.into(), protocol, false, true).unwrap();
            assert_eq!(mic, VoicePath::SharedAgent);
        }
    }

    #[test]
    fn native_session_requires_a_verified_visual_transport() {
        let (_, path) = route(
            saved("google"),
            "gemini-3.8-live".into(),
            GeminiLive,
            true,
            true,
        )
        .unwrap();
        assert_eq!(path, VoicePath::Native);
        // The browser-only host does not expose the Windows actor.
        let (_, tab) = route(
            saved("open_ai"),
            "gpt-realtime".into(),
            OpenAiRealtime,
            false,
            false,
        )
        .unwrap();
        assert_eq!(tab, VoicePath::Native);
        assert_eq!(
            VoicePath::select(true, true, false),
            Ok(VoicePath::SharedAgent)
        );
        assert!(VoicePath::select(true, false, false).is_err());
    }

    #[test]
    fn invalid_models_and_foreign_authorities_never_gain_a_visual_route() {
        for (provider, protocol, model) in [
            ("open_ai", OpenAiRealtime, "gpt-live-1.1"),
            ("open_ai", OpenAiRealtime, "gpt-realtime-translate"),
            ("open_ai", OpenAiRealtime, "gpt-realtime-unknown"),
            ("open_ai", QwenRealtime, "qwen3.5-omni-plus-realtime"),
            (
                "alibaba_model_studio",
                QwenRealtime,
                "qwen-audio-3.1-realtime-plus",
            ),
            (
                "alibaba_model_studio",
                QwenAudioLive,
                "qwen-audio-4.0-realtime-preview",
            ),
        ] {
            assert!(
                route(saved(provider), model.into(), protocol, true, true).is_err(),
                "{model}"
            );
        }
        let mut config = saved("open_ai");
        config.api_key.clear();
        assert!(route(config, "gpt-realtime".into(), OpenAiRealtime, true, true).is_err());
        let mut config = saved("alibaba_model_studio");
        config.base_url = Some("https://dashscope.aliyuncs.com/compatible-mode/v1".into());
        assert!(route(
            config,
            "qwen3.8-omni-flash-realtime".into(),
            QwenRealtime,
            true,
            true
        )
        .is_err());
    }

    #[test]
    fn recognition_override_is_bound_to_account_and_protocol() {
        let mut speech = nexa_core::app_settings::SpeechToTextConfig {
            connection_id: Some("voice".into()),
            api_style: "openai_realtime_transcription".into(),
            model: " selected-asr ".into(),
            ..Default::default()
        };
        assert_eq!(
            input_recognizer(&speech, "voice", OpenAiRealtime).as_deref(),
            Some("selected-asr")
        );
        assert_eq!(input_recognizer(&speech, "other", OpenAiRealtime), None);
        assert_eq!(input_recognizer(&speech, "voice", QwenRealtime), None);
        speech.api_style = "dashscope_realtime_asr".into();
        assert_eq!(input_recognizer(&speech, "voice", QwenRealtime), None);
        assert_eq!(input_recognizer(&speech, "voice", GeminiLive), None);
        speech.api_style = "openai_realtime_transcription".into();
        speech.model = " ".into();
        assert_eq!(input_recognizer(&speech, "voice", OpenAiRealtime), None);
    }

    #[cfg(windows)]
    #[test]
    fn native_start_search_requires_fresh_verified_surfaces_and_one_visible_result_click() {
        use serde_json::json;
        let mut nav = StartNavigation::default();
        for blocked in [
            json!({"action":"open_app","app":"Editor"}),
            json!({"action":"open_url","url":"https://example.org"}),
            json!({"action":"press","key_sequence":"win+r","frame":1}),
            json!({"action":"press","key_sequence":"win+s","frame":1}),
        ] {
            assert!(nav.plan(&blocked).is_err(), "{blocked}");
        }
        let win = json!({"action":"press","key_sequence":"win","frame":1});
        assert_eq!(nav.plan(&win), Ok(StartStep::Win));
        nav.delivered(StartStep::Win, 1);
        nav.observed(2, Some("start"), false, false);
        let mut meta =
            json!({"frame":2,"baselineFrame":1,"inputEpochMatched":true,"sameView":true});
        nav.annotate(2, &mut meta);
        assert_eq!(meta["startTransitionVerified"], true);
        assert_eq!(meta["startSurface"], "start");
        assert_eq!(meta["startKeySent"], true);
        meta["inputEpochMatched"] = json!(false);
        nav.annotate(2, &mut meta);
        assert_eq!(meta["startTransitionVerified"], false);
        assert!(nav.plan(&win).is_err());
        assert!(nav
            .plan(&json!({"action":"type","text":"Editor","frame":2}))
            .is_err());
        let search = json!({"action":"press","key_sequence":"win+s","frame":2});
        assert_eq!(nav.plan(&search), Ok(StartStep::SearchKey));
        nav.delivered(StartStep::SearchKey, 2);
        nav.observed(3, Some("search"), false, false);
        let mut query = json!({"action":"type","text":"Editor","frame":3});
        assert!(nav.plan(&query).is_err());
        nav.delivered(StartStep::Inspect, 3);
        nav.observed(4, Some("search"), true, false);
        assert!(nav.plan(&query).is_err());
        query["frame"] = json!(4);
        assert_eq!(nav.plan(&query), Ok(StartStep::Query));
        for args in [
            json!({"action":"type","text":"Editor","frame":4,"submit":true}),
            json!({"action":"type","text":"Editor\n","frame":4}),
            json!({"action":"click","text":"Editor","frame":4}),
            json!({"action":"press","key_sequence":"enter","frame":4}),
        ] {
            assert!(nav.plan(&args).is_err(), "{args}");
        }
        nav.delivered(StartStep::Query, 4);
        nav.observed(5, Some("search"), true, false);
        query["frame"] = json!(5);
        assert!(nav.plan(&query).is_err());
        let icon = json!({"action":"click","x":300,"y":250,"frame":5});
        assert_eq!(nav.plan(&icon), Ok(StartStep::Probe));
        nav.delivered(StartStep::Probe, 5);
        nav.observed(6, Some("search"), false, false);
        nav.delivered(StartStep::Inspect, 6);
        nav.observed(7, None, false, false);
        assert!(nav.active);
        nav.delivered(StartStep::Inspect, 7);
        nav.observed(8, None, false, true);
        assert_eq!(
            nav.plan(&json!({"action":"press","key_sequence":"ctrl+l","frame":8})),
            Ok(StartStep::Off)
        );
    }

    #[cfg(windows)]
    #[test]
    fn start_click_transition_never_attests_to_unrelated_foreground_or_old_frame() {
        use serde_json::json;
        for (frame, target, verified) in [
            (11, Some("search"), true),
            (11, Some("start"), false),
            (11, None, false),
            (10, Some("search"), false),
        ] {
            let mut nav = StartNavigation::default();
            nav.delivered(StartStep::Win, 9);
            nav.observed(10, Some("start"), false, false);
            let click = json!({"action":"click","frame":10,"x":60,"y":20});
            let step = nav.plan(&click).unwrap();
            assert_eq!(step, StartStep::StartClick);
            nav.delivered(step, 10);
            nav.observed(frame, target, true, false);
            assert_eq!(nav.transition, verified);
            let mut unrelated = json!({"frame":23});
            nav.annotate(23, &mut unrelated);
            assert!(unrelated.get("startSurface").is_none());
        }
    }

    #[cfg(windows)]
    #[test]
    fn control_hints_are_single_use_and_only_for_explicit_active_look() {
        use serde_json::json;
        let mut active = ReadbackHints::for_look(&json!({"action":"look","view":"active"}));
        assert!(active.take_request());
        assert!(!active.take_request());
        for args in [
            json!({"action":"look"}),
            json!({"action":"look","view":"desktop"}),
            json!({"action":"look","view":"detail"}),
            json!({"action":"click","view":"active"}),
            json!({"action":"type"}),
        ] {
            assert!(!ReadbackHints::for_look(&args).take_request());
        }
    }
}
