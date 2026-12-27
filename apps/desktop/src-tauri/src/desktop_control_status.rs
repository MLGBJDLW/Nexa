//! A non-activating desktop indicator projected from committed tool events.
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Mutex,
};

use nexa_core::agent_run::{AgentRunEvent, AgentRunEventKind, AgentRunPhase};
use serde::Serialize;
use tauri::{
    webview::{PageLoadEvent, PageLoadPayload},
    AppHandle, Emitter, EventTarget, Manager, PhysicalPosition, PhysicalRect, PhysicalSize,
    Webview, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};

const WINDOW_LABEL: &str = "desktop-control-status";
const EVENT_NAME: &str = "desktop-control:status";
#[cfg(windows)]
pub(crate) mod cursor;
#[cfg(windows)]
mod overlay;
pub mod panel;
pub mod reply;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DesktopControlActivity {
    conversation_id: String,
    run_id: String,
    turn_id: Option<String>,
    call_id: String,
    tool_name: String,
    window_id: Option<u64>,
    phase: DesktopControlPhase,
    gesture: Option<&'static str>,
    path: Vec<&'static str>,
}

// The overlay only receives icons from a closed vocabulary. Text, file names,
// coordinates, titles and observation tokens never become part of the trail.
fn gesture(action: &str) -> Option<&'static str> {
    match action {
        "move_mouse" => Some("move"),
        "highlight" => Some("highlight"),
        "click" | "invoke" => Some("click"),
        "drag" => Some("drag"),
        "scroll" => Some("scroll"),
        "type_text" | "set_value" | "key" => Some("keyboard"),
        "expand" | "collapse" | "focus_window" => Some("window"),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum DesktopControlPhase {
    Controlling,
    Moving,
    Committing,
    Verifying,
    Waiting,
}

struct ControlScope {
    current: DesktopControlActivity,
    pending: VecDeque<DesktopControlActivity>,
    recent: VecDeque<&'static str>,
    yield_when_idle: bool,
}

#[derive(Default)]
struct Projection {
    active: BTreeMap<String, ControlScope>,
    stopped: BTreeSet<String>,
}

impl Projection {
    fn apply(&mut self, conversation_id: &str, event: &AgentRunEvent) -> bool {
        if matches!(
            event.kind,
            AgentRunEventKind::Done | AgentRunEventKind::Error
        ) {
            self.stopped.remove(&event.run_id);
            return self.active.remove(&event.run_id).is_some();
        }
        if self.stopped.contains(&event.run_id) {
            return false;
        }
        if matches!(
            event.phase,
            AgentRunPhase::Paused | AgentRunPhase::AwaitingUserInput
        ) {
            return self.active.remove(&event.run_id).is_some();
        }
        if !matches!(
            event.kind,
            AgentRunEventKind::ToolStarted
                | AgentRunEventKind::ToolProgress
                | AgentRunEventKind::ToolCompleted
        ) {
            return false;
        }
        let run = event.payload.get("run").unwrap_or(&event.payload);
        let Some(call_id) = run.get("callId").and_then(serde_json::Value::as_str) else {
            return false;
        };
        if event.kind == AgentRunEventKind::ToolCompleted {
            let Some(scope) = self.active.get_mut(&event.run_id) else {
                return false;
            };
            let Some(index) = scope
                .pending
                .iter()
                .position(|call| call.call_id == call_id)
            else {
                return false;
            };
            let completed = scope.pending.remove(index).expect("pending control exists");
            let failed = matches!(
                run.get("status")
                    .and_then(serde_json::Value::as_str)
                    .or(event.status.as_deref()),
                Some("failed" | "declined" | "cancelled" | "timedOut" | "timed_out")
            );
            if let Some(icon) = completed.gesture.filter(|_| !failed) {
                if scope.recent.len() == 3 {
                    scope.recent.pop_front();
                }
                scope.recent.push_back(icon);
            }
            if scope.pending.is_empty() {
                if failed || scope.yield_when_idle {
                    self.active.remove(&event.run_id);
                } else {
                    scope.current = completed;
                    scope.current.phase = DesktopControlPhase::Waiting;
                }
                return true;
            }
            if scope.current.call_id == call_id {
                scope.current = scope
                    .pending
                    .front()
                    .expect("another control remains")
                    .clone();
                return true;
            }
            return false;
        }
        // A streaming ToolStarted can contain only a preparing draft. The
        // complete Running transition arrives as ToolProgress after admission.
        if run
            .get("status")
            .and_then(serde_json::Value::as_str)
            .or(event.status.as_deref())
            != Some("running")
        {
            return false;
        }
        let Some(tool_name) = run.get("toolName").and_then(serde_json::Value::as_str) else {
            return false;
        };
        let arguments = run.get("arguments").and_then(serde_json::Value::as_str);
        // Committed events contain audit-safe arguments. Classifying the
        // visible native Stop surface needs only the public target and action,
        // never the redacted token or typed input, and grants no input rights.
        let route = nexa_core::tools::unified_control::route_receipt_str(tool_name, arguments);
        let execution_tool = route.as_ref().map_or(tool_name, |route| route.tool_name);
        if execution_tool == "computer_observe"
            || (execution_tool != "computer_control" && run["capabilities"]["readOnly"] == true)
        {
            return false;
        }
        if execution_tool != "computer_control" {
            if let Some(scope) = self.active.get_mut(&event.run_id) {
                if tool_name == "computer_use"
                    && scope.pending.iter().any(|call| call.call_id == call_id)
                {
                    return false;
                }
                if scope.pending.is_empty() {
                    return self.active.remove(&event.run_id).is_some();
                }
                // The scheduler announces a whole batch before executing it.
                // An unrelated announcement cannot hide Stop during input.
                scope.yield_when_idle = true;
            }
            return false;
        }
        let previous = self
            .active
            .get(&event.run_id)
            .and_then(|scope| scope.pending.iter().find(|call| call.call_id == call_id));
        let legacy_arguments = if route.is_none() {
            arguments.and_then(|args| serde_json::from_str::<serde_json::Value>(args).ok())
        } else {
            None
        };
        let arguments = route
            .as_ref()
            .map(|route| &route.arguments)
            .or(legacy_arguments.as_ref());
        let activity = DesktopControlActivity {
            conversation_id: conversation_id.into(),
            run_id: event.run_id.clone(),
            turn_id: (!event.turn_id.is_empty())
                .then(|| event.turn_id.clone())
                .or_else(|| previous.and_then(|call| call.turn_id.clone())),
            call_id: call_id.into(),
            // The indicator is an internal native-control projection; the
            // original ToolRun event continues to identify computer_use.
            tool_name: execution_tool.into(),
            gesture: arguments
                .and_then(|args| args.get("action")?.as_str())
                .and_then(gesture)
                .or_else(|| previous.and_then(|call| call.gesture)),
            path: Vec::new(),
            phase: match run
                .pointer("/artifacts/activity/payload/phase")
                .and_then(serde_json::Value::as_str)
            {
                Some("moving") => DesktopControlPhase::Moving,
                Some("committing") => DesktopControlPhase::Committing,
                Some("waiting") => DesktopControlPhase::Verifying,
                _ => previous
                    .map(|call| call.phase.clone())
                    .unwrap_or(DesktopControlPhase::Controlling),
            },
            window_id: arguments
                .and_then(|args| args.get("window_id").and_then(serde_json::Value::as_u64))
                .or_else(|| previous.and_then(|call| call.window_id)),
        };
        if let Some(scope) = self.active.get_mut(&event.run_id) {
            let was_idle = scope.pending.is_empty();
            if let Some(pending) = scope
                .pending
                .iter_mut()
                .find(|call| call.call_id == call_id)
            {
                *pending = activity.clone();
            } else {
                scope.pending.push_back(activity.clone());
            }
            if was_idle {
                scope.yield_when_idle = false;
            }
            if was_idle || scope.current.call_id == call_id {
                let changed = scope.current != activity;
                scope.current = activity;
                return changed;
            }
            return false;
        }
        self.active.insert(
            event.run_id.clone(),
            ControlScope {
                current: activity.clone(),
                pending: VecDeque::from([activity]),
                recent: VecDeque::new(),
                yield_when_idle: false,
            },
        );
        true
    }

    fn snapshot(&self) -> Vec<DesktopControlActivity> {
        let mut values = self
            .active
            .values()
            .map(|scope| {
                let mut item = scope.current.clone();
                item.path = scope.recent.iter().copied().collect();
                if item.phase != DesktopControlPhase::Waiting {
                    if let Some(icon) = item.gesture {
                        if item.path.len() == 3 {
                            item.path.remove(0);
                        }
                        item.path.push(icon);
                    }
                }
                item
            })
            .collect::<Vec<_>>();
        values.sort_by_key(|item| match item.phase {
            DesktopControlPhase::Controlling
            | DesktopControlPhase::Moving
            | DesktopControlPhase::Committing
            | DesktopControlPhase::Verifying => 0,
            DesktopControlPhase::Waiting => 1,
        });
        values
    }
}

#[derive(Default)]
pub struct DesktopControlStatusState {
    projection: Mutex<Projection>,
    creating: AtomicBool,
    visibility_epoch: AtomicU64,
    panel: panel::PanelState,
    replies: reply::Replies,
}

fn top_center(
    area: &PhysicalRect<i32, u32>,
    size: PhysicalSize<u32>,
    scale: f64,
    interactive: bool,
) -> PhysicalPosition<i32> {
    // The editor and its pet clear the usual tab strip. Passive emergency
    // Stop stays near the edge without displacing a user-parked controller.
    let inset = if interactive { 36.0 } else { 12.0 };
    PhysicalPosition::new(
        area.position
            .x
            .saturating_add((area.size.width.saturating_sub(size.width) / 2) as i32),
        area.position.y.saturating_add(
            ((inset * scale).round() as u32).min(area.size.height.saturating_sub(size.height))
                as i32,
        ),
    )
}

#[cfg(target_os = "windows")]
fn target_center(window_id: Option<u64>) -> Option<(f64, f64)> {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let mut rect = RECT::default();
    unsafe { GetWindowRect(HWND(window_id? as usize as *mut _), &mut rect) }.ok()?;
    Some((
        (f64::from(rect.left) + f64::from(rect.right)) / 2.0,
        (f64::from(rect.top) + f64::from(rect.bottom)) / 2.0,
    ))
}

#[cfg(not(target_os = "windows"))]
fn target_center(_window_id: Option<u64>) -> Option<(f64, f64)> {
    None
}

fn place_status(
    window: &tauri::WebviewWindow,
    window_id: Option<u64>,
    visible: bool,
    panel: Option<&panel::PanelView>,
) {
    let current = visible
        .then(|| window.current_monitor().ok().flatten())
        .flatten();
    // Respect a parked interactive editor, including its monitor, while the
    // passive emergency Stop can follow the active desktop target.
    let monitor = if panel.is_some() {
        current.clone().or_else(|| {
            let cursor = window.cursor_position().ok()?;
            window.monitor_from_point(cursor.x, cursor.y).ok().flatten()
        })
    } else {
        target_center(window_id)
            .and_then(|(x, y)| window.monitor_from_point(x, y).ok().flatten())
            .or_else(|| current.clone())
    }
    .or_else(|| window.primary_monitor().ok().flatten());
    if let Some(monitor) = monitor {
        let (width, height) = panel.map_or((350., 76.), panel::PanelView::size);
        let area = monitor.work_area();
        let size = PhysicalSize::new(
            ((width * monitor.scale_factor()).round() as u32).min(area.size.width),
            ((height * monitor.scale_factor()).round() as u32).min(area.size.height),
        );
        // A phase change must never move a parked panel over the next click.
        let old_size = window.outer_size().ok();
        let old_position = window.outer_position().ok();
        let same_monitor = current
            .as_ref()
            .is_some_and(|here| here.position() == monitor.position());
        let position = old_position
            .zip(old_size)
            .filter(|(_, old)| same_monitor && (panel.is_some() || *old == size))
            .map(|(p, old)| panel::fit_to_screen(area, p, old, size))
            .unwrap_or_else(|| top_center(area, size, monitor.scale_factor(), panel.is_some()));
        // Move first. Crossing to a display with a different DPI can change
        // the native frame size even before the next DOM measurement.
        if old_position != Some(position) {
            let _ = window.set_position(position);
        }
        if !same_monitor || old_size != Some(size) {
            let _ = window.set_size(size);
        }
        #[cfg(windows)]
        if !same_monitor || old_size != Some(size) || !visible || panel.is_none() {
            overlay::fit_pet_region(
                window,
                size,
                monitor.scale_factor(),
                panel.is_some_and(panel::PanelView::has_pet),
            );
        }
    }
}

pub fn initialize(app: &AppHandle) {
    app.manage(DesktopControlStatusState::default());
}

// The main webview stays authoritative when a Browser Workspace child is
// attached. WebviewWindow extraction would reject both at that point.
fn owns_view<R: tauri::Runtime>(webview: &Webview<R>, label: &str) -> bool {
    webview.label() == label && webview.window().label() == label
}

fn check_control_view(webview: &Webview) -> Result<(), String> {
    if owns_view(webview, "main") || owns_view(webview, WINDOW_LABEL) {
        Ok(())
    } else {
        Err("Computer Use controls are only available in the main chat or its panel.".into())
    }
}

/// A reload destroys the renderer that owned the return channel. Retire its
/// reply and draft before dispatching events into the replacement renderer.
pub fn on_page_load(webview: &Webview, payload: &PageLoadPayload<'_>) {
    if !matches!(payload.event(), PageLoadEvent::Started)
        || !matches!(webview.label(), "main" | WINDOW_LABEL)
        || webview.label() != webview.window().label()
    {
        return;
    }
    let Some(state) = webview.try_state::<DesktopControlStatusState>() else {
        return;
    };
    match webview.label() {
        "main" if state.panel.forget_main_view() => {
            reply::clear(webview.app_handle());
            publish_status(webview.app_handle());
        }
        WINDOW_LABEL => state.panel.forget_renderer(),
        _ => {}
    }
}

pub fn on_window_event(app: &AppHandle, label: &str, event: &WindowEvent) {
    if !matches!(label, WINDOW_LABEL | "main")
        || !matches!(
            event,
            WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed
        )
    {
        return;
    }
    let Some(state) = app.try_state::<DesktopControlStatusState>() else {
        return;
    };
    match (label, event) {
        (WINDOW_LABEL, WindowEvent::CloseRequested { api, .. }) => {
            // The shared surface must keep the native emergency stop available.
            api.prevent_close();
            state.panel.request_close();
        }
        ("main", WindowEvent::Destroyed) => {
            #[cfg(windows)]
            cursor::sync(false);
            state.panel.forget_main_view();
            reply::clear(app);
        }
        (WINDOW_LABEL, WindowEvent::Destroyed) => {
            #[cfg(windows)]
            cursor::sync(false);
            #[cfg(target_os = "windows")]
            nexa_core::tools::computer_use_tool::register_desktop_status_window(0);
            state.panel.unavailable(app);
            // The run-event hook is called after Tauri has removed the old
            // window. Only a still-active native session needs a replacement.
            if app.get_webview("main").is_some() && !snapshot(app).is_empty() {
                publish_status(app);
            }
        }
        _ => {}
    }
}

fn build_status_window(app: &AppHandle) -> bool {
    match WebviewWindowBuilder::new(
        app,
        WINDOW_LABEL,
        WebviewUrl::App("desktop-control-status".into()),
    )
    .title("Nexa Computer Use")
    .inner_size(350.0, 76.0)
    .resizable(false)
    .minimizable(false)
    .maximizable(false)
    .decorations(false)
    .shadow(false)
    .transparent(true)
    .always_on_top(true)
    .visible_on_all_workspaces(true)
    .skip_taskbar(true)
    .focused(false)
    .focusable(false)
    .visible(false)
    .build()
    {
        Ok(window) => {
            #[cfg(target_os = "windows")]
            if let Ok(handle) = window.hwnd() {
                let ui = app.clone();
                nexa_core::tools::computer_use_tool::register_desktop_status_window_on_ui(
                    handle.0 as usize as u64,
                    move |task| {
                        let _ = ui.run_on_main_thread(task);
                    },
                );
            }
            #[cfg(not(target_os = "windows"))]
            let _ = window;
            true
        }
        Err(error) => {
            log::warn!("Could not create computer-use status window: {error}");
            false
        }
    }
}

pub fn observe_committed_event(app: &AppHandle, conversation_id: &str, event: &AgentRunEvent) {
    crate::browser::state::clear_finished_pointer(app, conversation_id, event);
    if matches!(
        event.kind,
        AgentRunEventKind::Done | AgentRunEventKind::Error
    ) {
        if !event.turn_id.is_empty() {
            nexa_core::tools::computer_use_tool::release_desktop_session(
                conversation_id,
                &event.turn_id,
            );
        }
    }
    if !matches!(
        event.kind,
        AgentRunEventKind::ToolStarted
            | AgentRunEventKind::ToolCompleted
            | AgentRunEventKind::ToolProgress
            | AgentRunEventKind::Done
            | AgentRunEventKind::Error
            | AgentRunEventKind::Status
    ) {
        return;
    }
    let Some(state) = app.try_state::<DesktopControlStatusState>() else {
        return;
    };
    let changed = state
        .projection
        .lock()
        .map(|mut state| state.apply(conversation_id, event))
        .unwrap_or(false);
    if !changed {
        return;
    }
    publish_status(app);
}

fn publish_status(app: &AppHandle) {
    let handle = app.clone();
    // Never create/show native windows or wait on the main thread from the
    // durable outbox writer. Read the newest projection when the UI runs.
    if let Err(error) = app.run_on_main_thread(move || {
        let Some(state) = handle.try_state::<DesktopControlStatusState>() else {
            return;
        };
        let activities = snapshot(&handle);
        let panel = state.panel.snapshot();
        #[cfg(target_os = "windows")]
        {
            cursor::sync(
                !activities.is_empty() || panel.as_ref().is_some_and(|view| !view.collapsed),
            );
            let ui = handle.clone();
            nexa_core::tools::computer_use_tool::set_desktop_control_targets(
                &activities
                    .iter()
                    .map(|activity| activity.window_id.unwrap_or_default())
                    .collect::<Vec<_>>(),
                // The Fast bar persists between short actions. Keep the
                // Stop control and pointer without flashing monitor edges.
                activities
                    .iter()
                    .any(|a| !a.conversation_id.starts_with("fast-control-")),
                move |task| {
                    let _ = ui.run_on_main_thread(task);
                },
            );
        }
        if state.creating.load(Ordering::Acquire) {
            return;
        }
        let Some(window) = handle.get_webview_window(WINDOW_LABEL) else {
            // WebView2 creation can deadlock inside a synchronous UI callback.
            // Coalesce all updates until registration has finished, then read
            // the current projection, including any Stop received during load.
            if (panel.is_some() || !activities.is_empty())
                && !state.creating.swap(true, Ordering::AcqRel)
            {
                let app = handle.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    let created = build_status_window(&app);
                    app.state::<DesktopControlStatusState>()
                        .creating
                        .store(false, Ordering::Release);
                    if created {
                        publish_status(&app);
                    } else {
                        app.state::<DesktopControlStatusState>()
                            .panel
                            .unavailable(&app);
                    }
                });
            }
            return;
        };
        let _ = window.emit_to(EventTarget::webview(WINDOW_LABEL), EVENT_NAME, &activities);
        state.panel.send(panel.clone());
        let visible = window.is_visible().unwrap_or(false);
        #[cfg(windows)]
        if !visible {
            // The window is created on a worker. Install the subclass here
            // on its owning UI thread, before the first show.
            overlay::attach(&window);
        }
        state.panel.sync_focusability(&window, panel.as_ref());
        let epoch = state.visibility_epoch.fetch_add(1, Ordering::Relaxed) + 1;
        if activities.is_empty() && panel.is_none() {
            if visible {
                let _ = window.hide();
            }
            retire_idle_status(handle.clone(), epoch);
        } else {
            place_status(
                &window,
                activities.first().and_then(|activity| activity.window_id),
                visible,
                panel.as_ref(),
            );
            if !visible {
                let _ = window.show();
            }
            state.panel.focus_on_request(&window, panel.as_ref());
        }
    }) {
        log::warn!("Could not update computer-use status window: {error}");
    }
}

fn retire_idle_status(app: AppHandle, epoch: u64) {
    tauri::async_runtime::spawn(async move {
        // Reuse the same renderer across consecutive tools and short pauses.
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        let ui = app.clone();
        let _ = app.run_on_main_thread(move || {
            let state = ui.state::<DesktopControlStatusState>();
            if state.visibility_epoch.load(Ordering::Relaxed) != epoch
                || !snapshot(&ui).is_empty()
                || state.panel.snapshot().is_some()
            {
                return;
            }
            if let Some(window) = ui.get_webview_window(WINDOW_LABEL) {
                if let Err(error) = window.destroy() {
                    log::warn!("Could not release idle computer-use window: {error}");
                }
            }
        });
    });
}

fn snapshot(app: &AppHandle) -> Vec<DesktopControlActivity> {
    app.try_state::<DesktopControlStatusState>()
        .and_then(|state| state.projection.lock().ok().map(|state| state.snapshot()))
        .unwrap_or_default()
}

#[tauri::command]
pub fn desktop_control_status_cmd(webview: Webview) -> Result<Vec<DesktopControlActivity>, String> {
    check_control_view(&webview)?;
    Ok(snapshot(webview.app_handle()))
}

#[tauri::command]
pub fn set_desktop_control_appearance_cmd(webview: Webview, accent: [u8; 3], reduced_motion: bool) {
    // Secondary windows may hydrate an older local appearance before the
    // registry arrives. The main theme provider owns the native projection.
    if !owns_view(&webview, "main") {
        return;
    }
    nexa_core::agent_pointer::configure(accent, reduced_motion);
    if let Some(browser) = webview
        .app_handle()
        .try_state::<crate::browser::state::BrowserState>()
    {
        browser.refresh_pointer_appearance();
    }
    publish_status(webview.app_handle());
}

#[tauri::command]
pub async fn stop_desktop_control_cmd(
    app: AppHandle,
    webview: Webview,
    approvals: tauri::State<'_, crate::commands::ApprovalState>,
    conversation_id: String,
    run_id: String,
) -> Result<(), String> {
    check_control_view(&webview)?;
    let state = app.state::<DesktopControlStatusState>();
    {
        let mut projection = state
            .projection
            .lock()
            .map_err(|_| "Computer Use status is unavailable")?;
        let Some(activity) = projection
            .active
            .get(&run_id)
            .map(|scope| &scope.current)
            .filter(|activity| activity.conversation_id == conversation_id)
        else {
            return Ok(());
        };
        let turn_id = activity
            .turn_id
            .as_deref()
            .ok_or("Computer Use turn identity is unavailable")?;
        nexa_core::tools::computer_use_tool::stop_desktop_session(&conversation_id, turn_id);
        projection.active.remove(&run_id);
        projection.stopped.insert(run_id.clone());
    }
    // A pending desktop permission belongs to the same stopped scope. Resolve
    // only those requests; shell/file approvals and the chat stay alive.
    let mut pending = approvals.pending.lock().await;
    let ids = pending
        .iter()
        .filter(|(_, approval)| {
            approval.task_run_id == run_id
                && matches!(
                    approval.request.tool_name.as_str(),
                    "computer_control" | "computer_observe" | "nexa_desktop"
                )
        })
        .map(|(id, _)| id.clone())
        .collect::<Vec<_>>();
    for id in ids {
        if let Some(approval) = pending.remove(&id) {
            let _ = approval
                .sender
                .send(nexa_core::approval::ApprovalDecision::Deny);
        }
    }
    drop(pending);
    publish_status(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_core::agent_run::AgentRunPhase;

    #[test]
    fn status_is_centered_on_target_work_area_with_negative_origins_and_dpi() {
        let area = PhysicalRect {
            position: PhysicalPosition::new(-2560, 40),
            size: PhysicalSize::new(2560, 1400),
        };
        let position = top_center(&area, PhysicalSize::new(525, 114), 1.5, false);
        assert_eq!(position, PhysicalPosition::new(-1543, 58));
        let editor = top_center(&area, PhysicalSize::new(525, 114), 1.5, true);
        assert_eq!(editor, PhysicalPosition::new(-1543, 94));
        assert_eq!(top_center(&area, area.size, 2.0, true), area.position);
        assert_eq!(
            top_center(&area, PhysicalSize::new(3000, 114), 1.0, false).x,
            -2560
        );
    }

    fn event(run: &str, kind: AgentRunEventKind, call: &str, tool: &str) -> AgentRunEvent {
        let mut event = AgentRunEvent::status_update(
            run,
            None,
            1,
            AgentRunPhase::Tooling,
            tool,
            Some("running"),
            None,
        );
        event.kind = kind;
        event.payload = serde_json::json!({"run":{"callId":call,"toolName":tool}});
        event
    }

    #[test]
    fn observation_and_browser_tools_do_not_start_desktop_control() {
        for tool in ["computer_observe", "browser", "browser_action", "read_file"] {
            let mut state = Projection::default();
            assert!(
                !state.apply(
                    "chat",
                    &event("run", AgentRunEventKind::ToolStarted, "call", tool)
                ),
                "{tool} must not announce desktop takeover"
            );
            assert!(state.snapshot().is_empty());
        }
    }

    #[test]
    fn unified_window_input_keeps_the_existing_stop_surface_through_observation_and_progress() {
        for action in ["click", "type", "press", "drag", "highlight"] {
            let mut state = Projection::default();
            let mut control = event(
                "run",
                AgentRunEventKind::ToolStarted,
                "control",
                "computer_use",
            );
            let args = serde_json::json!({"action":action,"target":{"kind":"window","window_id":42},"observation_id":"before","text":"private input"});
            control.payload["run"]["arguments"] = serde_json::json!(
                nexa_core::tool_argument_projection::audit_safe_arguments_string(
                    "computer_use",
                    &args.to_string()
                )
            );
            assert!(state.apply("chat", &control));
            assert_eq!(state.snapshot()[0].tool_name, "computer_control");
            assert_eq!(state.snapshot()[0].window_id, Some(42));
            let snapshot = state.snapshot();
            assert_eq!(snapshot[0].path.len(), 1);
            assert!(!serde_json::to_string(&snapshot)
                .unwrap()
                .contains("private input"));
            assert_eq!(control.payload["run"]["toolName"], "computer_use");

            let mut observe = event(
                "run",
                AgentRunEventKind::ToolStarted,
                "observe",
                "computer_use",
            );
            let args = serde_json::json!({"action":"observe","target":{"kind":"window","window_id":42},"observation_id":"redacted observation token"});
            observe.payload["run"]["arguments"] = serde_json::json!(
                nexa_core::tool_argument_projection::audit_safe_arguments_string(
                    "computer_use",
                    &args.to_string()
                )
            );
            assert!(!state.apply("chat", &observe));
            control.kind = AgentRunEventKind::ToolProgress;
            control.payload["run"]["arguments"] = serde_json::json!("incomplete progress");
            assert!(!state.apply("chat", &control));
            assert_eq!(
                state.snapshot().len(),
                1,
                "progress cannot hide Stop during input"
            );
            control.kind = AgentRunEventKind::ToolCompleted;
            control.payload["run"]["status"] = serde_json::json!("completed");
            assert!(state.apply("chat", &control));
            assert_eq!(state.snapshot()[0].phase, DesktopControlPhase::Waiting);
            let mut read = event(
                "run",
                AgentRunEventKind::ToolStarted,
                "context",
                "read_file",
            );
            read.payload["run"]["capabilities"] = serde_json::json!({"readOnly":true});
            assert!(!state.apply("chat", &read));
            assert_eq!(state.snapshot()[0].window_id, Some(42));
            control.kind = AgentRunEventKind::Done;
            assert!(state.apply("chat", &control));
            assert!(state.snapshot().is_empty());
        }
        let mut state = Projection::default();
        let mut browser = event(
            "run",
            AgentRunEventKind::ToolStarted,
            "browser",
            "computer_use",
        );
        browser.payload["run"]["arguments"] = serde_json::json!(
            r#"{"action":"click","target":{"kind":"browser","session_id":"s","tab_id":"t"}}"#
        );
        assert!(!state.apply("chat", &browser));
        assert!(
            state.snapshot().is_empty(),
            "browser input uses its own visible takeover controls"
        );
    }

    #[test]
    fn worker_phases_survive_heartbeats_and_terminal_completion() {
        let mut state = Projection::default();
        let mut update = event(
            "run",
            AgentRunEventKind::ToolProgress,
            "call",
            "computer_control",
        );
        update.payload["run"]["artifacts"] =
            serde_json::json!({"activity":{"payload":{"phase":"moving"}}});
        assert!(state.apply("chat", &update));
        assert_eq!(state.snapshot()[0].phase, DesktopControlPhase::Moving);
        update.payload["run"]["artifacts"] = serde_json::Value::Null;
        state.apply("chat", &update);
        assert_eq!(state.snapshot()[0].phase, DesktopControlPhase::Moving);
        update.payload["run"]["artifacts"] =
            serde_json::json!({"activity":{"payload":{"phase":"waiting"}}});
        state.apply("chat", &update);
        assert_eq!(state.snapshot()[0].phase, DesktopControlPhase::Verifying);
        state.apply(
            "chat",
            &event(
                "run",
                AgentRunEventKind::ToolCompleted,
                "call",
                "computer_control",
            ),
        );
        assert_eq!(state.snapshot()[0].phase, DesktopControlPhase::Waiting);
    }

    #[test]
    fn mixed_batch_keeps_stop_visible_until_all_control_calls_complete() {
        let mut state = Projection::default();
        assert!(state.apply(
            "chat",
            &event(
                "run",
                AgentRunEventKind::ToolStarted,
                "first",
                "computer_control"
            )
        ));
        state.apply(
            "chat",
            &event(
                "run",
                AgentRunEventKind::ToolStarted,
                "second",
                "computer_control",
            ),
        );
        state.apply(
            "chat",
            &event("run", AgentRunEventKind::ToolStarted, "read", "read_file"),
        );
        assert_eq!(
            state.snapshot().len(),
            1,
            "a mixed batch cannot remove the active Stop surface"
        );
        state.apply(
            "chat",
            &event(
                "run",
                AgentRunEventKind::ToolCompleted,
                "first",
                "computer_control",
            ),
        );
        assert_eq!(state.snapshot()[0].phase, DesktopControlPhase::Controlling);
        state.apply(
            "chat",
            &event(
                "run",
                AgentRunEventKind::ToolCompleted,
                "second",
                "computer_control",
            ),
        );
        assert!(
            state.snapshot().is_empty(),
            "hide once actual control has ended and another tool took over"
        );
    }

    #[test]
    fn streaming_preparation_does_not_take_over_until_running_with_target_arguments() {
        let mut state = Projection::default();
        let mut preparing = event(
            "run",
            AgentRunEventKind::ToolStarted,
            "control",
            "computer_control",
        );
        preparing.payload["run"]["status"] = serde_json::json!("preparing");
        assert!(!state.apply("chat", &preparing));
        let mut running = event(
            "run",
            AgentRunEventKind::ToolProgress,
            "control",
            "computer_control",
        );
        running.payload["run"]["status"] = serde_json::json!("running");
        running.payload["run"]["arguments"] =
            serde_json::json!("{\"window_id\":1234,\"action\":\"click\"}");
        assert!(state.apply("chat", &running));
        assert_eq!(state.snapshot()[0].window_id, Some(1234));
    }

    #[test]
    fn desktop_control_ends_on_other_tools_failed_input_and_suspension() {
        for end in [
            event("run", AgentRunEventKind::ToolStarted, "browser", "browser"),
            event("run", AgentRunEventKind::ToolStarted, "shell", "shell"),
            AgentRunEvent::status_update(
                "run",
                None,
                2,
                AgentRunPhase::Paused,
                "Paused",
                Some("paused"),
                None,
            ),
            AgentRunEvent::status_update(
                "run",
                None,
                2,
                AgentRunPhase::AwaitingUserInput,
                "Waiting",
                Some("awaiting_user_input"),
                None,
            ),
        ] {
            let mut state = Projection::default();
            assert!(state.apply(
                "chat",
                &event(
                    "run",
                    AgentRunEventKind::ToolStarted,
                    "control",
                    "computer_control"
                )
            ));
            if end.kind == AgentRunEventKind::ToolStarted {
                state.apply(
                    "chat",
                    &event(
                        "run",
                        AgentRunEventKind::ToolCompleted,
                        "control",
                        "computer_control",
                    ),
                );
            }
            assert!(state.apply("chat", &end));
            assert!(state.snapshot().is_empty());
        }
        let mut state = Projection::default();
        state.apply(
            "chat",
            &event(
                "run",
                AgentRunEventKind::ToolStarted,
                "control",
                "computer_control",
            ),
        );
        let mut failed = event(
            "run",
            AgentRunEventKind::ToolCompleted,
            "control",
            "computer_control",
        );
        failed.payload["run"]["status"] = serde_json::json!("failed");
        assert!(state.apply("chat", &failed));
        assert!(state.snapshot().is_empty());
    }

    #[test]
    fn desktop_indicator_tracks_actual_tools_and_releases_only_the_finished_run() {
        let mut state = Projection::default();
        assert!(!state.apply(
            "chat-a",
            &event("a", AgentRunEventKind::OutputDelta, "x", "computer_control")
        ));
        assert!(!state.apply(
            "chat-a",
            &event("a", AgentRunEventKind::ToolStarted, "x", "read_file")
        ));
        assert!(state.apply(
            "chat-a",
            &event(
                "a",
                AgentRunEventKind::ToolStarted,
                "control",
                "computer_control"
            )
        ));
        assert!(state.apply(
            "chat-b",
            &event(
                "b",
                AgentRunEventKind::ToolStarted,
                "control-b",
                "computer_control"
            )
        ));
        assert_eq!(state.snapshot()[0].tool_name, "computer_control");
        assert!(state.apply("chat-a", &event("a", AgentRunEventKind::Done, "", "")));
        assert_eq!(state.snapshot().len(), 1);
        assert_eq!(state.snapshot()[0].conversation_id, "chat-b");
        assert!(state.apply(
            "chat-b",
            &event(
                "b",
                AgentRunEventKind::ToolCompleted,
                "control-b",
                "computer_control"
            )
        ));
        assert_eq!(state.snapshot()[0].phase, DesktopControlPhase::Waiting);
        assert!(state.apply("chat-b", &event("b", AgentRunEventKind::Done, "", "")));
        assert!(state.snapshot().is_empty());
    }
}
