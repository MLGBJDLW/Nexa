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

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelView {
    owner: String,
    revision: u64,
    collapsed: bool,
    // Plain display data only. The main view supplies no HTML or raw media.
    data: Value,
    // The status renderer measures its own content, including menus and local
    // error messages. A streamed chat update cannot reset the measured size.
    #[serde(skip)]
    height: Option<u16>,
}

impl PanelView {
    pub(super) fn size(&self) -> (f64, f64) {
        if self.collapsed {
            (284., self.height.unwrap_or(68).into())
        } else {
            (496., self.height.unwrap_or(76).into())
        }
    }

    fn measure(&mut self, height: f64) -> Result<bool, String> {
        if !height.is_finite() || height <= 0. {
            return Err("Invalid Computer Use height.".into());
        }
        let old = self.size();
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
        }
        *self = next;
        Some(changed)
    }
}

struct Binding {
    view: PanelView,
    actions: Channel<Value>,
    request_focus: bool,
}

type Renderer = Arc<Channel<Option<PanelView>>>;

#[derive(Default)]
pub(super) struct PanelState {
    active: Mutex<Option<Binding>>,
    updates: Mutex<Option<Renderer>>,
    interactive: AtomicBool,
    resizing: AtomicBool,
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
        self.active.lock().ok()?.take()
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
            let channel = self
                .active
                .lock()
                .ok()
                .and_then(|active| active.as_ref().map(|binding| binding.actions.clone()));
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
        self.forget_renderer();
        self.interactive.store(false, Ordering::Release);
        if let Some(binding) = self.detach() {
            if binding.request_focus
                || !binding.view.collapsed
                || binding.view.data["voiceId"].is_string()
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
        let channel = self
            .active
            .lock()
            .ok()
            .and_then(|active| active.as_ref().map(|binding| binding.actions.clone()));
        if let Some(channel) = channel {
            let _ = channel.send(json!({"kind":"nativeClose"}));
        }
    }

    pub(super) fn sync_focusability(&self, window: &WebviewWindow, view: Option<&PanelView>) {
        let enabled = view.is_some_and(|view| !view.collapsed);
        if self.interactive.load(Ordering::Acquire) != enabled
            && window.set_focusable(enabled).is_ok()
        {
            self.interactive.store(enabled, Ordering::Release);
        }
    }

    pub(super) fn focus_on_request(&self, window: &WebviewWindow, view: Option<&PanelView>) {
        let Some(view) = view.filter(|view| !view.collapsed) else {
            return;
        };
        // A queued paint for the previous owner must never steal the new
        // owner's focus request or activate an editor already folded again.
        let focus = self.active.lock().is_ok_and(|mut active| {
            active.as_mut().is_some_and(|binding| {
                binding.view.owner == view.owner
                    && !binding.view.collapsed
                    && std::mem::take(&mut binding.request_focus)
            })
        });
        if focus {
            let _ = window.set_focus();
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
        i64::from(previous.x) + (i64::from(old.width) - i64::from(next.width)) / 2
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
    let mut placement_changed = true;
    let mut retired = None;
    if let Some(view) = view {
        if view.owner != owner || !view.data.is_object() {
            return Err("Invalid Computer Use display.".into());
        }
        if let Some(actions) = actions {
            if active.as_ref().is_some_and(|binding| {
                binding.view.owner == owner && binding.view.revision >= view.revision
            }) {
                return Ok(true);
            }
            retired = active.replace(Binding {
                request_focus: !view.collapsed,
                view,
                actions: actions.channel_on(webview),
            });
        } else if let Some(binding) = active.as_mut().filter(|b| b.view.owner == owner) {
            let Some(changed) = binding.view.update(view) else {
                return Ok(true);
            };
            placement_changed = changed;
            if changed {
                binding.request_focus = !binding.view.collapsed;
            }
        } else {
            return Ok(false);
        }
    } else if active.as_ref().is_some_and(|b| b.view.owner == owner) {
        retired = active.take();
    } else {
        return Ok(false);
    }
    drop(active);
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
    let changed = binding.view.measure(height)?;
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
        .as_ref()
        .filter(|binding| binding.view.owner == owner)
        .map(|binding| binding.actions.clone())
        .ok_or("This Computer Use session ended")?;
    match action["kind"].as_str() {
        Some("drag") => webview.window().start_dragging().map_err(|e| e.to_string()),
        Some("chat" | "settings" | "source") => {
            crate::show_main_window(&app);
            channel.send(action).map_err(|e| e.to_string())
        }
        Some(
            "submit" | "stop" | "startVoice" | "endVoice" | "setMute" | "startDictation"
            | "finishDictation" | "cancelDictation" | "collapse" | "expand" | "close" | "clear"
            | "detach",
        ) => channel.send(action).map_err(|e| e.to_string()),
        _ => Err("Unsupported Computer Use control".into()),
    }
}

#[tauri::command]
pub fn dismiss_computer_use_guides_cmd(
    app: AppHandle,
    webview: Webview,
    owner: String,
    conversation_id: Option<String>,
) -> Result<(), String> {
    if !owns_view(&webview, "main") {
        return Err("Only the main chat can clear Computer Use guides.".into());
    }
    let state = app.state::<DesktopControlStatusState>();
    if !state
        .panel
        .snapshot()
        .is_some_and(|view| view.owner == owner)
    {
        return Err("This Computer Use session ended".into());
    }
    if let Some(browser) = app.try_state::<crate::browser::BrowserState>() {
        browser.dismiss_guides(conversation_id.as_deref());
    }
    let _ = nexa_core::tools::computer_use_tool::dismiss_highlight();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn only_current_panel_content_can_change_a_measured_layout() {
        let view = |owner: &str, revision: u64, collapsed: bool| {
            serde_json::from_value::<PanelView>(json!({
                "owner":owner, "revision":revision,"collapsed":collapsed,
                "height":9999,"data":{"reply":"text"}
            }))
            .unwrap()
        };
        let mut panel = view("a", 1, false);
        assert_eq!(panel.size(), (496., 76.));
        assert!(panel.measure(193.4).unwrap());
        assert!(!panel.measure(193.8).unwrap());
        assert_eq!(panel.update(view("a", 2, false)), Some(false));
        assert_eq!(panel.update(view("a", 1, true)), None);
        assert_eq!(panel.update(view("b", 3, true)), None);
        assert_eq!(panel.size(), (496., 194.));
        assert_eq!(panel.update(view("a", 3, true)), Some(true));
        assert_eq!(panel.size(), (284., 68.));
        assert!(panel.measure(9999.).unwrap());
        assert_eq!(panel.size(), (284., 430.));
        assert!(panel.measure(f64::NAN).is_err());
        assert!(panel.measure(0.).is_err());
        assert!(serde_json::to_value(&panel)
            .unwrap()
            .get("height")
            .is_none());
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
