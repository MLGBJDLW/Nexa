//! The local pen owns only a transparent window. No screenshot, pointer
//! coordinates, ink or model message crosses this IPC boundary.
use super::{owns_view, panel, DesktopControlStatusState, WINDOW_LABEL};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{
    ipc::{Channel, JavaScriptChannelId},
    AppHandle, Manager, Monitor, Webview, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};

const LABEL: &str = "fast-drawing";
const INACTIVE: &str = "The drawing surface is no longer available.";

#[derive(Default)]
pub(super) struct Drawing(Mutex<Option<Session>>);

struct Session {
    token: String,
    owner: String,
    epoch: String,
    monitor: Monitor,
    panel: Channel<bool>,
    editor: Option<Channel<bool>>,
    pinned: bool,
    last_seen: Instant,
}

pub(super) fn enabled() -> bool {
    #[cfg(windows)]
    return nexa_core::tools::computer_use_tool::fast_live::annotations_enabled();
    #[cfg(not(windows))]
    false
}

fn permitted(app: &AppHandle, owner: &str, epoch: &str) -> bool {
    enabled()
        && super::snapshot(app).is_empty()
        && app
            .state::<DesktopControlStatusState>()
            .panel
            .snapshot()
            .is_some_and(|view| view.permits_drawing(owner, epoch))
}

fn same_display(a: &Monitor, b: &Monitor) -> bool {
    a.position() == b.position() && a.size() == b.size() && a.scale_factor() == b.scale_factor()
}

// Never hold the state mutex while calling a window API or a JS callback.
pub(super) fn retire(app: &AppHandle, token: &str) {
    let state = app.state::<DesktopControlStatusState>();
    let old = state
        .drawing
        .0
        .lock()
        .ok()
        .and_then(|mut slot| slot.take_if(|session| session.token == token));
    if let Some(old) = old {
        if let Some(view) = app.get_webview_window(LABEL) {
            let _ = view.set_ignore_cursor_events(true);
            let _ = view.hide();
            let _ = view.destroy();
        }
        let _ = old.panel.send(false);
    }
}

impl Drawing {
    pub(super) fn inactive_token(&self, view: Option<&panel::PanelView>) -> Option<String> {
        let slot = self.0.lock().ok()?;
        let s = slot.as_ref()?;
        (!view.is_some_and(|v| v.permits_drawing(&s.owner, &s.epoch))).then(|| s.token.clone())
    }
}

pub(super) fn clear(app: &AppHandle, owner: &str, epoch: &str) {
    let token = app
        .state::<DesktopControlStatusState>()
        .drawing
        .0
        .lock()
        .ok()
        .and_then(|slot| {
            slot.as_ref()
                .filter(|s| s.owner == owner && s.epoch == epoch)
                .map(|s| s.token.clone())
        });
    if let Some(token) = token {
        retire(app, &token);
    }
}

// A failed or reloaded editor must never leave an invisible input barrier.
// Pinned marks are click-through and expire like the agent's annotations.
fn watch(app: AppHandle, token: String, owner: String, epoch: String, monitor: Monitor) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let live = app
                .state::<DesktopControlStatusState>()
                .drawing
                .0
                .lock()
                .ok()
                .and_then(|slot| {
                    let s = slot.as_ref().filter(|s| s.token == token)?;
                    let ttl = if s.pinned {
                        600
                    } else if s.editor.is_some() {
                        10
                    } else {
                        30
                    };
                    Some(s.last_seen.elapsed() < Duration::from_secs(ttl))
                });
            if live.is_none() {
                break;
            }
            if live == Some(false)
                || !permitted(&app, &owner, &epoch)
                || !app.get_webview_window(LABEL).is_some_and(|window| {
                    window
                        .current_monitor()
                        .ok()
                        .flatten()
                        .is_some_and(|now| same_display(&now, &monitor))
                })
            {
                retire(&app, &token);
                break;
            }
        }
    });
}

fn edit(view: &WebviewWindow, monitor: &Monitor) -> tauri::Result<()> {
    // Set physical origin before size so a change of monitor DPI cannot
    // scale coordinates a second time. Origins may be negative.
    view.set_position(*monitor.position())?;
    view.set_size(*monitor.size())?;
    view.set_focusable(true)?;
    view.set_ignore_cursor_events(false)?;
    view.show()?;
    #[cfg(windows)]
    {
        use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::SetForegroundWindow};
        // Do not force focus with a synthesized Alt keystroke.
        let hwnd = view.hwnd()?;
        let _ = unsafe { SetForegroundWindow(HWND(hwnd.0)) };
    }
    Ok(())
}

fn pin(view: &WebviewWindow) -> tauri::Result<()> {
    view.set_ignore_cursor_events(true)?;
    view.set_focusable(false)?;
    #[cfg(windows)]
    {
        use windows::Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow},
        };
        // WS_EX_NOACTIVATE alone leaves the old WebView owning the keyboard.
        // Hand it back only while our editor is still in front.
        let canvas = view.hwnd()?;
        if let Some(bar) = view.app_handle().get_webview_window(WINDOW_LABEL) {
            let panel = bar.hwnd()?;
            if unsafe { GetForegroundWindow() } == HWND(canvas.0) {
                let _ = unsafe { SetForegroundWindow(HWND(panel.0)) };
            }
        }
    }
    Ok(())
}

/// Only the user's idle, visible native panel can start an edit. This also
/// works before the first chat request allocates a workspace.
#[tauri::command]
pub fn fast_drawing_cmd(
    app: AppHandle,
    webview: Webview,
    owner: String,
    epoch: String,
    updates: JavaScriptChannelId,
) -> Result<(), String> {
    if !owns_view(&webview, WINDOW_LABEL)
        || !permitted(&app, &owner, &epoch)
        || !panel::computer_use_bar_enabled_cmd(app.clone())
    {
        return Err(INACTIVE.into());
    }
    let monitor = webview
        .window()
        .current_monitor()
        .ok()
        .flatten()
        .ok_or(INACTIVE)?;
    let state = app.state::<DesktopControlStatusState>();
    let panel: Channel<bool> = updates.channel_on(webview);
    let token = uuid::Uuid::new_v4().to_string();
    {
        let mut slot = state.drawing.0.lock().map_err(|_| INACTIVE)?;
        if let Some(existing) = slot.as_mut() {
            if !existing.pinned
                || existing.owner != owner
                || existing.epoch != epoch
                || !same_display(&existing.monitor, &monitor)
            {
                return Err(INACTIVE.into());
            }
            let editor = existing.editor.clone().ok_or(INACTIVE)?;
            let prior = std::mem::replace(&mut existing.panel, panel);
            let current = existing.token.clone();
            existing.pinned = false;
            existing.last_seen = Instant::now();
            drop(slot);
            drop(prior);
            if editor.send(true).is_err()
                || !app
                    .get_webview_window(LABEL)
                    .is_some_and(|view| edit(&view, &monitor).is_ok())
            {
                retire(&app, &current);
                return Err(INACTIVE.into());
            }
            return Ok(());
        }
        *slot = Some(Session {
            owner: owner.clone(),
            epoch: epoch.clone(),
            token: token.clone(),
            monitor: monitor.clone(),
            panel,
            editor: None,
            pinned: false,
            last_seen: Instant::now(),
        });
    }
    let surface = WebviewWindowBuilder::new(
        &app,
        LABEL,
        WebviewUrl::App(format!("fast-drawing?session={token}").into()),
    )
    .title("Nexa")
    .decorations(false)
    .resizable(false)
    .minimizable(false)
    .maximizable(false)
    .shadow(false)
    .transparent(true)
    .always_on_top(true)
    .content_protected(true)
    .skip_taskbar(true)
    .focused(false)
    .visible(false)
    .build();
    let Ok(view) = surface else {
        retire(&app, &token);
        return Err(INACTIVE.into());
    };
    // A close can be accepted while WebView2 was still creating the editor.
    if !state
        .drawing
        .0
        .lock()
        .is_ok_and(|slot| slot.as_ref().is_some_and(|s| s.token == token))
    {
        let _ = view.destroy();
        return Err(INACTIVE.into());
    }
    if view
        .set_position(*monitor.position())
        .and_then(|_| view.set_size(*monitor.size()))
        .is_err()
    {
        retire(&app, &token);
        return Err(INACTIVE.into());
    }
    watch(app, token, owner, epoch, monitor);
    Ok(())
}

#[tauri::command]
pub fn fast_drawing_surface_cmd(
    app: AppHandle,
    webview: Webview,
    token: String,
    action: String,
    updates: Option<JavaScriptChannelId>,
) -> Result<(), String> {
    if !owns_view(&webview, LABEL) {
        return Err(INACTIVE.into());
    }
    let state = app.state::<DesktopControlStatusState>();
    let mut slot = state.drawing.0.lock().map_err(|_| INACTIVE)?;
    let session = slot.as_mut().filter(|s| s.token == token).ok_or(INACTIVE)?;
    match action.as_str() {
        "close" => {
            drop(slot);
            retire(&app, &token);
            return Ok(());
        }
        "ready" if session.editor.is_none() => {
            session.editor = Some(updates.ok_or(INACTIVE)?.channel_on(webview));
        }
        "keepAlive" if session.editor.is_some() => {
            if !session.pinned {
                session.last_seen = Instant::now();
            }
            return Ok(());
        }
        "pin" if session.editor.is_some() && !session.pinned => session.pinned = true,
        _ => return Err(INACTIVE.into()),
    }
    session.last_seen = Instant::now();
    let (owner, epoch, monitor, panel, pinned) = (
        session.owner.clone(),
        session.epoch.clone(),
        session.monitor.clone(),
        session.panel.clone(),
        session.pinned,
    );
    drop(slot);
    let ok = permitted(&app, &owner, &epoch)
        && app.get_webview_window(LABEL).is_some_and(|view| {
            if pinned {
                pin(&view).is_ok()
            } else {
                #[cfg(windows)]
                {
                    let ui = view.clone();
                    let _ = view.run_on_main_thread(move || super::overlay::attach(&ui));
                }
                edit(&view, &monitor).is_ok()
            }
        });
    if !ok || (pinned && panel.send(true).is_err()) {
        retire(&app, &token);
        return Err(INACTIVE.into());
    }
    Ok(())
}
