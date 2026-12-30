//! A user-opened editor shares the non-activating Stop window. Its main
//! webview owns the existing chat and live transport. This window has no
//! database, provider credentials, screen stream or independent executor.
use super::{owns_view, publish_status, DesktopControlStatusState, WINDOW_LABEL};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use tauri::{
    ipc::Channel, AppHandle, Emitter, EventTarget, Manager, PhysicalPosition, PhysicalRect,
    PhysicalSize, Webview, WebviewWindow,
};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PanelLayout {
    #[default]
    Idle,
    Listening,
    Expanded,
    Review,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelView {
    owner: String,
    revision: u64,
    pub(super) collapsed: bool,
    // Plain display data only. The main view supplies no HTML or raw media.
    data: Value,
    // The status renderer measures its own content, including menus and local
    // error messages. A streamed chat update cannot reset the measured size.
    #[serde(skip)]
    layout: PanelLayout,
    #[serde(skip)]
    height: Option<u16>,
    #[serde(skip)]
    width: Option<u16>,
}

#[tauri::command]
pub fn computer_use_bar_enabled_cmd(app: AppHandle) -> bool {
    app.state::<crate::commands::AppState>()
        .db
        .load_computer_use_mode()
        .is_ok_and(|mode| mode.is_fast())
}

#[tauri::command]
pub async fn computer_use_action_pace_cmd(
    app: AppHandle,
    webview: Webview,
    pace: Option<nexa_core::tools::computer_use_tool::pacing::DesktopActionPace>,
) -> Result<nexa_core::tools::computer_use_tool::pacing::DesktopActionPace, String> {
    if !owns_view(&webview, "main") {
        return Err("Desktop action pace belongs to the main settings window.".into());
    }
    let state = app.state::<crate::commands::AppState>();
    match pace {
        Some(pace) => state
            .db_executor
            .write(move |db| db.save_desktop_action_pace(pace))
            .await
            .map(|_| pace)
            .map_err(|e| e.to_string()),
        None => state
            .db_executor
            .read(|db| db.desktop_action_pace())
            .await
            .map(|result| result.value)
            .map_err(|e| e.to_string()),
    }
}

#[tauri::command]
pub async fn computer_use_click_review_cmd(
    app: AppHandle,
    webview: Webview,
    enabled: Option<bool>,
) -> Result<bool, String> {
    if !owns_view(&webview, "main") {
        return Err("Click review belongs to the main settings window.".into());
    }
    let state = app.state::<crate::commands::AppState>();
    match enabled {
        Some(value) => state
            .db_executor
            .write(move |db| db.save_desktop_click_review(value))
            .await
            .map(|_| value)
            .map_err(|e| e.to_string()),
        None => state
            .db_executor
            .read(|db| db.desktop_click_review())
            .await
            .map(|result| result.value)
            .map_err(|e| e.to_string()),
    }
}

#[tauri::command]
pub fn create_fast_workspace_cmd(
    app: AppHandle,
    webview: Webview,
    connection_id: String,
    owner: String,
    epoch: String,
    voice: Option<VoiceProfile>,
) -> Result<String, String> {
    if !owns_view(&webview, "main")
        || !computer_use_bar_enabled_cmd(app.clone())
        || owner.is_empty()
        || epoch.is_empty()
        || epoch.len() > 128
    {
        return Err("Nexa Mode is unavailable".into());
    }
    let workspace = app
        .state::<crate::commands::AppState>()
        .db
        .create_fast_workspace(&connection_id)
        .map_err(|e| e.to_string())?;
    // Inline mode can still submit text. It has no native microphone
    // gesture, so a workspace allocated there cannot authorize live input.
    let state = app.state::<DesktopControlStatusState>();
    let mut active = state.panel.active.lock().map_err(|_| "Panel unavailable")?;
    if let Some(binding) = active
        .as_mut()
        .filter(|b| b.view.owner == owner && b.view.data["epoch"] == epoch)
    {
        if binding.workflow.workspace.is_some() && binding.workflow.live.is_some() {
            binding.workflow.revoke();
        }
        binding.workflow.workspace = Some(workspace.clone());
        if binding.voice.claimed {
            binding.voice = VoiceBinding::default();
        }
        binding.voice.workspace = voice.map(|profile| Workspace {
            id: workspace.clone(),
            connection_id,
            profile,
        });
    }
    Ok(workspace)
}

#[tauri::command]
pub async fn fast_control_workflow_cmd(
    app: AppHandle,
    webview: Webview,
    command: nexa_core::task_orchestrator::control::Command,
) -> Result<nexa_core::task_orchestrator::control::Status, String> {
    if !owns_view(&webview, "main") {
        return Err("Only the main control panel may manage interactive workflows.".into());
    }
    if command.action != "cancel" {
        if !nexa_core::task_orchestrator::control::enabled()
            || !computer_use_bar_enabled_cmd(app.clone())
        {
            return Err("Interactive desktop workflows are disabled.".into());
        }
        let state = app.state::<DesktopControlStatusState>();
        let mut active = state.panel.active.lock().map_err(|_| "Panel unavailable")?;
        let binding = active
            .as_mut()
            .filter(|b| {
                b.view.owner == command.owner
                    && b.view.data["epoch"] == command.epoch
                    && (b.workflow.workspace.as_ref() == Some(&command.workspace)
                        || (command.action == "rebind" && b.workflow.workspace.is_none()))
            })
            .ok_or("The originating control panel is no longer active.")?;
        if matches!(
            command.action.as_str(),
            "approve" | "resume" | "retry" | "rebind"
        ) {
            let payload = if matches!(command.action.as_str(), "approve" | "rebind") {
                command.message.as_deref()
            } else {
                command.id.as_deref()
            };
            if !command.approved
                || !binding.workflow.consume(
                    &command.action,
                    payload.ok_or("Missing workflow confirmation")?,
                )
            {
                return Err("Confirm this task from the native control panel.".into());
            }
            if command.action == "rebind" {
                binding.workflow.workspace = Some(command.workspace.clone());
            }
        }
    }
    app.state::<crate::commands::AppState>()
        .db_executor
        .write(move |db| db.control_workflow_command(command))
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn annotation_panel_cmd(
    app: AppHandle,
    webview: Webview,
    owner: String,
    epoch: String,
    workspace: String,
    display_index: usize,
    action: String,
) -> Result<Value, String> {
    if !owns_view(&webview, "main")
        || !workspace.starts_with("fast-control-")
        || !matches!(
            action.as_str(),
            "list" | "undo" | "redo" | "clear" | "dismiss"
        )
        || !computer_use_bar_enabled_cmd(app.clone())
    {
        return Err("Annotation panel unavailable".into());
    }
    #[cfg(windows)]
    {
        tokio::task::spawn_blocking(move || {
            let panel = app.state::<DesktopControlStatusState>();
            let current = panel.panel.active.lock().map_err(|_| "Panel unavailable")?;
            if !current.as_ref().is_some_and(|binding| {
                binding.view.owner == owner
                    && binding.view.data["epoch"] == epoch
                    && binding.view.data["workspaceId"] == workspace
            }) {
                return Err("This Computer Use session ended".into());
            }
            nexa_core::tools::computer_use_tool::fast_live::annotation_panel(
                &workspace,
                display_index,
                &action,
            )
        })
        .await
        .map_err(|_| "Annotation panel unavailable".to_string())?
    }
    #[cfg(not(windows))]
    {
        let _ = (owner, epoch, display_index);
        Err("Annotation panel unavailable".into())
    }
}

#[tauri::command]
pub async fn fast_bar_checkpoint_cmd(
    app: AppHandle,
    webview: Webview,
    workspace: String,
    connection_id: String,
    model: String,
) -> Result<Option<Value>, String> {
    if !owns_view(&webview, "main")
        || workspace.len() > 128
        || !computer_use_bar_enabled_cmd(app.clone())
    {
        return Err("Nexa Mode is unavailable".into());
    }
    app.state::<crate::commands::AppState>()
        .db_executor
        .read(move |db| db.fast_bar_checkpoint(&workspace, &connection_id, &model))
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}

// Private mount state. Never serialize preferences or account identifiers
// into the status renderer's PanelView, a message, or a provider payload.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VoiceProfile {
    pub(crate) connection_id: String,
    pub(crate) protocol: nexa_core::live_analysis::NativeLiveProtocol,
    pub(crate) model: String,
    pub(crate) fast_model: Option<Value>,
    pub(crate) instructions: String,
    pub(crate) use_model_reasoning: bool,
    #[serde(default)]
    pub(crate) adaptive: bool,
    #[serde(default)]
    pub(crate) rapid_reply: bool,
}

struct Workspace {
    id: String,
    connection_id: String,
    profile: VoiceProfile,
}

#[derive(Default)]
struct VoiceBinding {
    workspace: Option<Workspace>,
    gesture: Option<String>,
    live_view: bool,
    claimed: bool,
    pending_text: Option<(blake3::Hash, std::time::Instant)>,
}

pub(crate) fn consume_voice_text(app: &AppHandle, owner: &str, capture: &str, text: &str) -> bool {
    let state = app.state::<DesktopControlStatusState>();
    let Ok(mut active) = state.panel.active.lock() else {
        return false;
    };
    let Some(binding) = active.as_mut().filter(|b| {
        b.view.owner == owner && !b.view.collapsed && b.voice.matches(&b.view.data, capture)
    }) else {
        return false;
    };
    binding
        .voice
        .pending_text
        .take()
        .is_some_and(|(digest, at)| {
            at.elapsed() < std::time::Duration::from_secs(5)
                && digest == blake3::hash(text.as_bytes())
        })
}

impl VoiceBinding {
    fn take(
        &mut self,
        capture: &str,
        conversation: &str,
        live_view: bool,
    ) -> Option<(String, VoiceProfile)> {
        let ws = self.workspace.as_ref()?;
        if self.claimed
            || self.live_view != live_view
            || self.gesture.as_deref() != Some(capture)
            || ws.id != conversation
        {
            return None;
        }
        self.claimed = true;
        Some((ws.connection_id.clone(), ws.profile.clone()))
    }
    fn matches(&self, data: &Value, capture: &str) -> bool {
        self.claimed
            && self.gesture.as_deref() == Some(capture)
            && data["dictation"]["id"] == capture
            && self.workspace.as_ref().is_some_and(|ws| {
                data["workspaceId"] == ws.id && data["realtime"]["model"] == ws.profile.model
            })
    }
}

pub(crate) fn claim_fast_voice(
    app: &AppHandle,
    owner: &str,
    capture: &str,
    conversation: &str,
    live_view: bool,
) -> Option<(String, VoiceProfile)> {
    let state = app.state::<DesktopControlStatusState>();
    let mut active = state.panel.active.lock().ok()?;
    let binding = active
        .as_mut()
        .filter(|b| b.view.owner == owner && !b.view.collapsed && b.view.data["plan"] == false)?;
    binding.voice.take(capture, conversation, live_view)
}

pub(super) fn permits_reply(app: &AppHandle, owner: &str) -> bool {
    app.state::<DesktopControlStatusState>()
        .panel
        .active
        .lock()
        .is_ok_and(|active| {
            active
                .as_ref()
                .is_some_and(|binding| binding.view.owner == owner && !binding.view.collapsed)
        })
}

pub(crate) fn permits_fast_voice(app: &AppHandle, owner: &str, capture: Option<&str>) -> bool {
    app.state::<DesktopControlStatusState>()
        .panel
        .active
        .lock()
        .is_ok_and(|active| {
            active.as_ref().is_some_and(|binding| {
                let view = &binding.view;
                view.owner == owner
                    && !view.collapsed
                    && view.data["plan"] == false
                    && capture.is_none_or(|id| binding.voice.matches(&view.data, id))
            })
        })
}

#[cfg(windows)]
#[path = "playback.rs"]
mod playback;

#[tauri::command]
pub async fn computer_use_playback_active_cmd(webview: Webview) -> Result<bool, String> {
    if !owns_view(&webview, "main") {
        return Err("Only the microphone owner can check playback.".into());
    }
    #[cfg(windows)]
    return playback::active().await;
    #[cfg(not(windows))]
    Ok(false)
}

impl PanelView {
    pub(super) fn permits_drawing(&self, owner: &str, epoch: &str) -> bool {
        self.owner == owner
            && self.data["epoch"] == epoch
            && !self.collapsed
            && self.data["annotationAvailable"] == true
            && self.data["busy"] == false
            && self.data["approval"] != true
            && self.data["review"].is_null()
            && self.data["dictation"].is_null()
            && self.data["handsFree"] != true
    }

    pub(super) fn has_pet(&self) -> bool {
        self.data.get("pet").and_then(Value::as_bool) != Some(false)
    }

    pub(super) fn size(&self) -> (f64, f64) {
        let width = if self.collapsed {
            174
        } else {
            match self.layout {
                PanelLayout::Idle => 293,
                PanelLayout::Listening => 154,
                PanelLayout::Expanded => 412,
                PanelLayout::Review => 496,
            }
        };
        let fallback = if self.has_pet() { 120 } else { 76 };
        (
            self.width.unwrap_or(width).into(),
            self.height.unwrap_or(fallback).into(),
        )
    }

    fn measure(
        &mut self,
        height: f64,
        layout: PanelLayout,
        width: Option<f64>,
    ) -> Result<bool, String> {
        if !height.is_finite() || height <= 0. || width.is_some_and(|w| !w.is_finite() || w <= 0.) {
            return Err("Invalid Computer Use dimensions.".into());
        }
        let old = self.size();
        self.layout = if self.collapsed {
            PanelLayout::Idle
        } else {
            layout
        };
        let minimum = if self.layout == PanelLayout::Review {
            496.
        } else {
            122.
        };
        self.width = width.map(|w| w.ceil().clamp(minimum, 530.) as u16);
        self.height = Some(height.ceil().clamp(48., 430.) as u16);
        Ok(old != self.size())
    }

    fn update(&mut self, mut next: PanelView) -> Option<bool> {
        if self.owner != next.owner || next.revision <= self.revision {
            return None;
        }
        let changed = self.collapsed != next.collapsed;
        if !changed {
            next.height = self.height;
            next.width = self.width;
            next.layout = self.layout;
        }
        *self = next;
        Some(changed)
    }
}

struct Binding {
    view: PanelView,
    actions: Channel<Value>,
    request_focus: Option<FocusRequest>,
    voice: VoiceBinding,
    workflow: WorkflowMount,
}

#[derive(Default)]
struct WorkflowMount {
    workspace: Option<String>,
    pending: Option<(blake3::Hash, std::time::Instant)>,
    live: Option<Arc<AtomicBool>>,
    attached: Option<nexa_core::task_orchestrator::control::Lease>,
}
impl Drop for WorkflowMount {
    fn drop(&mut self) {
        self.revoke()
    }
}
impl WorkflowMount {
    fn revoke(&mut self) {
        self.pending = None;
        if let Some(live) = self.live.take() {
            live.store(false, Ordering::Release)
        }
        if let Some(lease) = self.attached.take() {
            lease.revoke();
        }
    }
    fn mark(&mut self, action: &str, payload: &str) {
        self.pending = Some((
            blake3::hash(format!("{action}\0{payload}").as_bytes()),
            std::time::Instant::now(),
        ));
    }
    fn consume(&mut self, action: &str, payload: &str) -> bool {
        if !self.pending.take().is_some_and(|(hash, time)| {
            time.elapsed().as_secs() < 30
                && hash == blake3::hash(format!("{action}\0{payload}").as_bytes())
        }) {
            return false;
        }
        self.revoke();
        self.live = Some(Arc::new(AtomicBool::new(true)));
        true
    }
}

pub(crate) fn attach_workflow_panel(
    app: &AppHandle,
    workspace: &str,
    lease: nexa_core::task_orchestrator::control::Lease,
) -> Result<nexa_core::task_orchestrator::control::Lease, String> {
    let state = app.state::<DesktopControlStatusState>();
    let mut active = state.panel.active.lock().map_err(|_| "Panel unavailable")?;
    let binding = active
        .as_mut()
        .filter(|b| b.workflow.workspace.as_deref() == Some(workspace))
        .ok_or("Control panel changed")?;
    if !binding
        .workflow
        .live
        .as_ref()
        .is_some_and(|live| live.load(Ordering::Acquire))
    {
        return Err("Control workflow stopped".into());
    }
    // Give each automatic continuation its own Stop signal. A delayed
    // cancellation from the previous run cannot cancel this one.
    let live = Arc::new(AtomicBool::new(true));
    let lease = lease
        .attach_panel(
            &binding.view.owner,
            binding.view.data["epoch"]
                .as_str()
                .ok_or("Missing panel revision")?,
            live.clone(),
        )
        .map_err(|e| e.to_string())?;
    binding.workflow.revoke();
    binding.workflow.live = Some(live);
    binding.workflow.attached = Some(lease.clone());
    Ok(lease)
}

#[cfg(windows)]
fn drawing_owner(view: &PanelView) -> Option<(String, String, String)> {
    let scope = view.data["workspaceId"]
        .as_str()?
        .strip_prefix("fast-control-")?;
    if scope.is_empty() {
        return None;
    }
    Some((
        view.owner.clone(),
        view.data["epoch"].as_str()?.to_owned(),
        format!("fast-control-{scope}"),
    ))
}

#[cfg(windows)]
fn retire_drawings(old: Option<(String, String, String)>, current: Option<&PanelView>) {
    if let Some(previous) = old {
        if current.and_then(drawing_owner).as_ref() != Some(&previous) {
            let _ = nexa_core::tools::computer_use_tool::fast_live::annotation_panel(
                &previous.2,
                0,
                "dismiss",
            );
        }
    }
}

// WebView2 can take time to start. The user may already have switched
// applications by the time a requested editor can accept keyboard input.
#[derive(Clone, Copy, PartialEq, Eq)]
struct FocusRequest {
    #[cfg(windows)]
    foreground: usize,
}

impl FocusRequest {
    fn current() -> Self {
        Self {
            #[cfg(windows)]
            foreground: unsafe {
                windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow().0 as usize
            },
        }
    }

    #[cfg(windows)]
    fn still_current(self, now: Self) -> bool {
        self.foreground != 0 && self == now
    }

    fn apply(self, window: &WebviewWindow) {
        #[cfg(windows)]
        if let Ok(handle) = window.hwnd() {
            use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::SetForegroundWindow};
            // Respect Windows' foreground permission. Tao's force-focus
            // fallback synthesizes an Alt keystroke in the current app.
            if self.still_current(Self::current()) {
                let _ = unsafe { SetForegroundWindow(HWND(handle.0)) };
            }
        }
        #[cfg(not(windows))]
        let _ = window.set_focus();
    }
}

type Renderer = Arc<Channel<Option<PanelView>>>;

#[derive(Default)]
pub(super) struct PanelState {
    active: Mutex<Option<Binding>>,
    updates: Mutex<Option<Renderer>>,
    interactive: AtomicBool,
    resizing: AtomicBool,
    #[cfg(windows)]
    focus_tracker: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
}

impl PanelState {
    pub(super) fn snapshot(&self) -> Option<PanelView> {
        self.active
            .lock()
            .ok()?
            .as_ref()
            .map(|binding| binding.view.clone())
    }

    fn detach(&self) -> Option<Binding> {
        #[cfg(windows)]
        if let Ok(mut tracker) = self.focus_tracker.lock() {
            tracker.take();
        }
        let mut active = self.active.lock().ok()?;
        let prior = active.take();
        #[cfg(windows)]
        retire_drawings(prior.as_ref().and_then(|b| drawing_owner(&b.view)), None);
        prior
    }

    pub(super) fn forget_main_view(&self) -> bool {
        self.detach().is_some()
    }

    fn subscribe(&self, updates: Channel<Option<PanelView>>) -> Result<(), String> {
        let previous = self
            .updates
            .lock()
            .map_err(|_| "Panel unavailable")?
            .replace(Arc::new(updates));
        drop(previous);
        Ok(())
    }

    pub(super) fn forget_renderer(&self) {
        self.release_renderer(None);
    }

    fn release_renderer(&self, failed: Option<&Renderer>) {
        let previous = self.updates.lock().ok().and_then(|mut updates| {
            // Sending happens outside the lock. A reload can subscribe a new
            // renderer before a delivery to the retired channel fails.
            let current = updates.as_ref()?;
            if failed.is_some_and(|old| !Arc::ptr_eq(old, current)) {
                return None;
            }
            updates.take()
        });
        if previous.is_some() {
            let channel = self.active.lock().ok().and_then(|mut active| {
                active.as_mut().map(|binding| {
                    binding.voice.gesture = None;
                    binding.workflow.revoke();
                    binding.actions.clone()
                })
            });
            if let Some(channel) = channel {
                // The recording controls went away. A fresh renderer never
                // inherits permission to continue an earlier utterance.
                let _ = channel.send(json!({"kind":"rendererLost"}));
            }
        }
        drop(previous);
    }

    // A Tauri event targeted to a webview also matches global JS listeners.
    // Deliver reply text only over a channel belonging to the status renderer.
    pub(super) fn send(&self, view: Option<PanelView>) {
        let updates = self.updates.lock().ok().and_then(|updates| updates.clone());
        if let Some(channel) = updates {
            if let Err(error) = channel.send(view) {
                log::warn!("Computer Use renderer did not receive an update: {error}");
                self.release_renderer(Some(&channel));
            }
        }
    }

    pub(super) fn unavailable(&self, app: &AppHandle) {
        #[cfg(windows)]
        super::cursor::sync(false);
        self.forget_renderer();
        self.interactive.store(false, Ordering::Release);
        if let Some(binding) = self.detach() {
            if binding.request_focus.is_some()
                || !binding.view.collapsed
                || binding.view.data["dictation"].is_object()
                || binding.view.data["handsFree"] == true
            {
                // A user requested this editor from another app or the tray.
                // A hidden main window would make its fallback unreachable.
                crate::show_main_window(app);
            }
            let _ = binding.actions.send(json!({"kind":"inline"}));
        }
    }

    pub(super) fn request_close(&self) {
        // Alt+F4 is a request to the owner. The main chat may still have
        // capture or a launch pending and needs a chance to stop it.
        let channel = self.active.lock().ok().and_then(|mut active| {
            active.as_mut().map(|binding| {
                binding.workflow.revoke();
                binding.actions.clone()
            })
        });
        if let Some(channel) = channel {
            let _ = channel.send(json!({"kind":"nativeClose"}));
        }
    }

    pub(super) fn sync_focusability(&self, window: &WebviewWindow, view: Option<&PanelView>) {
        let enabled = view.is_some_and(|view| !view.collapsed);
        // An already open bar can receive a microphone click after the
        // user switched apps. Track just the last external HWND identity
        // for its lifetime, without screenshots, titles or an input hook.
        #[cfg(windows)]
        if let Ok(mut tracker) = self.focus_tracker.lock() {
            if !enabled {
                tracker.take();
            } else if tracker.is_none() {
                if let Ok(handle) = window.hwnd() {
                    let id = handle.0 as usize as u64;
                    let (tx, mut quit) = tokio::sync::oneshot::channel();
                    *tracker = Some(tx);
                    tauri::async_runtime::spawn(async move {
                        loop {
                            tokio::select! {
                                _ = &mut quit => break,
                                _ = tokio::time::sleep(std::time::Duration::from_millis(80)) => {
                                    nexa_core::tools::computer_use_tool::remember_fast_panel_focus(id);
                                }
                            }
                        }
                    });
                }
            }
        }
        if self.interactive.load(Ordering::Acquire) == enabled {
            return;
        }
        #[cfg(windows)]
        if !enabled {
            // Changing WS_EX_NOACTIVATE on an already active editor will
            // not itself return the keyboard to the previous application.
            nexa_core::tools::computer_use_tool::yield_fast_panel_focus();
        }
        if window.set_focusable(enabled).is_ok() {
            self.interactive.store(enabled, Ordering::Release);
        }
    }

    fn take_focus_request(&self, view: Option<&PanelView>) -> Option<FocusRequest> {
        let view = view.filter(|view| !view.collapsed)?;
        // A queued paint for the previous owner must never steal the new
        // owner's focus request or activate an editor already folded again.
        self.active
            .lock()
            .ok()?
            .as_mut()
            .filter(|binding| binding.view.owner == view.owner && !binding.view.collapsed)?
            .request_focus
            .take()
    }

    pub(super) fn focus_on_request(&self, window: &WebviewWindow, view: Option<&PanelView>) {
        if let Some(request) = self.take_focus_request(view) {
            #[cfg(windows)]
            if let Ok(handle) = window.hwnd() {
                nexa_core::tools::computer_use_tool::remember_fast_panel_focus(
                    handle.0 as usize as u64,
                );
            }
            request.apply(window);
        }
    }
}

/// Only the built-in companion renderer can raise the interactive panel.
/// Never broadcast to browser children or toggle an already open editor.
#[tauri::command]
pub fn open_computer_use_panel_cmd(webview: Webview) -> Result<(), String> {
    let label = crate::companion_window::COMPANION_WINDOW_LABEL;
    if !owns_view(&webview, label) {
        return Err("Only the desktop companion can open this panel.".into());
    }
    let app = webview.app_handle();
    let main = app
        .get_webview("main")
        .ok_or("The main chat is unavailable.")?;
    if !owns_view(&main, "main") {
        return Err("The main chat is unavailable.".into());
    }
    app.emit_to(EventTarget::webview("main"), "computer-use:open", ())
        .map_err(|err| err.to_string())
}

pub(super) fn fit_to_screen(
    area: &PhysicalRect<i32, u32>,
    previous: PhysicalPosition<i32>,
    old: PhysicalSize<u32>,
    next: PhysicalSize<u32>,
) -> PhysicalPosition<i32> {
    let left = i64::from(area.position.x);
    let right = left + i64::from(area.size.width);
    let x = if i64::from(previous.x) == left {
        left
    } else if i64::from(previous.x) + i64::from(old.width) == right {
        right - i64::from(next.width)
    } else {
        // Keep a stable integer center even when scaled widths alternate
        // between odd and even physical pixel counts on a fractional DPI.
        i64::from(previous.x) + i64::from(old.width / 2) - i64::from(next.width / 2)
    };
    let fit = |p: i64, origin: i32, width: u32, needed: u32| {
        let start = i64::from(origin);
        p.clamp(start, start + i64::from(width.saturating_sub(needed))) as i32
    };
    PhysicalPosition::new(
        fit(x, area.position.x, area.size.width, next.width),
        fit(
            previous.y.into(),
            area.position.y,
            area.size.height,
            next.height,
        ),
    )
}

/// Only a mount from the local main view supplies a return channel. A late
/// update or unmount from an older conversation cannot reopen/close a panel.
#[tauri::command]
pub fn sync_computer_use_panel_cmd(
    app: AppHandle,
    webview: Webview,
    owner: String,
    view: Option<PanelView>,
    actions: Option<tauri::ipc::JavaScriptChannelId>,
) -> Result<bool, String> {
    if !owns_view(&webview, "main") || owner.is_empty() || owner.len() > 128 {
        return Err("Only the main chat can open Computer Use.".into());
    }
    let state = app.state::<DesktopControlStatusState>();
    let mut active = state.panel.active.lock().map_err(|_| "Panel unavailable")?;
    #[cfg(windows)]
    let old_drawing_owner = active.as_ref().and_then(|b| drawing_owner(&b.view));
    #[cfg(windows)]
    let old_protocol = active.as_ref().filter(|b| !b.view.collapsed).and_then(|b| {
        b.view.data["realtime"]["protocol"]
            .as_str()
            .map(str::to_owned)
    });
    let mut placement_changed = true;
    let mut retired = None;
    if let Some(mut view) = view {
        if view.owner != owner || !view.data.is_object() {
            return Err("Invalid Computer Use display.".into());
        }
        if view.data["annotationAvailable"] == true && !super::drawing::enabled() {
            view.data["annotationAvailable"] = json!(false);
        }
        if let Some(actions) = actions {
            if active.as_ref().is_some_and(|binding| {
                binding.view.owner == owner && binding.view.revision >= view.revision
            }) {
                return Ok(true);
            }
            retired = active.replace(Binding {
                request_focus: (!view.collapsed).then(FocusRequest::current),
                view,
                actions: actions.channel_on(webview),
                voice: VoiceBinding::default(),
                workflow: WorkflowMount::default(),
            });
        } else if let Some(binding) = active.as_mut().filter(|b| b.view.owner == owner) {
            let rotate = binding.view.data["epoch"] != view.data["epoch"];
            let Some(changed) = binding.view.update(view) else {
                return Ok(true);
            };
            if rotate {
                binding.voice = VoiceBinding::default();
                binding.workflow = WorkflowMount::default();
            }
            if binding.view.collapsed {
                binding.voice.gesture = None;
            }
            placement_changed = changed;
            if changed {
                binding.request_focus = (!binding.view.collapsed).then(FocusRequest::current);
            }
        } else {
            return Ok(false);
        }
    } else if active.as_ref().is_some_and(|b| b.view.owner == owner) {
        retired = active.take();
    } else {
        return Ok(false);
    }
    let open = active
        .as_ref()
        .is_some_and(|binding| !binding.view.collapsed);
    #[cfg(windows)]
    let preload = active.as_ref().filter(|_| open).and_then(|b| {
        let protocol = b.view.data["realtime"]["protocol"].as_str()?;
        if old_protocol.as_deref() == Some(protocol) {
            return None;
        }
        serde_json::from_value::<nexa_core::live_analysis::NativeLiveProtocol>(json!(protocol)).ok()
    });
    // Close only the accepted previous owner's drawings. Late updates exit
    // above. Collapsing the editor leaves its display-local work visible.
    #[cfg(windows)]
    retire_drawings(old_drawing_owner, active.as_ref().map(|b| &b.view));
    let retire_pen = state
        .drawing
        .inactive_token(active.as_ref().map(|b| &b.view));
    drop(active);
    if let Some(token) = retire_pen {
        super::drawing::retire(&app, &token);
    }
    #[cfg(windows)]
    if let Some(protocol) = preload {
        tauri::async_runtime::spawn(
            nexa_core::live_analysis::voice_input::prepare_local_decoder(protocol),
        );
    }
    if retired.is_some() || !open && placement_changed {
        super::reply::clear(&app);
    }
    if open && placement_changed {
        super::reply::prepare(&app);
    }
    // Dropping a JavaScript channel sends its final callback to the webview.
    // Never hold the active binding lock across that call.
    drop(retired);
    if placement_changed {
        publish_status(&app);
    } else {
        // Streaming text never moves the window or takes keyboard focus.
        // Serialize with mount/close on the UI thread, reading the newest
        // owner only when the queued update is actually delivered.
        let ui = app.clone();
        app.run_on_main_thread(move || {
            let state = ui.state::<DesktopControlStatusState>();
            state.panel.send(state.panel.snapshot());
        })
        .map_err(|e| e.to_string())?;
    }
    Ok(true)
}

#[tauri::command]
pub fn fit_computer_use_panel_cmd(
    webview: Webview,
    owner: String,
    height: f64,
    collapsed: Option<bool>,
    layout: Option<PanelLayout>,
    width: Option<f64>,
) -> Result<(), String> {
    if !owns_view(&webview, WINDOW_LABEL) {
        return Err("Unknown panel".into());
    }
    let app = webview.app_handle();
    let state = app.state::<DesktopControlStatusState>();
    let mut active = state.panel.active.lock().map_err(|_| "Panel unavailable")?;
    let Some(binding) = active.as_mut().filter(|binding| {
        binding.view.owner == owner && collapsed.is_none_or(|mode| mode == binding.view.collapsed)
    }) else {
        // A resize from the old renderer can arrive after switching chats.
        return Ok(());
    };
    let changed = binding
        .view
        .measure(height, layout.unwrap_or_default(), width)?;
    drop(active);
    if !changed || state.panel.resizing.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    let ui = app.clone();
    app.run_on_main_thread(move || {
        let state = ui.state::<DesktopControlStatusState>();
        state.panel.resizing.store(false, Ordering::Release);
        if let (Some(window), Some(view)) =
            (ui.get_webview_window(WINDOW_LABEL), state.panel.snapshot())
        {
            if window.is_visible().unwrap_or(false) {
                super::place_status(&window, None, true, Some(&view));
            }
        }
    })
    .map_err(|error| {
        state.panel.resizing.store(false, Ordering::Release);
        error.to_string()
    })
}

#[tauri::command]
pub fn read_computer_use_panel_cmd(
    app: AppHandle,
    webview: Webview,
    updates: tauri::ipc::JavaScriptChannelId,
) -> Result<Option<PanelView>, String> {
    if !owns_view(&webview, WINDOW_LABEL) {
        return Err("Unknown panel".into());
    }
    let state = app.state::<DesktopControlStatusState>();
    state.panel.subscribe(updates.channel_on(webview))?;
    Ok(state.panel.snapshot())
}

#[tauri::command]
pub fn computer_use_panel_action_cmd(
    app: AppHandle,
    webview: Webview,
    owner: String,
    action: Value,
) -> Result<(), String> {
    if !owns_view(&webview, WINDOW_LABEL) {
        return Err("Unknown panel".into());
    }
    let state = app.state::<DesktopControlStatusState>();
    let channel = state
        .panel
        .active
        .lock()
        .map_err(|_| "Panel unavailable")?
        .as_mut()
        .filter(|binding| {
            binding.view.owner == owner && action["epoch"] == binding.view.data["epoch"]
        })
        .and_then(|binding| {
            // Only the status webview's physical confirmation can arm the
            // main-window IPC. A copied artifact or panel snapshot cannot.
            if action["kind"] == "submit" && action["workflowApproved"] == true {
                if binding.view.collapsed
                    || action["recordingId"].is_string()
                    || binding.view.data["workflowAvailable"] != true
                    || binding.view.data["busy"] == true
                {
                    return None;
                }
                if let Some(key) = action["recoveryKey"].as_str() {
                    let prior = &binding.view.data["recovered"];
                    if prior["recoveryKey"] != key
                        || prior["text"] != action["text"]
                        || binding.view.data["workspaceId"].is_string()
                    {
                        return None;
                    }
                    binding.workflow.mark("rebind", key);
                } else {
                    binding.workflow.mark("approve", action["text"].as_str()?);
                }
            } else if action["kind"] == "workflow" {
                let id = action["id"].as_str()?;
                if binding.view.data["workflow"]["id"] != id {
                    return None;
                }
                match action["action"].as_str()? {
                    verb @ ("resume" | "retry") if !binding.view.collapsed => {
                        binding.workflow.mark(verb, id)
                    }
                    "cancel" | "pause" => binding.workflow.revoke(),
                    _ => return None,
                }
            } else if action["kind"] == "close"
                || (action["kind"] == "stop"
                    && action["runId"].is_string()
                    && binding.view.data["runId"] == action["runId"])
            {
                binding.workflow.revoke();
            }
            if action["kind"] == "startDictation"
                && !binding.view.collapsed
                && binding.view.data["realtime"]["model"].is_string()
                && binding.view.data["micBlocked"] != true
            {
                let live_view = match action.get("liveView") {
                    None => false,
                    Some(serde_json::Value::Bool(value)) => *value,
                    _ => return None,
                };
                if live_view
                    && (binding.view.data["busy"] == true
                        || binding.view.data["approval"] == true
                        || binding.view.data["plan"] != false
                        || action["continuous"] == true
                        || !action["after"].is_null())
                {
                    return None;
                }
                // Bind the selected transport to the one native panel gesture.
                // It is not a preference or a capability for the next call.
                binding.voice.live_view = live_view;
                binding.voice.gesture = action["id"]
                    .as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 128)
                    .map(str::to_owned);
                binding.voice.claimed = false;
                binding.voice.pending_text = None;
            } else if action["kind"] == "liveText" {
                let capture = action["captureId"].as_str()?;
                if !binding.voice.matches(&binding.view.data, capture) {
                    return None;
                }
                let text = action["text"].as_str()?.as_bytes();
                binding.voice.pending_text = Some((blake3::hash(text), std::time::Instant::now()));
            } else if matches!(action["kind"].as_str(), Some("close" | "collapse"))
                || binding.voice.gesture.as_deref().is_some_and(|capture| {
                    match action["kind"].as_str() {
                        Some("stop") => action["dictationId"] == capture,
                        Some("finishDictation" | "cancelDictation") => action["id"] == capture,
                        _ => false,
                    }
                })
            {
                binding.voice.gesture = None;
                binding.voice.pending_text = None;
            }
            Some(binding.actions.clone())
        })
        .ok_or("This Computer Use session ended")?;
    match action["kind"].as_str() {
        Some("drag") => webview.window().start_dragging().map_err(|e| e.to_string()),
        Some(
            "submit" | "liveText" | "stop" | "startDictation" | "finishDictation"
            | "cancelDictation" | "collapse" | "expand" | "close" | "clear" | "recall"
            | "annotation" | "workflow",
        ) => channel.send(action).map_err(|e| e.to_string()),
        _ => Err("Unsupported Computer Use control".into()),
    }
}

/// Pure, local preview during workspace creation. It grants no tool,
/// microphone or screen authority. The run still records its own answer.
#[tauri::command]
pub fn fast_local_answer_cmd(
    app: AppHandle,
    webview: Webview,
    owner: String,
    text: String,
) -> Option<String> {
    if !owns_view(&webview, "main") || !permits_reply(&app, &owner) {
        return None;
    }
    nexa_core::nexa_mode::quick_reply(&text)
}

#[tauri::command]
pub fn dismiss_computer_use_guides_cmd(
    app: AppHandle,
    webview: Webview,
    owner: String,
    epoch: Option<String>,
    conversation_id: Option<String>,
    drawings: Option<bool>,
) -> Result<(), String> {
    if !owns_view(&webview, "main") {
        return Err("Only the main chat can clear Computer Use guides.".into());
    }
    let state = app.state::<DesktopControlStatusState>();
    let view = state
        .panel
        .snapshot()
        .filter(|view| view.owner == owner)
        .ok_or("This Computer Use session ended")?;
    // Explicit erasing also removes persistent ink. Expiring a short guide
    // between turns must leave existing shapes available for follow-up edits.
    if drawings == Some(true) {
        let epoch = epoch
            .filter(|epoch| view.data["epoch"] == *epoch)
            .ok_or("This Computer Use session ended")?;
        super::drawing::clear(&app, &owner, &epoch);
        #[cfg(windows)]
        if let Some((_, _, workspace)) = drawing_owner(&view) {
            if conversation_id.as_deref() == Some(workspace.as_str()) {
                nexa_core::tools::computer_use_tool::fast_live::annotation_panel(
                    &workspace, 0, "dismiss",
                )?;
            }
        }
    }
    if let Some(browser) = app.try_state::<crate::browser::BrowserState>() {
        browser.dismiss_guides(conversation_id.as_deref());
    }
    let _ = nexa_core::tools::computer_use_tool::dismiss_highlight();
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn control_workflow_native_consent_is_single_use_scoped_and_dies_with_the_owner() {
        let mut mount = super::WorkflowMount::default();
        assert!(!mount.consume("approve", "click History; scroll down"));
        mount.mark("approve", "click History; scroll down");
        assert!(!mount.consume("approve", "click Other; scroll down"));
        assert!(!mount.consume("approve", "click History; scroll down"));
        mount.mark("approve", "click History; scroll down");
        assert!(mount.consume("approve", "click History; scroll down"));
        let original = mount.live.clone().unwrap();
        assert!(!mount.consume("approve", "click History; scroll down"));
        mount.revoke();
        assert!(!original.load(std::sync::atomic::Ordering::Acquire));
        mount.mark("resume", "original");
        assert!(!mount.consume("retry", "original"));
        mount.mark("resume", "original");
        assert!(mount.consume("resume", "original"));
        let resumed = mount.live.clone().unwrap();
        mount.mark("rebind", "checkpoint");
        assert!(!mount.consume("rebind", "other"));
        mount.mark("rebind", "checkpoint");
        assert!(mount.consume("rebind", "checkpoint"));
        assert!(!resumed.load(std::sync::atomic::Ordering::Acquire));
        let rebound = mount.live.clone().unwrap();
        assert!(!mount.consume("rebind", "checkpoint"));
        drop(mount);
        assert!(!rebound.load(std::sync::atomic::Ordering::Acquire));
    }
    use super::*;

    #[test]
    fn fast_voice_requires_a_fresh_native_gesture_and_issued_workspace() {
        let profile: VoiceProfile = serde_json::from_value(json!({
            "connectionId":"ears","protocol":"qwenRealtime","model":"fixture",
            "instructions":"Short replies","useModelReasoning":true
        }))
        .unwrap();
        let mut voice = VoiceBinding {
            workspace: Some(Workspace {
                id: "fast-control-a".into(),
                connection_id: "eyes".into(),
                profile,
            }),
            ..Default::default()
        };
        let mut display = json!({"workspaceId":"fast-control-a","dictation":{"id":"capture"},"realtime":{"model":"fixture"}});
        assert!(voice.take("capture", "fast-control-a", false).is_none());
        voice.gesture = Some("capture".into());
        assert!(voice.take("capture", "fast-control-a", true).is_none());
        voice.live_view = true;
        assert!(voice.take("capture", "fast-control-a", false).is_none());
        voice.live_view = false;
        assert!(voice.take("stale", "fast-control-a", false).is_none());
        assert!(voice.take("capture", "fast-control-b", false).is_none());
        assert!(!voice.matches(&display, "capture"));
        assert_eq!(
            voice.take("capture", "fast-control-a", false).unwrap().0,
            "eyes"
        );
        assert!(voice.matches(&display, "capture"));
        assert!(voice.take("capture", "fast-control-a", false).is_none());
        display["realtime"]["model"] = json!("new");
        assert!(!voice.matches(&display, "capture"));
        display["realtime"]["model"] = json!("fixture");
        display["workspaceId"] = json!("fast-control-b");
        assert!(!voice.matches(&display, "capture"));
        display["workspaceId"] = json!("fast-control-a");
        voice.gesture = None;
        assert!(!voice.matches(&display, "capture"));
    }

    #[cfg(windows)]
    #[test]
    fn delayed_editor_focus_respects_a_switch_during_startup() {
        let request = FocusRequest { foreground: 17 };
        let unknown = FocusRequest { foreground: 0 };
        assert!(request.still_current(request));
        assert!(!request.still_current(FocusRequest { foreground: 23 }));
        assert!(!request.still_current(unknown));
        assert!(!unknown.still_current(unknown));
    }

    #[test]
    fn only_a_freshly_opened_editor_can_take_focus_once() {
        let state = PanelState::default();
        let view: PanelView = serde_json::from_value(json!({
            "owner":"active","revision":4,"collapsed":false,"data":{}
        }))
        .unwrap();
        let mut stale = view.clone();
        stale.owner = "old".into();
        let mut folded = view.clone();
        folded.collapsed = true;
        let install = |view| {
            *state.active.lock().unwrap() = Some(Binding {
                view,
                request_focus: Some(FocusRequest::current()),
                actions: Channel::new(|_| Ok(())),
                voice: VoiceBinding::default(),
                workflow: WorkflowMount::default(),
            });
        };
        install(view.clone());
        assert!(state.take_focus_request(Some(&stale)).is_none());
        assert!(state.take_focus_request(Some(&folded)).is_none());
        assert!(state.take_focus_request(Some(&view)).is_some());
        assert!(state.take_focus_request(Some(&view)).is_none());
        install(folded);
        assert!(state.take_focus_request(Some(&view)).is_none());
    }

    #[test]
    fn only_the_current_renderer_receives_panel_updates() {
        let state = PanelState::default();
        let (send, receive) = std::sync::mpsc::channel();
        for renderer in ["old", "new"] {
            let previous = state.updates.lock().unwrap().clone();
            let send = send.clone();
            state
                .subscribe(Channel::new(move |_| {
                    let _ = send.send(renderer);
                    Ok(())
                }))
                .unwrap();
            if let Some(previous) = previous {
                state.release_renderer(Some(&previous));
            }
        }
        state.send(None);
        state.forget_renderer();
        state.send(None);
        assert_eq!(receive.try_iter().collect::<Vec<_>>(), ["new"]);
    }

    #[test]
    fn local_drawing_is_scoped_to_an_idle_native_panel_without_a_camera_or_workspace() {
        let mut view = serde_json::from_value::<PanelView>(json!({
            "owner":"bar","revision":1,"collapsed":false,
            "data":{"epoch":"a","annotationAvailable":true,"busy":false}
        }))
        .unwrap();
        assert!(view.permits_drawing("bar", "a"));
        assert!(!view.permits_drawing("bar", "b"));
        assert!(!view.permits_drawing("other", "a"));
        view.collapsed = true;
        assert!(!view.permits_drawing("bar", "a"));
        view.collapsed = false;
        for field in ["busy", "dictation", "approval", "review", "handsFree"] {
            let mut blocked = view.clone();
            blocked.data[field] = json!(true);
            assert!(!blocked.permits_drawing("bar", "a"));
        }
    }

    #[test]
    fn only_current_panel_content_can_change_a_measured_layout() {
        let view = |owner: &str, revision: u64, collapsed: bool| {
            serde_json::from_value::<PanelView>(json!({
                "owner":owner, "revision":revision,"collapsed":collapsed,
                "height":9999,"layout":"review","data":{"reply":"text"}
            }))
            .unwrap()
        };
        let mut panel = view("a", 1, false);
        assert_eq!(panel.size(), (293., 120.));
        assert!(panel.measure(193.4, PanelLayout::Review, None).unwrap());
        assert!(!panel.measure(193.8, PanelLayout::Review, None).unwrap());
        assert_eq!(panel.size(), (496., 194.));
        assert!(panel.measure(193.8, PanelLayout::Expanded, None).unwrap());
        assert_eq!(panel.update(view("a", 2, false)), Some(false));
        assert_eq!(panel.update(view("a", 1, true)), None);
        assert_eq!(panel.update(view("b", 3, true)), None);
        assert_eq!(panel.size(), (412., 194.));
        assert_eq!(panel.update(view("a", 3, true)), Some(true));
        assert_eq!(panel.size(), (174., 120.));
        assert!(panel.measure(9999., PanelLayout::Listening, None).unwrap());
        assert_eq!(panel.size(), (174., 430.));
        assert_eq!(panel.update(view("a", 4, false)), Some(true));
        assert_eq!(panel.size(), (293., 120.));
        assert!(panel.measure(f64::NAN, PanelLayout::Review, None).is_err());
        assert!(panel.measure(0., PanelLayout::Review, None).is_err());
        assert_eq!(panel.size(), (293., 120.));
        let encoded = serde_json::to_value(&panel).unwrap();
        assert!(encoded.get("height").is_none());
        assert!(encoded.get("width").is_none());
        assert!(panel
            .measure(108., PanelLayout::Listening, Some(110.))
            .unwrap());
        assert_eq!(panel.size(), (122., 108.));
        assert!(panel.measure(113., PanelLayout::Idle, Some(570.)).unwrap());
        assert_eq!(panel.size(), (530., 113.));
        assert!(panel
            .measure(110., PanelLayout::Review, Some(150.))
            .unwrap());
        assert_eq!(panel.size(), (496., 110.));
        assert!(panel
            .measure(110., PanelLayout::Review, Some(f64::NAN))
            .is_err());
        assert_eq!(panel.size(), (496., 110.));
        assert!(encoded.get("layout").is_none());
    }

    #[test]
    fn layout_changes_keep_the_same_center_and_top_at_fractional_dpi() {
        let area = PhysicalRect {
            position: PhysicalPosition::new(-1920, 0),
            size: PhysicalSize::new(1920, 1080),
        };
        let mut panel: PanelView = serde_json::from_value(json!({
            "owner":"a", "revision":1, "collapsed":false, "data":{}
        }))
        .unwrap();
        let pixels = |(width, height): (f64, f64)| {
            PhysicalSize::new(
                (width * 1.25).round() as u32,
                (height * 1.25).round() as u32,
            )
        };
        let mut old = pixels(panel.size());
        let mut position = PhysicalPosition::new(-960 - old.width as i32 / 2, 32);
        for (name, size) in [
            ("listening", (154., 120.)),
            ("expanded", (412., 120.)),
            ("review", (496., 120.)),
            ("idle", (293., 120.)),
        ] {
            panel.layout = serde_json::from_value(json!(name)).unwrap();
            assert_eq!(panel.size(), size);
            let next = pixels(panel.size());
            position = fit_to_screen(&area, position, old, next);
            assert_eq!(position.x + next.width as i32 / 2, -960);
            assert_eq!(position.y, 32);
            old = next;
        }
        assert!(serde_json::from_value::<PanelLayout>(json!("unknown")).is_err());
    }

    #[test]
    fn expanding_a_docked_panel_respects_negative_monitor_origins() {
        let area = PhysicalRect {
            position: PhysicalPosition::new(-1440, 24),
            size: PhysicalSize::new(1440, 900),
        };
        let old = PhysicalSize::new(360, 76);
        let next = PhysicalSize::new(480, 292);
        assert_eq!(
            fit_to_screen(&area, PhysicalPosition::new(-360, 848), old, next),
            PhysicalPosition::new(-480, 632)
        );
        assert_eq!(
            fit_to_screen(&area, PhysicalPosition::new(-1440, 38), old, next),
            PhysicalPosition::new(-1440, 38)
        );
        assert_eq!(
            fit_to_screen(&area, PhysicalPosition::new(-480, 38), next, old),
            PhysicalPosition::new(-360, 38)
        );
    }
}
