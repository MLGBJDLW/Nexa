//! A user-opened editor shares the non-activating Stop window. Its main
//! webview owns the existing chat and live transport. This window has no
//! database, provider credentials, screen stream or independent executor.
use super::{publish_status, DesktopControlStatusState, WINDOW_LABEL};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use tauri::{
    ipc::Channel, AppHandle, Emitter, Manager, PhysicalPosition, PhysicalRect, PhysicalSize,
    Webview, WebviewWindow,
};

pub(super) const EVENT: &str = "desktop-control:panel";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelView {
    owner: String,
    revision: u64,
    collapsed: bool,
    // Plain display data only. The main view supplies no HTML or raw media.
    data: Value,
}

impl PanelView {
    pub(super) fn size(&self) -> (f64, f64) {
        if self.collapsed {
            (360., 76.)
        } else if self.data["reply"].as_str().is_some_and(|s| !s.is_empty())
            || self.data["notice"].as_str().is_some_and(|s| !s.is_empty())
        {
            (480., 292.)
        } else {
            (480., 174.)
        }
    }
}

struct Binding {
    view: PanelView,
    actions: Channel<Value>,
}

#[derive(Default)]
pub(super) struct PanelState {
    active: Mutex<Option<Binding>>,
    focus: AtomicBool,
    interactive: AtomicBool,
}

impl PanelState {
    pub(super) fn snapshot(&self) -> Option<PanelView> {
        self.active
            .lock()
            .ok()?
            .as_ref()
            .map(|binding| binding.view.clone())
    }

    pub(super) fn unavailable(&self) {
        let binding = self.active.lock().ok().and_then(|mut active| active.take());
        if let Some(binding) = binding {
            let _ = binding.actions.send(json!({"kind":"inline"}));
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
        if self.focus.swap(false, Ordering::AcqRel) && view.is_some_and(|view| !view.collapsed) {
            let _ = window.set_focus();
        }
    }
}

pub(super) fn fit_to_screen(
    area: &PhysicalRect<i32, u32>,
    previous: PhysicalPosition<i32>,
    old: PhysicalSize<u32>,
    next: PhysicalSize<u32>,
) -> PhysicalPosition<i32> {
    let x = i64::from(previous.x) + (i64::from(old.width) - i64::from(next.width)) / 2;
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
    if webview.label() != "main"
        || webview.window().label() != "main"
        || owner.is_empty()
        || owner.len() > 128
    {
        return Err("Only the main chat can open Computer Use.".into());
    }
    let state = app.state::<DesktopControlStatusState>();
    let mut active = state.panel.active.lock().map_err(|_| "Panel unavailable")?;
    let mut placement_changed = true;
    if let Some(view) = view {
        if view.owner != owner || !view.data.is_object() {
            return Err("Invalid Computer Use display.".into());
        }
        if let Some(actions) = actions {
            state.panel.focus.store(!view.collapsed, Ordering::Release);
            *active = Some(Binding {
                view,
                actions: actions.channel_on(webview),
            });
        } else if let Some(binding) = active.as_mut().filter(|b| b.view.owner == owner) {
            if view.revision <= binding.view.revision {
                return Ok(true);
            }
            placement_changed = binding.view.size() != view.size();
            if binding.view.collapsed && !view.collapsed {
                state.panel.focus.store(true, Ordering::Release);
            }
            binding.view = view;
        } else {
            return Ok(false);
        }
    } else if active.as_ref().is_some_and(|b| b.view.owner == owner) {
        *active = None;
        state.panel.focus.store(false, Ordering::Release);
    } else {
        return Ok(false);
    }
    drop(active);
    if placement_changed {
        publish_status(&app);
    } else {
        // Streaming text never moves the window or takes keyboard focus.
        app.emit_to(WINDOW_LABEL, EVENT, state.panel.snapshot())
            .map_err(|e| e.to_string())?;
    }
    Ok(true)
}

#[tauri::command]
pub fn read_computer_use_panel_cmd(
    app: AppHandle,
    webview: Webview,
) -> Result<Option<PanelView>, String> {
    if webview.label() != WINDOW_LABEL || webview.window().label() != WINDOW_LABEL {
        return Err("Unknown panel".into());
    }
    Ok(app.state::<DesktopControlStatusState>().panel.snapshot())
}

#[tauri::command]
pub fn computer_use_panel_action_cmd(
    app: AppHandle,
    webview: Webview,
    owner: String,
    action: Value,
) -> Result<(), String> {
    if webview.label() != WINDOW_LABEL || webview.window().label() != WINDOW_LABEL {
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
        Some("submit" | "stop" | "voice" | "mute" | "collapse" | "expand" | "close" | "clear") => {
            channel.send(action).map_err(|e| e.to_string())
        }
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
    if webview.label() != "main" || webview.window().label() != "main" {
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
    }
}
