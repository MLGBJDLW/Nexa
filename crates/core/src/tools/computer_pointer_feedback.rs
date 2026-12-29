//! The native stop indicator and monitor edges for Computer Use.

use super::computer_use_tool::HighlightStyle;
pub(super) mod annotations;
mod arrow;
pub(super) mod fast_guides;
mod guide_note;
use crate::agent_pointer::accent;
pub(super) use crate::agent_pointer::reduced_motion;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock, Weak};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetAncestor, GetCursorPos, KillTimer, SetTimer, SetWindowPos,
    UpdateLayeredWindow, WindowFromPoint, GA_ROOT, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    ULW_ALPHA, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_POPUP,
};

type ScreenPoint = (i32, i32);

struct StatusAction {
    scale: f64,
    ended: AtomicBool,
    owner: OnceLock<Arc<StatusOwner>>,
    moved: Mutex<Option<(ScreenPoint, ScreenPoint)>>,
}

type UiTask = Box<dyn FnOnce() + Send>;
pub(super) type UiDispatch = Arc<dyn Fn(UiTask) + Send + Sync>;

struct StatusOwner {
    id: usize,
    dispatch: Option<UiDispatch>,
}

pub(super) fn configure_appearance(accent: [u8; 3], reduced_motion: bool) {
    crate::agent_pointer::configure(accent, reduced_motion);
}

static STATUS_WINDOW: Mutex<Option<Arc<StatusOwner>>> = Mutex::new(None);
// The native frame is available before the on-demand Stop WebView is ready.
static CONTROL_UI: Mutex<Option<UiDispatch>> = Mutex::new(None);

pub(super) fn registered_status_window(id: u64) -> bool {
    id != 0
        && STATUS_WINDOW
            .lock()
            .is_ok_and(|owner| owner.as_ref().is_some_and(|w| w.id as u64 == id))
}

pub(super) fn register_status_window_on_ui(window: u64, dispatch: Option<UiDispatch>) {
    if window != 0 {
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
        };
        // Prevent the stop surface from becoming part of the model's evidence.
        let _ = unsafe {
            SetWindowDisplayAffinity(HWND(window as usize as *mut _), WDA_EXCLUDEFROMCAPTURE)
        };
    }
    *STATUS_WINDOW.lock().unwrap_or_else(|e| e.into_inner()) = (window != 0).then(|| {
        Arc::new(StatusOwner {
            id: window as usize,
            dispatch,
        })
    });
}

pub(super) fn register_status_window(window: u64) {
    register_status_window_on_ui(window, None);
}

impl StatusOwner {
    fn run(self: &Arc<Self>, task: impl FnOnce(HWND) + Send + 'static) {
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowTextW, GetWindowThreadProcessId};
        let owner = self.clone();
        let hwnd = HWND(self.id as *mut _);
        let mut pid = 0;
        let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if thread == 0 || pid != std::process::id() {
            return;
        }
        let work = move || {
            // HWNDs can be recycled and queued work can outlive registration.
            let current = STATUS_WINDOW
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if !current.is_some_and(|current| Arc::ptr_eq(&current, &owner)) {
                return;
            }
            let hwnd = HWND(owner.id as *mut _);
            if unsafe { GetWindowThreadProcessId(hwnd, None) } != unsafe { GetCurrentThreadId() } {
                return;
            }
            let mut title = [0u16; 64];
            let length = unsafe { GetWindowTextW(hwnd, &mut title) } as usize;
            if String::from_utf16_lossy(&title[..length]) == "Nexa Computer Use" {
                // The WebView owner can have different DPI awareness from
                // the input worker. Both must use screen physical pixels.
                if let Ok(_pixels) = super::computer_use_tool::PhysicalPixels::enter() {
                    task(hwnd);
                }
            }
        };
        if thread == unsafe { GetCurrentThreadId() } {
            work();
        } else if let Some(dispatch) = &self.dispatch {
            dispatch(Box::new(work));
        }
    }
}

fn obstruction(handle: HWND, point: (i32, i32)) -> Option<windows::Win32::Foundation::RECT> {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindowVisible};
    if !unsafe { IsWindowVisible(handle) }.as_bool() {
        return None;
    }
    let mut rect = Default::default();
    unsafe { GetWindowRect(handle, &mut rect) }.ok()?;
    (point.0 >= rect.left && point.0 < rect.right && point.1 >= rect.top && point.1 < rect.bottom)
        .then_some(rect)
}

/// Keep the Stop surface available while moving it out of an admitted pointer
/// target. Only the exact registered Nexa window can be repositioned; all other
/// occluding windows still fail the normal input ownership check.
pub(super) fn avoid_status_at(point: (i32, i32)) {
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{SWP_NOSIZE, SWP_NOZORDER};
    let Some(action) = FEEDBACK.with_borrow(Clone::clone) else {
        return;
    };
    let Some(owner) = STATUS_WINDOW
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    else {
        return;
    };
    let Ok(_pixels) = super::computer_use_tool::PhysicalPixels::enter() else {
        return;
    };
    if obstruction(HWND(owner.id as *mut _), point).is_none() {
        return;
    }
    if !Arc::ptr_eq(action.owner.get_or_init(|| owner.clone()), &owner) {
        return;
    }
    let (finished, completion) = mpsc::sync_channel(1);
    owner.run(move |handle| {
        if action.ended.load(Ordering::Acquire) {
            return;
        }
        let Some(rect) = obstruction(handle, point) else {
            return;
        };
        let mut monitor = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !unsafe {
            GetMonitorInfoW(
                MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            )
        }
        .as_bool()
        {
            return;
        }
        let area = monitor.rcWork;
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let margin = (12.0 * action.scale).round() as i32;
        let x = area.left + ((area.right - area.left - width) / 2).max(0);
        let bottom = (area.bottom - height - margin).max(area.top);
        let y = if point.1 >= bottom {
            area.top + margin
        } else {
            bottom
        };
        if unsafe {
            SetWindowPos(
                handle,
                None,
                x,
                y,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
            )
        }
        .is_ok()
        {
            let mut moved = action.moved.lock().unwrap_or_else(|e| e.into_inner());
            let original = moved
                .filter(|(_, last)| *last == (rect.left, rect.top))
                .map_or((rect.left, rect.top), |(original, _)| original);
            *moved = Some((original, (x, y)));
        }
        let _ = finished.send(());
    });
    // A busy owner cannot hold the input lane. Its ordinary hit test still
    // refuses any point the Stop surface continues to cover.
    let _ = completion.recv_timeout(std::time::Duration::from_millis(180));
}

thread_local! { static FEEDBACK: RefCell<Option<Arc<StatusAction>>> = const { RefCell::new(None) }; }

#[derive(Default)]
struct FrameState {
    targets: Vec<u64>,
    pointer: Option<ActivePointer>,
    signature: Vec<(i32, i32, i32, i32, u32)>,
    accent: [u8; 3],
    surfaces: Vec<FrameSurface>,
}

thread_local! { static FRAMES: RefCell<FrameState> = RefCell::new(FrameState::default()); }

/// Called on the desktop main thread from the same projection as the Stop
/// surface. Four thin, click-through native surfaces leave the desktop center
/// untouched, without another full-screen WebView or a polling animation.
pub(super) fn set_control_targets(targets: &[u64], show_edges: bool, dispatch: UiDispatch) {
    *CONTROL_UI.lock().unwrap_or_else(|e| e.into_inner()) =
        (!targets.is_empty()).then_some(dispatch);
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
    };
    let mut signature = Vec::new();
    for target in targets.iter().filter(|_| show_edges) {
        let handle = HWND(*target as usize as *mut _);
        let mut monitor = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe {
            GetMonitorInfoW(
                MonitorFromWindow(handle, MONITOR_DEFAULTTOPRIMARY),
                &mut monitor,
            )
        }
        .as_bool()
        {
            let rect = monitor.rcMonitor;
            let dpi = unsafe { GetDpiForWindow(handle) }.max(96);
            signature.push((rect.left, rect.top, rect.right, rect.bottom, dpi));
        }
    }
    signature.sort_unstable();
    signature.dedup();
    let color = accent();
    FRAMES.with(|frames| {
        let mut frames = frames.borrow_mut();
        frames.targets.clear();
        frames.targets.extend_from_slice(targets);
        if frames.pointer.as_ref().is_some_and(|p| {
            !targets.contains(&p.marker.target) || p.marker.stopped.load(Ordering::Acquire)
        }) {
            frames.pointer = None;
        }
        if frames.signature == signature && frames.accent == color {
            return;
        }
        frames.surfaces.clear();
        frames.signature = signature;
        frames.accent = color;
        for &(left, top, right, bottom, dpi) in &frames.signature.clone() {
            let width = right - left;
            let height = bottom - top;
            let thickness = (12.0 * f64::from(dpi) / 96.0).round() as i32;
            if width <= thickness * 2 || height <= thickness * 2 {
                continue;
            }
            for (x, y, w, h, edge) in [
                (left, top, width, thickness, 0),
                (left, bottom - thickness, width, thickness, 1),
                (left, top + thickness, thickness, height - thickness * 2, 2),
                (
                    right - thickness,
                    top + thickness,
                    thickness,
                    height - thickness * 2,
                    3,
                ),
            ] {
                let pixels = frame_pixels(w, h, edge, color);
                match FrameSurface::create_surface(w, h, (x, y), &pixels) {
                    Ok(surface) => frames.surfaces.push(surface),
                    Err(error) => {
                        tracing::warn!("Could not draw the Computer Use screen frame: {error}")
                    }
                }
            }
        }
    });
}

fn frame_pixels(width: i32, height: i32, edge: u8, accent: [u8; 3]) -> Vec<u8> {
    let mut pixels = vec![0; width as usize * height as usize * 4];
    for y in 0..height {
        for x in 0..width {
            let (distance, thickness) = match edge {
                0 => (y, height),
                1 => (height - 1 - y, height),
                2 => (x, width),
                _ => (width - 1 - x, width),
            };
            let fade = 1.0 - f64::from(distance) / f64::from((thickness - 1).max(1));
            let alpha = (205.0 * fade.powi(2)) as u32;
            let offset = (y as usize * width as usize + x as usize) * 4;
            for (channel, value) in accent.into_iter().rev().enumerate() {
                pixels[offset + channel] = (u32::from(value) * alpha / 255) as u8;
            }
            pixels[offset + 3] = alpha as u8;
        }
    }
    pixels
}

pub(super) struct StatusGuard {
    target: u64,
    stopped: Arc<AtomicBool>,
    scale: f64,
    marker: Option<FrameSurface>,
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

#[cfg(test)]
pub(super) fn test_stop_overlay(point: ScreenPoint) -> impl Drop {
    struct Overlay(HWND);
    impl Drop for Overlay {
        fn drop(&mut self) {
            register_status_window(0);
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }
    let handle = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("STATIC"),
            w!("Nexa Computer Use"),
            WS_POPUP,
            point.0 - 90,
            point.1 - 35,
            180,
            70,
            None,
            None,
            None,
            None,
        )
    }
    .unwrap();
    let overlay = Overlay(handle);
    register_status_window(handle.0 as usize as u64);
    unsafe {
        SetWindowPos(
            handle,
            Some(HWND_TOPMOST),
            point.0 - 90,
            point.1 - 35,
            180,
            70,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
    }
    .unwrap();
    assert!(obstruction(handle, point).is_some());
    overlay
}

fn pointer_pixels(semantic: bool, scale: f64) -> Option<(i32, i32, ScreenPoint, Vec<u8>)> {
    let width = ((if semantic { 21.0 } else { 36.0 }) * scale).round() as u32;
    let height = ((if semantic { 24.0 } else { 36.0 }) * scale).round() as u32;
    let [red, green, blue] = accent();
    let (hotspot, mut pixels) = if semantic {
        (
            ((3.0 * scale).round() as i32, (2.0 * scale).round() as i32),
            arrow::render(width, height, [red, green, blue]),
        )
    } else {
        // The physical cursor owns the hotspot. Only its perimeter is marked.
        let mut pixels = vec![0; (width * height * 4) as usize];
        for (i, rgba) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = (i as u32 % width) as f64 + 0.5 - f64::from(width) / 2.0;
            let y = (i as u32 / width) as f64 + 0.5 - f64::from(height) / 2.0;
            let radius = x.hypot(y) / scale;
            let alpha = (1.5 - (radius - 14.5).abs()).clamp(0.0, 1.0);
            *rgba = [red, green, blue, (alpha * 245.0) as u8];
        }
        ((width as i32 / 2, height as i32 / 2), pixels)
    };
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = (u16::from(*channel) * alpha / 255) as u8;
        }
    }
    Some((width as i32, height as i32, hotspot, pixels))
}

/// All guidance uses one clipped, click-through bitmap. Coordinates remain
/// physical pixels on the desktop. Stroke distances are in logical pixels.
fn highlight_pixels(
    point: ScreenPoint,
    bounds: (i32, i32, u32, u32),
    scale: f64,
    style: HighlightStyle,
    element: Option<(i32, i32, u32, u32)>,
) -> Option<(i32, i32, ScreenPoint, Vec<u8>)> {
    let (left, top, width, height) = bounds;
    let inside = |x: i64, y: i64| {
        (0..i64::from(width)).contains(&(x - i64::from(left)))
            && (0..i64::from(height)).contains(&(y - i64::from(top)))
    };
    let (px, py) = (i64::from(point.0), i64::from(point.1));
    if !inside(px, py) {
        return None;
    }
    // Grow the arrow shaft toward the side with room, keeping its tip at
    // the requested hotspot even at a negative-origin monitor edge.
    let sx = if (px - i64::from(left)) * 2 < i64::from(width) {
        1
    } else {
        -1
    };
    let sy = if (py - i64::from(top)) * 2 < i64::from(height) {
        1
    } else {
        -1
    };
    let dip = |n: f64| (n * scale).ceil() as i64;
    let (mut cx, mut cy) = (px, py);
    let (mut hw, mut hh) = (19.0_f64, 19.0_f64);
    match style {
        HighlightStyle::Ring => {}
        HighlightStyle::Arrow => {
            cx += sx * dip(20.);
            cy += sy * dip(20.);
        }
        HighlightStyle::Box => {
            // For a point or a large document, outline the hotspot. Never
            // allocate another desktop-sized bitmap for a large UIA pane.
            hh = 14.;
            if let Some((x, y, w, h)) = element {
                let (x, y, w, h) = (i64::from(x), i64::from(y), i64::from(w), i64::from(h));
                if (x..x + w).contains(&px)
                    && (y..y + h).contains(&py)
                    && inside(x - dip(6.), y - dip(6.))
                    && inside(x + w + dip(6.), y + h + dip(6.))
                    && (w + dip(24.)).saturating_mul(h + dip(24.)) <= 512 * 1024
                {
                    cx = x + w / 2;
                    cy = y + h / 2;
                    hw = w as f64 / (2. * scale) + 6.;
                    hh = h as f64 / (2. * scale) + 6.;
                }
            }
        }
    }
    let (rx, ry) = (dip(hw + 5.), dip(hh + 5.));
    let (w, h) = (
        i32::try_from(2 * rx + 1).ok()?,
        i32::try_from(2 * ry + 1).ok()?,
    );
    let origin = (i32::try_from(cx - rx).ok()?, i32::try_from(cy - ry).ok()?);
    let [r, g, b] = accent();
    let mut pixels = vec![0; (w * h * 4) as usize];
    let mut visible = false;
    for (index, bgra) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = i64::from(origin.0) + i64::from(index as i32 % w);
        let y = i64::from(origin.1) + i64::from(index as i32 / w);
        if !inside(x, y) {
            continue;
        }
        let (dx, dy) = ((x - cx) as f64 / scale, (y - cy) as f64 / scale);
        let edge = match style {
            HighlightStyle::Ring => (dx.hypot(dy) - 19.).abs(),
            HighlightStyle::Arrow => {
                let a = (sx * (x - px)) as f64 / scale;
                let b = (sy * (y - py)) as f64 / scale;
                let shaft = ((a + b) / 2.).clamp(4., 36.);
                (a - shaft)
                    .hypot(b - shaft)
                    .min((a - 4.).hypot(b - b.clamp(4., 20.)))
                    .min((b - 4.).hypot(a - a.clamp(4., 20.)))
            }
            HighlightStyle::Box => {
                let (u, v) = (dx.abs() - hw + 5., dy.abs() - hh + 5.);
                (u.max(0.).hypot(v.max(0.)) + u.max(v).min(0.) - 5.).abs()
            }
        };
        let alpha = ((4.0 - edge) * scale).clamp(0., 1.);
        if alpha == 0. {
            continue;
        }
        visible |= edge <= 1.6;
        // Premultiplied BGRA with light and dark keylines for untrusted backgrounds.
        let ink = ((1.6 - edge) * scale + 0.5).clamp(0., 1.);
        let light = ((2.6 - edge) * scale + 0.5).clamp(0., 1.);
        for (output, value) in bgra[..3].iter_mut().zip([b, g, r]) {
            let outline = 35. + 220. * light;
            *output = ((outline + (f64::from(value) - outline) * ink) * alpha).round() as u8;
        }
        bgra[3] = (255. * alpha).round() as u8;
    }
    visible.then_some((w, h, origin, pixels))
}

/// Unlike optional click feedback, a requested highlight must actually be
/// visible. Its worker owns the surface until Stop, takeover or expiry. No
/// queued callback can display a stale marker after cancellation.
pub(super) struct Highlight {
    surface: FrameSurface,
    dismissed: Arc<AtomicBool>,
    note: Option<guide_note::Placement>,
}

// Never keep an expired guide alive or cancel a future guide. The worker
// remains the sole owner of the actual HWND and performs all destruction.
static ACTIVE_HIGHLIGHT: Mutex<Weak<AtomicBool>> = Mutex::new(Weak::new());

pub(super) fn dismiss_highlight() -> bool {
    let current = std::mem::take(
        &mut *ACTIVE_HIGHLIGHT
            .lock()
            .unwrap_or_else(|error| error.into_inner()),
    );
    current
        .upgrade()
        .is_some_and(|flag| !flag.swap(true, Ordering::AcqRel))
}

impl Highlight {
    pub(super) fn dismissed(&self) -> bool {
        self.dismissed.load(Ordering::Acquire)
    }

    pub(super) fn visible(&self) -> bool {
        if self.note.as_ref().is_some_and(|note| !note.visible()) {
            return false;
        }
        use windows::Win32::UI::WindowsAndMessaging::{
            IsWindowVisible, PeekMessageW, MSG, PM_NOREMOVE,
        };
        let handle = self.surface.handle;
        unsafe {
            // Service synchronous messages for this short-lived layered
            // window without consuming unrelated work on a shared worker.
            let _ = PeekMessageW(&mut MSG::default(), Some(handle), 0, 0, PM_NOREMOVE);
            IsWindowVisible(handle).as_bool()
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PointerGlyph {
    Idle,
    Click,
    Drag { held: bool },
    Scroll(i32, i32),
    Text,
    Key,
}

impl PointerGlyph {
    // Signed-distance strokes inside a 20-DIP disk. Positive wheel deltas
    // mean right/down in both Nexa input APIs, before Win32 conversion.
    fn ink(self, x: f64, y: f64) -> f64 {
        let stroke = |d: f64| (1.4 - d.abs()).clamp(0., 1.);
        let chevron = |x: f64, y: f64| {
            stroke((x.abs() + y - 6.) * std::f64::consts::FRAC_1_SQRT_2)
                * (4. - x.abs()).clamp(0., 1.)
        };
        let (a, b) = (x.abs(), y.abs());
        match self {
            Self::Idle => 0.,
            Self::Click => stroke(x.hypot(y) - 5.).max((2. - x.hypot(y)).clamp(0., 1.)),
            Self::Drag { .. } => {
                stroke(a.min(b)).max(chevron(a.min(b), a.max(b))) * (7. - a.max(b)).clamp(0., 1.)
            }
            Self::Scroll(dx, dy) => {
                let (x, y) = if dx.unsigned_abs() > dy.unsigned_abs() {
                    (y, x * f64::from(dx.signum()))
                } else {
                    (x, y * f64::from(dy.signum()))
                };
                chevron(x, y)
                    .max(chevron(x, -y) * 0.45)
                    .max(stroke(x.hypot(y)))
            }
            Self::Text => {
                stroke(a).max(stroke(b - 5.)) * (4. - a).clamp(0., 1.) * (6. - b).clamp(0., 1.)
            }
            Self::Key => stroke((a - 6.).max(b - 4.))
                .max(stroke(y - 1.5) * (4. - a).clamp(0., 1.))
                .max(stroke((a - 3.).abs().min(a).hypot(y + 1.5))),
        }
    }
}

struct PointerMarker {
    target: u64,
    point: ScreenPoint,
    semantic: bool,
    scale: f64,
    stopped: Arc<AtomicBool>,
    glyph: PointerGlyph,
}

impl PointerMarker {
    fn visible(&self) -> bool {
        let (x, y) = self.point;
        !self.stopped.load(Ordering::Acquire)
            && unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) }.0 as usize as u64
                == self.target
    }

    fn draw(&self, draw_arrow: bool) -> Option<FrameSurface> {
        use windows::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        };
        let scale = self.scale;
        let (width, height, hotspot, base) = pointer_pixels(draw_arrow, scale)?;
        let (x, y) = self.point;
        if self.glyph == PointerGlyph::Idle {
            return FrameSurface::create_surface(
                width,
                height,
                (x - hotspot.0, y - hotspot.1),
                &base,
            )
            .ok();
        }
        // A small independent badge leaves the pointer's hotspot untouched.
        // Flip it inward at display edges, including on negative-origin monitors.
        let mut monitor = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let screen = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
        let _ = unsafe { GetMonitorInfoW(screen, &mut monitor) };
        let size = (70. * scale).round() as i32;
        let center = size / 2;
        let mut pixels = vec![0; (size * size * 4) as usize];
        for row in 0..height {
            let start = (4 * ((center - hotspot.1 + row) * size + center - hotspot.0)) as usize;
            let source = (4 * row * width) as usize;
            let len = width as usize * 4;
            pixels[start..start + len].copy_from_slice(&base[source..source + len]);
        }
        let offset = (22. * scale).round() as i32;
        let cx = center
            + if x + center > monitor.rcMonitor.right {
                -offset
            } else {
                offset
            };
        let cy = center
            + if y + center > monitor.rcMonitor.bottom {
                -offset
            } else {
                offset
            };
        let radius = (11. * scale).ceil() as i32;
        for j in cy - radius..=cy + radius {
            for i in cx - radius..=cx + radius {
                let dx = f64::from(i - cx) / scale;
                let dy = f64::from(j - cy) / scale;
                let r = dx.hypot(dy);
                let alpha = (10.5 - r).clamp(0., 1.);
                if alpha == 0. {
                    continue;
                }
                let ink = (r - 8.5).clamp(0., 1.).max(self.glyph.ink(dx, dy));
                let channel = |dark: f64| ((dark + (255. - dark) * ink) * alpha) as u8;
                let index = (4 * (j * size + i)) as usize;
                pixels[index..index + 4].copy_from_slice(&[
                    channel(43.),
                    channel(39.),
                    channel(37.),
                    (alpha * 255.) as u8,
                ]);
            }
        }
        FrameSurface::create_surface(size, size, (x - center, y - center), &pixels).ok()
    }
}

/// Render the same themed artwork for the desktop-wide cursor owner.
pub(super) fn cursor_artwork(scale: f64) -> Option<(i32, i32, ScreenPoint, Vec<u8>)> {
    let scale = scale.clamp(1., 4.);
    let (w, h, tip, rgba) = pointer_pixels(true, scale)?;
    // Windows owns a square cursor slot. Pad it instead of letting the OS
    // enlarge the artwork and distort the distance between tip and hotspot.
    let side = (32. * scale).round() as i32;
    let mut slot = vec![0; (side * side * 4) as usize];
    for (source, row) in rgba
        .chunks_exact(w as usize * 4)
        .zip(slot.chunks_exact_mut(side as usize * 4).take(h as usize))
    {
        row[..source.len()].copy_from_slice(source);
    }
    Some((side, side, tip, slot))
}

fn system_cursor() -> Option<(bool, ScreenPoint)> {
    use windows::Win32::UI::WindowsAndMessaging::{GetCursorInfo, CURSORINFO, CURSOR_SHOWING};
    let mut info = CURSORINFO {
        cbSize: std::mem::size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetCursorInfo(&mut info) }.ok()?;
    Some((
        info.flags.0 & CURSOR_SHOWING.0 != 0,
        (info.ptScreenPos.x, info.ptScreenPos.y),
    ))
}

fn draw_agent_arrow(
    semantic: bool,
    target: ScreenPoint,
    scale: f64,
    cursor: Option<(bool, ScreenPoint)>,
) -> bool {
    match cursor {
        // Keep one arrow. If another app owns a visible OS cursor at the
        // hotspot, fall back to the existing perimeter and gesture badge.
        Some((true, point)) => {
            semantic
                && (f64::from(target.0) - f64::from(point.0))
                    .hypot(f64::from(target.1) - f64::from(point.1))
                    > 32.0 * scale
        }
        Some((false, _)) => true,
        None => false,
    }
}

struct ActivePointer {
    marker: PointerMarker,
    input_epoch: super::computer_input::InputEpoch,
    arrow: bool,
    surface: FrameSurface,
    started: std::time::Instant,
    timer: usize,
}

impl ActivePointer {
    fn show(marker: PointerMarker, input_epoch: super::computer_input::InputEpoch) -> Option<Self> {
        if !marker.visible() || input_epoch != super::computer_input::physical_epoch() {
            return None;
        }
        let dragging = matches!(marker.glyph, PointerGlyph::Drag { held: true });
        let arrow = !dragging
            && draw_agent_arrow(marker.semantic, marker.point, marker.scale, system_cursor());
        let surface = marker.draw(arrow)?;
        let interval = if dragging { 16 } else { 50 };
        let timer = unsafe { SetTimer(None, 0, interval, Some(check_pointer)) };
        (timer != 0).then(|| Self {
            marker,
            input_epoch,
            arrow,
            surface,
            started: std::time::Instant::now(),
            timer,
        })
    }

    fn refresh(&mut self) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{SWP_NOSIZE, SWP_NOZORDER};
        if self.input_epoch != super::computer_input::physical_epoch() {
            return false;
        }
        let mut point = POINT::default();
        if !self.marker.semantic && unsafe { GetCursorPos(&mut point) }.is_err() {
            return false;
        }
        // Follow the actual OS drag only while the injected button is held.
        // Moving a tiny layered window reuses the existing bitmap.
        if matches!(self.marker.glyph, PointerGlyph::Drag { held: true }) {
            use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
            if unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0 {
                self.marker.point = (point.x, point.y);
                return self.marker.visible()
                    && unsafe {
                        SetWindowPos(
                            self.surface.handle,
                            None,
                            point.x - self.surface.width / 2,
                            point.y - self.surface.height / 2,
                            0,
                            0,
                            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                        )
                    }
                    .is_ok();
            }
            return false;
        }
        if !self.marker.semantic
            && (self.marker.point.0.abs_diff(point.x) > 2
                || self.marker.point.1.abs_diff(point.y) > 2)
        {
            // The next injected motion has already left this gesture.
            return false;
        }
        if !self.marker.visible() {
            return false;
        }
        let cursor = system_cursor();
        let arrow = draw_agent_arrow(
            self.marker.semantic,
            self.marker.point,
            self.marker.scale,
            cursor,
        );
        if self.arrow != arrow {
            let Some(surface) = self.marker.draw(arrow) else {
                return false;
            };
            self.surface = surface;
            self.arrow = arrow;
        }
        if self.started.elapsed() < std::time::Duration::from_millis(900) {
            return true;
        }
        if !self.marker.semantic {
            // Only the transient gesture badge expires. The native pointer
            // is owned by the control session and keeps following Windows.
            return false;
        }
        if self.marker.glyph != PointerGlyph::Idle {
            self.marker.glyph = PointerGlyph::Idle;
            let Some(surface) = self.marker.draw(self.arrow) else {
                return false;
            };
            self.surface = surface;
        }
        true
    }
}

impl Drop for ActivePointer {
    fn drop(&mut self) {
        let _ = unsafe { KillTimer(None, self.timer) };
    }
}

unsafe extern "system" fn check_pointer(_: HWND, _: u32, timer: usize, _: u32) {
    let Ok(_pixels) = super::computer_use_tool::PhysicalPixels::enter() else {
        return;
    };
    let _ = FRAMES.try_with(|state| {
        let Ok(mut frames) = state.try_borrow_mut() else {
            return;
        };
        if let Some(pointer) = &mut frames.pointer {
            if pointer.timer == timer && !pointer.refresh() {
                frames.pointer = None;
            }
        }
    });
}

impl StatusGuard {
    pub(super) fn begin(target: u64, stopped: Arc<AtomicBool>) -> Self {
        let dpi = unsafe { GetDpiForWindow(HWND(target as usize as *mut _)) }.clamp(96, 768);
        FEEDBACK.with_borrow_mut(|state| {
            *state = Some(Arc::new(StatusAction {
                scale: f64::from(dpi) / 96.0,
                ended: AtomicBool::new(false),
                owner: OnceLock::new(),
                moved: Mutex::new(None),
            }));
        });
        Self {
            target,
            stopped,
            scale: f64::from(dpi) / 96.0,
            marker: None,
            _thread: std::marker::PhantomData,
        }
    }

    pub(super) fn highlight(
        &self,
        point: ScreenPoint,
        bounds: (i32, i32, u32, u32),
        style: HighlightStyle,
        element: Option<(i32, i32, u32, u32)>,
        label: Option<&super::computer_use_tool::GuideLabel>,
    ) -> Option<Highlight> {
        let mut image = highlight_pixels(point, bounds, self.scale, style, element)?;
        let note = match label {
            Some(label) => Some(guide_note::compose(
                &mut image,
                label.as_str(),
                self.target,
                point,
                bounds,
                element,
                self.scale,
            )?),
            None => None,
        };
        let (width, height, origin, pixels) = image;
        if self.stopped.load(Ordering::Acquire) {
            return None;
        }
        // Do not point at a previous click and this guide simultaneously.
        // Ignore a queued cleanup once a later action can own the pointer.
        let dispatch = CONTROL_UI.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let (Some(dispatch), Some(action)) = (dispatch, FEEDBACK.with_borrow(Clone::clone)) {
            let stopped = self.stopped.clone();
            dispatch(Box::new(move || {
                if action.ended.load(Ordering::Acquire) {
                    return;
                }
                FRAMES.with(|state| {
                    if let Ok(mut frames) = state.try_borrow_mut() {
                        let _ = frames
                            .pointer
                            .take_if(|pointer| Arc::ptr_eq(&pointer.marker.stopped, &stopped));
                    }
                });
            }));
        }
        let surface = FrameSurface::create_surface(width, height, origin, &pixels).ok()?;
        let dismissed = Arc::new(AtomicBool::new(false));
        *ACTIVE_HIGHLIGHT
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Arc::downgrade(&dismissed);
        Some(Highlight {
            surface,
            dismissed,
            note,
        })
    }

    pub(super) fn show_target(&mut self, point: ScreenPoint, semantic: bool, glyph: PointerGlyph) {
        let marker = PointerMarker {
            target: self.target,
            point,
            semantic,
            scale: self.scale,
            stopped: self.stopped.clone(),
            glyph,
        };
        let input_epoch = super::computer_input::physical_epoch();
        let dispatch = CONTROL_UI.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(dispatch) = dispatch {
            // Layered windows must be created and destroyed on their owning
            // thread. A slow renderer must never hold up native input.
            dispatch(Box::new(move || {
                let Ok(_pixels) = super::computer_use_tool::PhysicalPixels::enter() else {
                    return;
                };
                FRAMES.with(|state| {
                    let Ok(mut frames) = state.try_borrow_mut() else {
                        return;
                    };
                    if frames.targets.contains(&marker.target)
                        && !marker.stopped.load(Ordering::Acquire)
                    {
                        // Release the previous visibility count before testing
                        // whether this new gesture can own the cursor.
                        frames.pointer = None;
                        frames.pointer = ActivePointer::show(marker, input_epoch);
                    }
                });
            }));
        } else {
            // Standalone callers without a desktop UI loop only own the
            // marker for the lifetime of their worker.
            self.marker = marker.draw(draw_agent_arrow(
                semantic,
                point,
                self.scale,
                system_cursor(),
            ));
        }
    }
}

impl Drop for StatusGuard {
    fn drop(&mut self) {
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, SWP_NOSIZE, SWP_NOZORDER};
        self.marker.take();
        let Some(action) = FEEDBACK.with_borrow_mut(Option::take) else {
            return;
        };
        action.ended.store(true, Ordering::Release);
        let Some(owner) = action.owner.get().cloned() else {
            return;
        };
        owner.run(move |handle| {
            let Some((original, last)) = action
                .moved
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
            else {
                return;
            };
            let mut rect = windows::Win32::Foundation::RECT::default();
            if unsafe { GetWindowRect(handle, &mut rect) }.is_ok() && (rect.left, rect.top) == last
            {
                let _ = unsafe {
                    SetWindowPos(
                        handle,
                        None,
                        original.0,
                        original.1,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                    )
                };
            }
        });
    }
}

struct FrameSurface {
    handle: HWND,
    width: i32,
    height: i32,
}

impl FrameSurface {
    fn create_surface(
        width: i32,
        height: i32,
        point: (i32, i32),
        pixels: &[u8],
    ) -> windows::core::Result<Self> {
        Self::layer(width, height, point, pixels, false)
    }
    fn layer(
        width: i32,
        height: i32,
        point: (i32, i32),
        pixels: &[u8],
        require_exclusion: bool,
    ) -> windows::core::Result<Self> {
        let handle = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST,
                w!("STATIC"),
                w!("Nexa monitor frame"),
                WS_POPUP,
                point.0,
                point.1,
                width,
                height,
                None,
                None,
                None,
                None,
            )
        }?;
        let window = Self {
            handle,
            width,
            height,
        };
        // Full-display captures should also contain only the user's desktop.
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
        };
        let excluded = unsafe { SetWindowDisplayAffinity(handle, WDA_EXCLUDEFROMCAPTURE) };
        if require_exclusion {
            excluded?;
        }
        window.paint(point, pixels)?;
        Ok(window)
    }

    fn paint(&self, point: (i32, i32), pixels: &[u8]) -> windows::core::Result<()> {
        let Self {
            handle,
            width,
            height,
        } = *self;
        debug_assert_eq!(pixels.len(), width as usize * height as usize * 4);
        // The unowned tool window is outside the target's WGC surface.
        let screen = unsafe { GetDC(None) };
        if screen.is_invalid() {
            return Err(windows::core::Error::from_thread());
        }
        let memory = unsafe { CreateCompatibleDC(Some(screen)) };
        if memory.is_invalid() {
            unsafe {
                ReleaseDC(None, screen);
            }
            return Err(windows::core::Error::from_thread());
        }
        let bitmap_info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = unsafe {
            CreateDIBSection(
                Some(screen),
                &bitmap_info,
                DIB_RGB_COLORS,
                &mut bits,
                None,
                0,
            )
        };
        let result = match bitmap {
            Ok(bitmap) => {
                let previous = unsafe { SelectObject(memory, bitmap.into()) };
                unsafe {
                    std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len());
                }
                let position = POINT {
                    x: point.0,
                    y: point.1,
                };
                let size = SIZE {
                    cx: width,
                    cy: height,
                };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                    BlendFlags: 0,
                };
                let result = unsafe {
                    UpdateLayeredWindow(
                        handle,
                        Some(screen),
                        Some(&position),
                        Some(&size),
                        Some(memory),
                        Some(&POINT::default()),
                        COLORREF(0),
                        Some(&blend),
                        ULW_ALPHA,
                    )
                };
                unsafe {
                    SelectObject(memory, previous);
                    let _ = DeleteObject(bitmap.into());
                }
                result
            }
            Err(error) => Err(error),
        };
        unsafe {
            let _ = DeleteDC(memory);
            ReleaseDC(None, screen);
        }
        result?;
        unsafe {
            SetWindowPos(
                handle,
                Some(HWND_TOPMOST),
                point.0,
                point.1,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        }?;
        Ok(())
    }
}

impl Drop for FrameSurface {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.handle) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn highlight_preserves_the_hotspot_and_never_crosses_the_window_edge() {
        use HighlightStyle::{Arrow, Box, Ring};
        for scale in [1.0, 1.5, 2.0] {
            for style in [Ring, Arrow, Box] {
                let (w, h, origin, pixels) =
                    highlight_pixels((-200, -20), (-200, -100, 200, 200), scale, style, None)
                        .unwrap();
                let (x, y) = (-200 - origin.0, -20 - origin.1);
                assert_eq!(pixels.len(), (w * h * 4) as usize);
                let at = |a, b| pixels[((b * w + a) * 4 + 3) as usize];
                assert_eq!(at(x, y), 0);
                let d = (19. * scale).round() as i32;
                assert_eq!(at(x + d, y + if style == Arrow { d } else { 0 }), 255);
                for (index, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
                    if index as i32 % w < x {
                        assert_eq!(*pixel, [0; 4]);
                    }
                    assert!(pixel[..3].iter().all(|channel| *channel <= pixel[3]));
                }
            }
        }
        let bounds = (0, 0, 640, 480);
        let (w, h, _, _) =
            highlight_pixels((100, 80), bounds, 1., Box, Some((60, 55, 120, 40))).unwrap();
        assert!(w > 120 && h > 40);
        let (w, h, _, _) =
            highlight_pixels((100, 80), bounds, 1., Box, Some((0, 0, u32::MAX, u32::MAX))).unwrap();
        assert!(w <= 50 && h <= 40);
        assert!(highlight_pixels((0, 0), (0, 0, 1, 1), 1.0, Ring, None).is_none());
        assert!(highlight_pixels((-1, 0), (0, 0, 100, 100), 1.0, Ring, None).is_none());
    }

    #[test]
    fn screen_frame_fades_inward_from_every_edge_without_an_opaque_center() {
        for (width, height, edge, outer, inner) in [
            (120, 12, 0, 0, 120 * 11),
            (120, 12, 1, 120 * 11, 0),
            (12, 120, 2, 0, 11),
            (12, 120, 3, 11, 0),
        ] {
            let pixels = frame_pixels(width, height, edge, [20, 184, 166]);
            assert_eq!(pixels[outer * 4 + 3], 205);
            assert_eq!(pixels[inner * 4 + 3], 0);
            assert!(pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[..3].iter().all(|c| *c <= p[3])));
        }
    }

    #[test]
    fn agent_pointer_avoids_a_second_arrow_at_the_system_hotspot() {
        let at = (103, -42);
        assert!(!draw_agent_arrow(true, at, 1.5, Some((true, (116, -32)))));
        assert!(!draw_agent_arrow(false, at, 1.0, Some((true, at))));
        assert!(draw_agent_arrow(false, at, 1.0, Some((false, at))));
        assert!(draw_agent_arrow(true, at, 1.0, Some((true, (300, 250)))));
        assert!(!draw_agent_arrow(true, at, 1.0, None));
    }

    #[test]
    #[ignore = "requires interactive Windows; draws only click-through screen edges, sends no input"]
    fn native_screen_frame_is_visible_click_through_and_released_with_control() {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetCursorPos, GetForegroundWindow, IsWindow, IsWindowVisible, WindowFromPoint,
        };
        let foreground = unsafe { GetForegroundWindow() };
        let mut point = POINT::default();
        unsafe { GetCursorPos(&mut point) }.unwrap();
        let hit = unsafe { WindowFromPoint(point) };
        let mut feedback = StatusGuard::begin(foreground.0 as usize as u64, Arc::default());
        for semantic in [true, false] {
            feedback.show_target((point.x, point.y), semantic, PointerGlyph::Click);
            let marker = feedback
                .marker
                .as_ref()
                .expect("visible pointer feedback")
                .handle;
            assert!(unsafe { IsWindowVisible(marker) }.as_bool());
            assert_eq!(unsafe { GetForegroundWindow() }, foreground);
            assert_eq!(unsafe { WindowFromPoint(point) }, hit);
        }
        let marker = feedback.marker.as_ref().unwrap().handle;
        drop(feedback);
        assert!(!unsafe { IsWindow(Some(marker)) }.as_bool());
        let target = unsafe { GetAncestor(hit, GA_ROOT) }.0 as usize as u64;
        let (post, ui) = mpsc::channel();
        let dispatch: UiDispatch = Arc::new(move |task| {
            post.send(task).unwrap();
        });
        set_control_targets(&[target], true, dispatch.clone());
        let handles = FRAMES.with(|frames| {
            frames
                .borrow()
                .surfaces
                .iter()
                .map(|surface| surface.handle)
                .collect::<Vec<_>>()
        });
        assert_eq!(handles.len(), 4);
        assert!(handles
            .iter()
            .all(|handle| unsafe { IsWindowVisible(*handle) }.as_bool()));
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        assert_eq!(unsafe { WindowFromPoint(point) }, hit);
        // Process the queued marker after the worker has already returned.
        // The owner keeps it through idle and removes it with the frame.
        std::thread::spawn(move || {
            let mut action = StatusGuard::begin(target, Arc::default());
            action.show_target((point.x, point.y), true, PointerGlyph::Scroll(0, 1));
        })
        .join()
        .unwrap();
        ui.recv_timeout(std::time::Duration::from_secs(2)).unwrap()();
        let pointer = FRAMES.with_borrow_mut(|frames| {
            let marker = frames.pointer.as_mut().expect("persistent UI marker");
            assert!(unsafe { IsWindowVisible(marker.surface.handle) }.as_bool());
            marker.started -= std::time::Duration::from_secs(1);
            assert!(marker.refresh());
            assert!(marker.marker.glyph == PointerGlyph::Idle);
            marker.surface.handle
        });
        assert!(unsafe { IsWindowVisible(pointer) }.as_bool());
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        assert_eq!(unsafe { WindowFromPoint(point) }, hit);
        set_control_targets(&[], true, dispatch);
        assert!(!unsafe { IsWindow(Some(pointer)) }.as_bool());
        assert!(handles
            .iter()
            .all(|handle| !unsafe { IsWindow(Some(*handle)) }.as_bool()));
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop; moves a disposable nonactivating Stop window"]
    fn status_owner_reconciles_timed_out_moves_restoration_and_host_repositioning() {
        use std::time::Duration;
        use windows::Win32::Foundation::RECT;
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, SWP_NOSIZE, SWP_NOZORDER};
        let _pixels = super::super::computer_use_tool::PhysicalPixels::enter().unwrap();
        let handle = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Nexa Computer Use"),
                WS_POPUP,
                60,
                80,
                140,
                45,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let _status = FrameSurface {
            handle,
            width: 140,
            height: 45,
        };
        let position = || {
            let mut rect = RECT::default();
            unsafe { GetWindowRect(handle, &mut rect) }.unwrap();
            (rect.left, rect.top)
        };
        let place = |x, y| {
            unsafe {
                SetWindowPos(
                    handle,
                    None,
                    x,
                    y,
                    0,
                    0,
                    SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                )
            }
            .unwrap();
        };
        let (post, ui) = mpsc::channel();
        let id = handle.0 as usize as u64;
        register_status_window_on_ui(
            id,
            Some(Arc::new(move |task| {
                let _ = post.send(task);
            })),
        );
        let timeout = Duration::from_secs(3);
        for (owner_busy, host_repositions) in [(true, false), (false, false), (false, true)] {
            place(60, 80);
            let original = position();
            let (release, wait) = mpsc::channel();
            let (returned, finished_move) = mpsc::channel();
            let worker = std::thread::spawn(move || {
                let _action = StatusGuard::begin(id, Arc::default());
                avoid_status_at((original.0 + 1, original.1 + 1));
                returned.send(()).unwrap();
                wait.recv().unwrap();
            });
            let move_on_owner = ui.recv_timeout(timeout).unwrap();
            if owner_busy {
                // Hold the queued move past the worker's bounded deadline, then
                // let the guard exit before the owner dispatches the stale task.
                finished_move.recv_timeout(timeout).unwrap();
                release.send(()).unwrap();
                worker.join().unwrap();
                move_on_owner();
                ui.recv_timeout(timeout).unwrap()();
                assert_eq!(position(), original);
                continue;
            }
            move_on_owner();
            finished_move.recv_timeout(timeout).unwrap();
            assert_ne!(position(), original);
            let expected = if host_repositions {
                place(original.0 + 20, original.1 + 20);
                position()
            } else {
                original
            };
            release.send(()).unwrap();
            worker.join().unwrap();
            ui.recv_timeout(timeout).unwrap()();
            assert_eq!(position(), expected);
        }
        register_status_window(0);
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop; moves only an isolated test status window"]
    fn status_obstruction_moves_only_registered_feedback_and_restores_on_exit() {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::UI::HiDpi::{
            SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetCursorPos, GetForegroundWindow, GetWindowRect,
        };
        let previous_dpi =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let mut point = POINT::default();
        unsafe { GetCursorPos(&mut point) }.unwrap();
        let foreground = unsafe { GetForegroundWindow() };
        let handle = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("STATIC"),
                w!("Nexa Computer Use"),
                WS_POPUP,
                point.x - 40,
                point.y - 20,
                200,
                76,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let _status = FrameSurface {
            handle,
            width: 200,
            height: 76,
        };
        unsafe {
            SetWindowPos(
                handle,
                Some(HWND_TOPMOST),
                point.x - 40,
                point.y - 20,
                200,
                76,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        }
        .unwrap();
        let mut original = RECT::default();
        unsafe { GetWindowRect(handle, &mut original) }.unwrap();
        {
            let _feedback = StatusGuard::begin(foreground.0 as usize as u64, Arc::default());
            // Unregistered windows are never moved, even with the same title.
            avoid_status_at((point.x, point.y));
            let mut current = RECT::default();
            unsafe { GetWindowRect(handle, &mut current) }.unwrap();
            assert_eq!(current, original);
            register_status_window(handle.0 as usize as u64);
            avoid_status_at((point.x, point.y));
            unsafe { GetWindowRect(handle, &mut current) }.unwrap();
            assert!(
                point.x < current.left
                    || point.x >= current.right
                    || point.y < current.top
                    || point.y >= current.bottom
            );
            assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        }
        let mut restored = RECT::default();
        unsafe { GetWindowRect(handle, &mut restored) }.unwrap();
        assert_eq!(restored, original);
        register_status_window(0);
        unsafe {
            SetThreadDpiAwarenessContext(previous_dpi);
        }
    }
}
