//! Non-activating Fast replies. Only the current main-panel owner can send
//! plain text, and only the private cursor webview can receive it.
use super::*;
use std::time::Duration;
use tauri::ipc::{Channel, JavaScriptChannelId};
#[cfg(windows)]
mod follow;
pub(super) const LABEL: &str = "fast-pointer-reply";

#[derive(Clone, serde::Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Ink {
    Black,
    White,
    Red,
    Green,
    Blue,
    Yellow,
    Purple,
}

#[derive(Clone, serde::Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum CaptionSize {
    Small,
    Large,
}

#[derive(Clone, serde::Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReplyLook {
    ink: Option<Ink>,
    paper: Option<Ink>,
    size: Option<CaptionSize>,
}

#[derive(Clone, Serialize)]
pub struct Caption {
    revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    paint: Option<String>,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    look: Option<ReplyLook>,
    #[cfg(windows)]
    reverse: bool,
    #[cfg(windows)]
    presented: bool,
}

#[derive(Default)]
struct State {
    owner: String,
    revision: u64,
    caption: Option<Caption>,
    sink: Option<Channel<Option<Caption>>>,
    #[cfg(windows)]
    measured: Option<(f64, f64)>,
    #[cfg(windows)]
    following: bool,
    position: Option<Bounds>,
    visible: bool,
}

#[derive(Default)]
pub(super) struct Replies(Mutex<State>);

pub(super) fn prepare(app: &AppHandle) {
    if app.get_webview_window(LABEL).is_some() {
        return;
    }
    let app = app.clone();
    let _ = app.clone().run_on_main_thread(move || {
        if app.get_webview_window(LABEL).is_some() {
            return;
        }
        if let Ok(view) =
            WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App("fast-pointer-reply".into()))
                .title("Nexa")
                .inner_size(360., 110.)
                .decorations(false)
                .resizable(false)
                .minimizable(false)
                .maximizable(false)
                .shadow(false)
                .transparent(true)
                .always_on_top(true)
                .content_protected(true)
                .skip_taskbar(true)
                .visible_on_all_workspaces(true)
                .focused(false)
                .focusable(false)
                .visible(false)
                .build()
        {
            #[cfg(windows)]
            super::overlay::attach(&view);
            let _ = view.set_ignore_cursor_events(true);
        }
    });
}

fn retire(app: &AppHandle, owner: Option<&str>, revision: Option<u64>) {
    let state = app.state::<DesktopControlStatusState>();
    let Ok(mut inner) = state.replies.0.lock() else {
        return;
    };
    if owner.is_some_and(|s| s != inner.owner) || revision.is_some_and(|r| r != inner.revision) {
        return;
    }
    inner.caption = None;
    #[cfg(windows)]
    {
        inner.measured = None;
    }
    inner.position = None;
    let was_visible = std::mem::take(&mut inner.visible);
    let sink = inner.sink.clone();
    drop(inner);
    if was_visible {
        if let Some(w) = app.get_webview_window(LABEL) {
            let _ = w.hide();
        }
    }
    if let Some(sink) = sink {
        let _ = sink.send(None);
    }
}

pub(super) fn clear(app: &AppHandle) {
    retire(app, None, None)
}

#[tauri::command]
pub fn fast_pointer_reply_cmd(
    app: AppHandle,
    webview: Webview,
    owner: String,
    text: String,
    paint: Option<String>,
    look: Option<ReplyLook>,
) -> Result<(), String> {
    if !owns_view(&webview, "main") {
        return Err("Unexpected reply owner".into());
    }
    // Shared-agent replies can arrive through main-view IPC while native
    // speech replies arrive already compacted. Neither can publish protocol
    // markup or a complete review plan in the click-through window.
    let text = nexa_core::live_analysis::fast_control::pointer_caption(&text);
    if text.is_empty() {
        retire(&app, Some(&owner), None);
        return Ok(());
    }
    if !panel::permits_reply(&app, &owner) {
        return Err("The Nexa Mode panel is inactive".into());
    }
    prepare(&app);
    let state = app.state::<DesktopControlStatusState>();
    let mut inner = state.replies.0.lock().map_err(|_| "Reply unavailable")?;
    inner.revision = inner.revision.wrapping_add(1);
    inner.owner = owner;
    let caption = Caption {
        revision: inner.revision,
        look,
        paint: paint.filter(|s| uuid::Uuid::parse_str(s).is_ok()),
        #[cfg(windows)]
        reverse: inner.caption.as_ref().is_some_and(|c| c.reverse),
        #[cfg(windows)]
        presented: inner.visible,
        text,
    };
    inner.caption = Some(caption.clone());
    let sink = inner.sink.clone();
    let version = inner.revision;
    drop(inner);
    if let Some(sink) = sink {
        let _ = sink.send(Some(caption));
    }
    // Also retire when the renderer was unloaded before its timer fired.
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(22)).await;
        retire(&app, None, Some(version));
    });
    Ok(())
}

#[tauri::command]
pub fn fast_pointer_subscribe_cmd(
    app: AppHandle,
    webview: Webview,
    updates: JavaScriptChannelId,
) -> Result<Option<Caption>, String> {
    if !owns_view(&webview, LABEL) {
        return Err("Unexpected reply viewer".into());
    }
    let state = app.state::<DesktopControlStatusState>();
    let mut inner = state.replies.0.lock().map_err(|_| "Reply unavailable")?;
    let old = inner.sink.replace(updates.channel_on(webview));
    let current = inner.caption.clone();
    drop(inner);
    drop(old);
    Ok(current)
}

type Bounds = (i32, i32, u32, u32);

fn overlap(a: Bounds, b: Bounds) -> i64 {
    let width = (a.0 + a.2 as i32).min(b.0 + b.2 as i32) - a.0.max(b.0);
    let height = (a.1 + a.3 as i32).min(b.1 + b.3 as i32) - a.1.max(b.1);
    i64::from(width.max(0)) * i64::from(height.max(0))
}

fn position(
    area: &PhysicalRect<i32, u32>,
    cursor: (i32, i32),
    requested: (u32, u32),
    gap: i32,
    obstacles: &[Bounds],
) -> (Bounds, bool) {
    let left = area.position.x;
    let top = area.position.y;
    let width = requested.0.min(area.size.width);
    let height = requested.1.min(area.size.height);
    let max_x = left + (area.size.width - width) as i32;
    let max_y = top + (area.size.height - height) as i32;
    let (w, h) = (width as i32, height as i32);
    let (cx, cy) = cursor;
    let (right, left_side) = (cx + gap, cx - gap - w);
    let center_y = cy - h / 2;
    let center_x = cx - w / 2;
    let mut best = (true, i64::MAX, i32::MAX);
    let mut chosen = (left, top, width, height);

    // Keep a free hotspot first, then minimize obstruction and displacement.
    // Ties prefer the right side, then the left. Try both sides of nearby
    // popups as well, so two palettes cannot trap the reply between them.
    let mut consider = |x: i32, y: i32| {
        let x = x.clamp(left, max_x);
        let y = y.clamp(top, max_y);
        let rect = (x, y, width, height);
        let covers = cx + gap > x && cx - gap < x + w && cy + gap > y && cy - gap < y + h;
        let overlap = obstacles
            .iter()
            .map(|&obstacle| overlap(rect, obstacle))
            .sum::<i64>();
        let dx = (x - cx).max(cx - x - w).max(0);
        let dy = (y - cy).max(cy - y - h).max(0);
        let distance = dx + dy + (y - center_y).abs() / 2;
        let score = (covers, overlap, distance);
        if score < best {
            best = score;
            chosen = rect;
        }
    };
    consider(right, center_y);
    consider(left_side, center_y);
    for y in [cy - gap - h, cy + gap] {
        consider(center_x, y);
        consider(right, y);
        consider(left_side, y);
    }
    for &(x, y, ow, oh) in obstacles {
        for edge_y in [y - h - gap, y + oh as i32 + gap] {
            consider(center_x, edge_y);
            consider(right, edge_y);
            consider(left_side, edge_y);
        }
        consider(x - w - gap, center_y);
        consider(x + ow as i32 + gap, center_y);
    }
    (chosen, chosen.0 + w / 2 < cx)
}

#[tauri::command]
pub async fn fast_pointer_place_cmd(
    app: AppHandle,
    webview: Webview,
    revision: u64,
    width: f64,
    height: f64,
    dismiss: bool,
) -> Result<Option<bool>, String> {
    if !owns_view(&webview, LABEL) {
        return Err("Unexpected reply viewer".into());
    }
    if dismiss {
        retire(&app, None, Some(revision));
        return Ok(None);
    }
    let state = app.state::<DesktopControlStatusState>();
    let owner = {
        let inner = state.replies.0.lock().map_err(|_| "Reply unavailable")?;
        if inner.revision != revision || inner.caption.is_none() {
            return Ok(None);
        }
        inner.owner.clone()
    };
    if !panel::permits_reply(&app, &owner) {
        retire(&app, None, Some(revision));
        return Ok(None);
    }
    let w = app.get_webview_window(LABEL).ok_or("Reply unavailable")?;
    #[cfg(windows)]
    {
        let hwnd = w.hwnd().map_err(|e| e.to_string())?.0 as usize;
        let mut inner = state.replies.0.lock().map_err(|_| "Reply unavailable")?;
        if inner.revision != revision || inner.caption.is_none() {
            return Ok(None);
        }
        inner.measured = Some((width.clamp(52., 388.), height.clamp(33., 320.)));
        if !inner.following {
            let handle = app.clone();
            std::thread::Builder::new()
                .name("fast-reply".into())
                .spawn(move || follow::run(handle, hwnd))
                .map_err(|e| e.to_string())?;
            inner.following = true;
        }
        Ok(inner.caption.as_ref().map(|c| c.reverse))
    }
    #[cfg(not(windows))]
    {
        let cursor = w.cursor_position().map_err(|e| e.to_string())?;
        let monitor = w
            .monitor_from_point(cursor.x, cursor.y)
            .map_err(|e| e.to_string())?
            .ok_or("No monitor")?;
        let scale = monitor.scale_factor();
        let size = (
            (width.clamp(52., 388.) * scale).ceil() as u32,
            (height.clamp(33., 320.) * scale).ceil() as u32,
        );
        let (next, reverse) = position(
            monitor.work_area(),
            (cursor.x as i32, cursor.y as i32),
            size,
            (13. * scale).round() as i32,
            &[],
        );
        let (previous, show) = {
            let mut inner = state.replies.0.lock().map_err(|_| "Reply unavailable")?;
            if inner.revision != revision || inner.caption.is_none() {
                return Ok(None);
            }
            let previous = inner.position.replace(next);
            (previous, !inner.visible)
        };
        if previous != Some(next) {
            w.set_position(PhysicalPosition::new(next.0, next.1))
                .map_err(|e| e.to_string())?;
            if previous.is_none_or(|p| (p.2, p.3) != (next.2, next.3)) {
                w.set_size(PhysicalSize::new(next.2, next.3))
                    .map_err(|e| e.to_string())?;
            }
        }
        if show {
            w.set_ignore_cursor_events(true)
                .map_err(|e| e.to_string())?;
            w.show().map_err(|e| e.to_string())?;
            let mut inner = state.replies.0.lock().map_err(|_| "Reply unavailable")?;
            if inner.caption.is_some() {
                inner.visible = true;
            } else {
                drop(inner);
                let _ = w.hide();
            }
        }
        Ok(Some(reverse))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replies_choose_a_free_side_then_clear_two_floating_palettes() {
        let area = PhysicalRect {
            position: PhysicalPosition::new(0, 0),
            size: PhysicalSize::new(1600, 900),
        };
        let right = (815, 375, 400, 150);
        let left = (385, 375, 400, 150);
        assert_eq!(
            position(&area, (800, 450), (300, 80), 15, &[right]),
            ((485, 410, 300, 80), true)
        );
        let (rect, _) = position(&area, (800, 450), (300, 80), 15, &[left, right]);
        assert_eq!(overlap(rect, right) + overlap(rect, left), 0);
        assert!(rect.1 + 80 <= 375 || rect.1 >= 525);
        let (rect, _) = position(&area, (800, 450), (300, 80), 15, &[(0, 0, 1600, 900)]);
        assert_eq!(rect, (815, 410, 300, 80));
    }

    #[test]
    fn replies_flip_at_the_edge_and_stay_in_the_work_area() {
        let area = PhysicalRect {
            position: PhysicalPosition::new(-1920, -30),
            size: PhysicalSize::new(1920, 1040),
        };
        assert_eq!(
            position(&area, (-15, 1000), (340, 88), 14, &[]),
            ((-369, 922, 340, 88), true)
        );
        assert_eq!(
            position(&area, (-1920, -30), (340, 88), 14, &[]),
            ((-1906, -30, 340, 88), false)
        );
        assert_eq!(
            position(&area, (-1800, 300), (340, 88), 14, &[]),
            ((-1786, 256, 340, 88), false)
        );
    }
}
