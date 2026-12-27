//! A packaged Start/Search surface may have a desktop-sized rectangle
//! even where the native hit is Explorer's taskbar. Record only visible
//! cells with a positive native hit. Never globally reorder the windows.
use super::*;
use crate::tools::{
    computer_input::{physical_epoch, InputEpoch},
    computer_use_tool::ScreenMapping,
};
use std::sync::Arc;
use windows::Win32::{
    Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONULL},
    UI::{
        Shell::{SHAppBarMessage, ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA},
        WindowsAndMessaging::{
            GetShellWindow, GetWindowLongPtrW, GWL_EXSTYLE, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
        },
    },
};

type Point = (i32, i32);
type Receiver = (u64, u32, u64);
fn identity(w: &WindowSnapshot) -> Receiver {
    (w.id, w.pid, w.process_started_at_100ns)
}

fn shell(w: &WindowSnapshot) -> bool {
    !w.observation_only
        && !w.minimized
        && w.dpi > 0
        && w.app_name.eq_ignore_ascii_case("explorer.exe")
        && matches!(
            w.window_class.as_str(),
            "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        )
}

fn explorer_owner(w: &WindowSnapshot) -> bool {
    let mut pid = 0;
    w.app_name.eq_ignore_ascii_case("explorer.exe")
        && unsafe { GetWindowThreadProcessId(GetShellWindow(), Some(&mut pid)) } != 0
        && pid == w.pid
}

pub(super) fn system_panel(w: &WindowSnapshot) -> bool {
    w.app_name.eq_ignore_ascii_case("ShellExperienceHost.exe")
        && w.window_class == "Windows.UI.Core.CoreWindow"
        && start::package(w.pid).is_some_and(|family| {
            family.eq_ignore_ascii_case("Microsoft.Windows.ShellExperienceHost_cw5n1h2txyewy")
        })
}

/// Recognition for readback only. A generic CoreWindow or a matching
/// localized title alone must never count as a shell transition.
pub(in crate::tools::computer_use_tool) fn surface(w: &WindowSnapshot) -> Option<&'static str> {
    if w.observation_only || w.minimized || w.dpi == 0 {
        return None;
    }
    let kind = if shell(w) && explorer_owner(w) {
        "taskbar"
    } else if matches!(
        w.window_class.as_str(),
        "NotifyIconOverflowWindow" | "TopLevelWindowForOverflowXamlIsland"
    ) && explorer_owner(w)
    {
        "tray"
    } else if system_panel(w) {
        "shell_panel"
    } else {
        return None;
    };
    let _dpi = PhysicalPixels::enter().ok()?;
    let (_, current) = current_window(w).ok()?;
    capture::ensure_visible(&current).ok()?;
    (same_capture_geometry(w, &current)
        && current.focused == w.focused
        && current.input_epoch == w.input_epoch
        && !capture::excluded_from_capture(&current)
        && unsafe { IsWindowEnabled(hwnd(w.id)).as_bool() })
    .then_some(kind)
}

fn rect(w: &WindowSnapshot) -> RECT {
    RECT {
        left: w.x,
        top: w.y,
        right: w.x.saturating_add_unsigned(w.width),
        bottom: w.y.saturating_add_unsigned(w.height),
    }
}

fn overlap(a: RECT, b: RECT) -> Option<RECT> {
    let r = RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    (r.left < r.right && r.top < r.bottom).then_some(r)
}

fn includes(r: RECT, p: Point) -> bool {
    (r.left..r.right).contains(&p.0) && (r.top..r.bottom).contains(&p.1)
}

// An auto-hidden tray can still have WS_VISIBLE and a valid HWND. A
// one-pixel reveal strip or a partially exposed slide is not a button.
fn exposed(r: RECT, monitor: RECT, dpi: u32, auto_hide: bool) -> Option<RECT> {
    let visible = overlap(r, monitor)?;
    let thickness = (visible.bottom - visible.top).min(visible.right - visible.left);
    let minimum = (dpi.clamp(96, 384) as i32 / 8).max(12);
    if thickness < minimum || (auto_hide && visible != r) {
        return None;
    }
    Some(visible)
}

fn tray_bounds(w: &WindowSnapshot) -> Option<RECT> {
    if !shell(w) || capture::excluded_from_capture(w) {
        return None;
    }
    capture::ensure_visible(w).ok()?;
    let handle = hwnd(w.id);
    unsafe {
        let ex = GetWindowLongPtrW(handle, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TOPMOST.0 | WS_EX_TRANSPARENT.0) != WS_EX_TOPMOST.0
            || !IsWindowEnabled(handle).as_bool()
            || GetAncestor(handle, GA_ROOT) != handle
            || !explorer_owner(w)
        {
            return None;
        }
        let monitor = MonitorFromWindow(handle, MONITOR_DEFAULTTONULL);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if monitor.0.is_null() || !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let mut appbar = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            ..Default::default()
        };
        let auto_hide = SHAppBarMessage(ABM_GETSTATE, &mut appbar) & ABS_AUTOHIDE as usize != 0;
        exposed(rect(w), info.rcMonitor, w.dpi, auto_hide)
    }
}

fn owns(w: &WindowSnapshot, point: Point) -> bool {
    let hit = window_at(point);
    if hit.0.is_null() {
        return false;
    }
    let root = unsafe { GetAncestor(hit, GA_ROOT) };
    let mut pid = 0;
    root == hwnd(w.id)
        && unsafe { GetWindowThreadProcessId(root, Some(&mut pid)) } != 0
        && pid == w.pid
}

/// Only the actual foreground taskbar can provide recovery geometry.
/// This is a read; it never selects an icon or grants permission to click.
pub(in crate::tools) fn foreground_taskbar_bounds() -> Option<(i32, i32, i32, i32)> {
    let _dpi = PhysicalPixels::enter().ok()?;
    let active = unsafe { GetForegroundWindow() };
    if active.0.is_null()
        || !matches!(
            window_class(active).ok()?.as_str(),
            "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        )
    {
        return None;
    }
    let w = snapshot(&Window::from_raw_hwnd(active.0)).ok()?;
    let r = tray_bounds(&w)?;
    let width = r.right - r.left;
    let height = r.bottom - r.top;
    let covered = |i| {
        let x = if width > height {
            r.left + i * width / 8
        } else {
            r.left + width / 2
        };
        let y = if width > height {
            r.top + height / 2
        } else {
            r.top + i * height / 8
        };
        owns(&w, (x, y))
    };
    if !w.focused
        || !(1..8).any(covered)
        || fast_private_window(&w)
        || foreground_receiver() != Some(identity(&w))
        || surfaces::bounds(active).ok()? != rect(&w)
    {
        return None;
    }
    Some((r.left, r.top, width, height))
}

pub(in crate::tools) fn focused() -> bool {
    foreground_taskbar_bounds().is_some()
}

/// Only for leaving a verified taskbar. An auto-hide animation can change
/// the tray bounds during Win+T. Its coordinates must not be reused, but
/// its identity still establishes where a click in another app began.
pub(in crate::tools::computer_use_tool) fn departing(w: &WindowSnapshot) -> bool {
    w.focused
        && shell(w)
        && explorer_owner(w)
        && foreground_receiver() == Some(identity(w))
        && input_state::shell_idle(w)
}

#[derive(Debug)]
pub(in crate::tools::computer_use_tool) struct Hits {
    epoch: InputEpoch,
    view: ScreenMapping,
    foreground: Receiver,
    areas: Vec<(RECT, Receiver)>,
}

fn opaque(view: ScreenMapping, pixels: &RgbaImage, p: Point) -> bool {
    let axis = |v: i32, start: i32, len: i32, samples: i32| {
        let delta = i64::from(v) - i64::from(start);
        let last = i64::from(len) - 1;
        if last < 1 || samples < 2 || !(0..=last).contains(&delta) {
            return None;
        }
        Some(((delta * i64::from(samples - 1) + last / 2) / last) as u32)
    };
    let Some(x) = axis(p.0, view.x, view.width, view.image_width) else {
        return false;
    };
    let Some(y) = axis(p.1, view.y, view.height, view.image_height) else {
        return false;
    };
    pixels
        .get_pixel_checked(x, y)
        .is_some_and(|pixel| pixel[3] == 255)
}

fn witnesses(r: RECT) -> [Point; 5] {
    let (x, y) = (r.right - 1, r.bottom - 1);
    [
        (r.left, r.top),
        (x, r.top),
        (r.left, y),
        (x, y),
        (r.left.midpoint(x), r.top.midpoint(y)),
    ]
}

fn cells(r: RECT, stride: i32) -> impl Iterator<Item = RECT> {
    (r.top..r.bottom)
        .step_by(stride as usize)
        .flat_map(move |y| {
            (r.left..r.right)
                .step_by(stride as usize)
                .map(move |x| RECT {
                    left: x,
                    top: y,
                    right: x.saturating_add(stride).min(r.right),
                    bottom: y.saturating_add(stride).min(r.bottom),
                })
        })
}

fn approved_cell(
    cell: RECT,
    covers: &[RECT],
    blockers: &[RECT],
    hit: impl Fn(Point) -> bool,
) -> bool {
    covers.iter().any(|r| overlap(cell, *r).is_some())
        && !blockers.iter().any(|r| overlap(cell, *r).is_some())
        && witnesses(cell).into_iter().all(hit)
}

pub(in crate::tools::computer_use_tool) fn capture(
    windows: &[WindowSnapshot],
    view: ScreenMapping,
    pixels: &RgbaImage,
    epoch: InputEpoch,
) -> Option<Arc<Hits>> {
    let front = windows.iter().find(|w| w.focused)?;
    if front.observation_only
        || !start::host_name(&front.app_name)
        || !epoch.is_monitored()
        || !start::system_host(front)
        || !foreground_matches(windows)
        || physical_epoch() != epoch
    {
        return None;
    }
    let _dpi = PhysicalPixels::enter().ok()?;
    let viewport = RECT {
        left: view.x,
        top: view.y,
        right: view.x.checked_add(view.width)?,
        bottom: view.y.checked_add(view.height)?,
    };
    let mut areas = Vec::new();
    let started = Instant::now();
    for (index, tray) in windows.iter().enumerate().filter(|(_, w)| shell(w)) {
        let above = &windows[..index];
        if tray.session_id != front.session_id
            || !above.iter().any(|w| identity(w) == identity(front))
        {
            continue;
        }
        let Some(r) = overlap(rect(tray), viewport) else {
            continue;
        };
        if !above
            .iter()
            .any(|w| start::host_name(&w.app_name) && overlap(rect(w), r).is_some())
        {
            continue;
        }
        let Some(r) = tray_bounds(tray).and_then(|visible| overlap(r, visible)) else {
            continue;
        };
        // Search can be composed by two verified system hosts. An
        // ordinary popup or a redacted surface blocks its entire cell.
        // Include protected backgrounds too: foreground-only recovery
        // must not be mistaken for an unmasked view of the taskbar.
        let mut covers = Vec::new();
        let mut blockers = Vec::new();
        for (n, w) in windows.iter().enumerate() {
            if !w.observation_only && (n >= index || (w.layered_tool && w.modal_owner.is_none())) {
                continue;
            }
            let Some(part) = overlap(r, rect(w)) else {
                continue;
            };
            if n < index
                && !w.observation_only
                && w.session_id == front.session_id
                && (w.id == front.id || start::system_host(w))
            {
                covers.push(part);
            } else {
                blockers.push(part);
            }
        }
        for cell in cells(r, (tray.dpi.clamp(96, 384) / 4) as i32).take(768) {
            if started.elapsed() > Duration::from_millis(35) {
                break;
            }
            if approved_cell(cell, &covers, &blockers, |p| {
                opaque(view, pixels, p) && owns(tray, p)
            }) {
                areas.push((cell, identity(tray)));
            }
        }
        if surfaces::bounds(hwnd(tray.id)).ok()? != rect(tray) {
            return None;
        }
    }
    if areas.is_empty()
        || physical_epoch() != epoch
        || foreground_receiver() != Some(identity(front))
    {
        return None;
    }
    Some(Arc::new(Hits {
        epoch,
        view,
        foreground: identity(front),
        areas,
    }))
}

impl Hits {
    pub(in crate::tools::computer_use_tool) fn covers(&self, p: Point) -> bool {
        self.areas.iter().any(|(r, _)| includes(*r, p))
    }

    pub(in crate::tools::computer_use_tool) fn resolve<'a>(
        &self,
        windows: &'a [WindowSnapshot],
        view: ScreenMapping,
        pixels: &RgbaImage,
        epoch: InputEpoch,
        p: Point,
    ) -> Option<&'a WindowSnapshot> {
        let (_, id) = self.areas.iter().find(|(r, _)| includes(*r, p))?;
        if self.view != view
            || epoch != self.epoch
            || !opaque(view, pixels, p)
            || !windows
                .iter()
                .any(|w| w.focused && !w.observation_only && identity(w) == self.foreground)
            || inventory_foreground() != self.foreground.0
            || physical_epoch() != epoch
        {
            return None;
        }
        let tray = windows.iter().find(|w| identity(w) == *id && shell(w))?;
        let _dpi = PhysicalPixels::enter().ok()?;
        owns(tray, p).then_some(tray)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_desktop_taskbar_intersection_excludes_hidden_and_sliding_strips() {
        let display = RECT {
            left: -2560,
            top: -32,
            right: 0,
            bottom: 1638,
        };
        let bar = RECT {
            top: 1566,
            ..display
        };
        assert_eq!(exposed(bar, display, 144, false), Some(bar));
        assert_eq!(exposed(bar, display, 144, true), Some(bar));
        assert!(exposed(
            RECT {
                top: 1637,
                bottom: 1709,
                ..bar
            },
            display,
            144,
            false
        )
        .is_none());
        assert!(exposed(
            RECT {
                top: 1612,
                bottom: 1684,
                ..bar
            },
            display,
            144,
            true
        )
        .is_none());
        assert!(exposed(
            RECT {
                left: -2630,
                right: -2558,
                ..display
            },
            display,
            144,
            true
        )
        .is_none());
    }

    #[test]
    fn fast_desktop_taskbar_cells_reject_real_occlusion_gaps_and_unverified_hits() {
        let bar = RECT {
            left: 0,
            top: 1598,
            right: 2560,
            bottom: 1670,
        };
        let all = cells(bar, 36).collect::<Vec<_>>();
        assert_eq!(all.len(), 144);
        assert!(all
            .iter()
            .all(|cell| approved_cell(*cell, &[bar], &[], |p| includes(bar, p))));
        for p in [(0, 1598), (256, 1634), (2559, 1669)] {
            assert_eq!(all.iter().filter(|r| includes(**r, p)).count(), 1);
        }
        let cell = all[0];
        assert!(!approved_cell(cell, &[], &[], |_| true));
        let tiny = RECT {
            left: 3,
            right: 4,
            top: 1600,
            bottom: 1601,
        };
        assert!(!approved_cell(cell, &[bar], &[tiny], |_| true));
        for forbidden in witnesses(cell) {
            assert!(!approved_cell(cell, &[bar], &[], |p| p != forbidden));
        }
    }

    #[test]
    fn fast_desktop_taskbar_unmasked_evidence_is_bound_to_exact_image_coordinates() {
        let view = ScreenMapping {
            x: -2560,
            y: -32,
            width: 2560,
            height: 1670,
            image_width: 1280,
            image_height: 835,
        };
        let mut image = RgbaImage::from_pixel(1280, 835, image::Rgba([30, 30, 30, 255]));
        assert!(opaque(view, &image, (-1, 1637)));
        assert!(!opaque(view, &image, (0, 1637)));
        image.put_pixel(1279, 834, image::Rgba([0; 4]));
        assert!(!opaque(view, &image, (-1, 1637)));
        assert!(opaque(view, &image, (-2500, 1636)));
    }
}
