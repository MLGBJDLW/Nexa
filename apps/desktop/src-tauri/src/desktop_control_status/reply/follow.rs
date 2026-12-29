//! Keep the cursor path off the WebView and IPC queues. Only layout changes
//! need the renderer. Monitor metrics and floating windows are much slower
//! moving than the cursor, so refresh them independently.
use super::*;
use std::time::Instant;
use windows::core::BOOL;
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT},
    Graphics::{
        Dwm::{DwmFlush, DwmGetWindowAttribute, DWMWA_CLOAKED},
        Gdi::{GetMonitorInfoW, MonitorFromPoint, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST},
    },
    UI::{
        HiDpi::{
            GetDpiForMonitor, SetThreadDpiAwarenessContext,
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
        },
        WindowsAndMessaging::{
            EnumWindows, GetCursorPos, GetWindow, GetWindowLongPtrW, GetWindowRect,
            GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetWindowPos, GWL_EXSTYLE,
            GWL_STYLE, GW_OWNER, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE,
            SWP_NOZORDER, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
        },
    },
};

struct FloatingWindows {
    reply: HWND,
    area: Bounds,
    rects: Vec<Bounds>,
    above: Vec<Bounds>,
    seen_reply: bool,
}

unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
    let list = unsafe { &mut *(data.0 as *mut FloatingWindows) };
    if hwnd == list.reply {
        list.seen_reply = true;
        return true.into();
    }
    let mut rect = RECT::default();
    let mut cloaked = 0u32;
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return true.into();
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0) == 0
            && GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_POPUP.0 == 0
            && GetWindow(hwnd, GW_OWNER).is_err()
        {
            return true.into();
        }
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return true.into();
        }
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
    }
    if cloaked == 0 && rect.right > rect.left && rect.bottom > rect.top {
        let bounds = (
            rect.left,
            rect.top,
            rect.right.abs_diff(rect.left),
            rect.bottom.abs_diff(rect.top),
        );
        let visible = overlap(list.area, bounds);
        if visible > 0 {
            // Large windows may cover the reply even when there is
            // nowhere outside them to put it.
            if !list.seen_reply {
                list.above.push(bounds);
            }
            if visible * 4 < 3 * i64::from(list.area.2) * i64::from(list.area.3) {
                list.rects.push(bounds);
            }
        }
    }
    (list.rects.len() < 64).into()
}

struct Display {
    monitor: HMONITOR,
    area: PhysicalRect<i32, u32>,
    scale: f64,
    floats: FloatingWindows,
    at: Instant,
}

impl Display {
    fn read(reply: HWND, monitor: HMONITOR) -> Option<Self> {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            return None;
        }
        let work = info.rcWork;
        let width = work.right.abs_diff(work.left);
        let height = work.bottom.abs_diff(work.top);
        let mut floats = FloatingWindows {
            reply,
            area: (work.left, work.top, width, height),
            rects: Vec::new(),
            above: Vec::new(),
            seen_reply: false,
        };
        let (mut x, mut y) = (96, 96);
        unsafe {
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            let _ = EnumWindows(
                Some(collect),
                LPARAM(std::ptr::addr_of_mut!(floats) as isize),
            );
        }
        Some(Self {
            monitor,
            floats,
            at: Instant::now(),
            scale: f64::from(x.max(96)) / 96.,
            area: PhysicalRect {
                position: PhysicalPosition::new(work.left, work.top),
                size: PhysicalSize::new(width, height),
            },
        })
    }

    fn place(&self, cursor: POINT, size: (f64, f64)) -> (Bounds, bool) {
        let pixels = (
            (size.0 * self.scale).ceil() as u32,
            (size.1 * self.scale).ceil() as u32,
        );
        position(
            &self.area,
            (cursor.x, cursor.y),
            pixels,
            (13. * self.scale).round() as i32,
            &self.floats.rects,
        )
    }
}

fn wait_frame() {
    let start = Instant::now();
    let _ = unsafe { DwmFlush() };
    // Remote sessions can return immediately without a compositor clock.
    if start.elapsed() < Duration::from_millis(2) {
        std::thread::sleep(Duration::from_millis(8));
    }
}

fn move_window(
    hwnd: HWND,
    previous: Option<Bounds>,
    next: Bounds,
    raise: bool,
) -> windows::core::Result<()> {
    let mut flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    if !raise {
        flags |= SWP_NOZORDER;
    }
    if previous.is_some_and(|p| (p.2, p.3) == (next.2, next.3)) {
        flags |= SWP_NOSIZE;
    }
    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            next.0,
            next.1,
            next.2 as i32,
            next.3 as i32,
            flags,
        )
    }
}

pub(super) fn run(app: AppHandle, handle: usize) {
    let hwnd = HWND(handle as *mut _);
    let _ = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let state = app.state::<DesktopControlStatusState>();
    let mut display: Option<Display> = None;
    let mut last = None;
    loop {
        if display.is_some() {
            wait_frame();
        }
        let (revision, size, previous, show) = {
            let Ok(mut inner) = state.replies.0.lock() else {
                return;
            };
            let Some(size) = inner.measured else {
                inner.following = false;
                return;
            };
            (inner.revision, size, inner.position, !inner.visible)
        };
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) }.is_err() {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        let monitor = unsafe { MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST) };
        let refresh = display
            .as_ref()
            .is_none_or(|d| d.monitor != monitor || d.at.elapsed() >= Duration::from_millis(100));
        if refresh {
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            if pid != std::process::id() {
                if let Ok(mut inner) = state.replies.0.lock() {
                    inner.following = false;
                }
                return;
            }
            display = Display::read(hwnd, monitor);
        }
        let Some(screen) = &mut display else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        let sample = (cursor.x, cursor.y, revision, size);
        if !refresh && !show && last == Some(sample) {
            continue;
        }
        let (next, reverse) = screen.place(cursor, size);
        let raise = show || screen.floats.above.iter().any(|&b| overlap(next, b) > 0);
        if previous != Some(next) || raise {
            if move_window(hwnd, previous, next, raise).is_err() {
                continue;
            }
            if raise {
                screen.floats.above.clear();
            }
        }
        // Keep Tauri's visibility state in sync so retiring the caption
        // actually hides the native window between replies.
        if show
            && !app
                .get_webview_window(LABEL)
                .is_some_and(|w| w.show().is_ok())
        {
            if let Ok(mut inner) = state.replies.0.lock() {
                inner.following = false;
            }
            return;
        }
        last = Some(sample);
        let Ok(mut inner) = state.replies.0.lock() else {
            return;
        };
        if inner.caption.is_none() {
            inner.following = false;
            drop(inner);
            if let Some(window) = app.get_webview_window(LABEL) {
                let _ = window.hide();
            }
            return;
        }
        inner.visible = true;
        inner.position = Some(next);
        if let Some(caption) = inner.caption.as_mut().filter(|c| {
            c.revision == revision && (c.reverse != reverse || (!c.presented && c.paint.is_some()))
        }) {
            caption.reverse = reverse;
            caption.presented = true;
            let update = caption.clone();
            let sink = inner.sink.clone();
            drop(inner);
            if let Some(sink) = sink {
                let _ = sink.send(Some(update));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetForegroundWindow, SetLayeredWindowAttributes,
        ShowWindow, LWA_ALPHA, SW_SHOWNOACTIVATE, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TRANSPARENT,
    };

    struct Fixture(HWND);
    impl Fixture {
        fn new(bounds: Bounds) -> Self {
            unsafe {
                let hwnd = CreateWindowExW(
                    WS_EX_LAYERED
                        | WS_EX_TOOLWINDOW
                        | WS_EX_NOACTIVATE
                        | WS_EX_TOPMOST
                        | WS_EX_TRANSPARENT,
                    w!("STATIC"),
                    w!(""),
                    WS_POPUP,
                    bounds.0,
                    bounds.1,
                    bounds.2 as i32,
                    bounds.3 as i32,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA).unwrap();
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                Self(hwnd)
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    #[test]
    #[ignore = "needs an interactive compositor, moves only transparent test windows"]
    fn native_reply_follows_synthetic_points_and_avoids_a_real_topmost_popup() {
        let foreground = unsafe { GetForegroundWindow() };
        let reply = Fixture::new((0, 0, 20, 20));
        let monitor = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTONEAREST) };
        let mut display = Display::read(reply.0, monitor).unwrap();
        let mut cursor = POINT {
            x: display.area.position.x + display.area.size.width as i32 / 2,
            y: display.area.position.y + display.area.size.height as i32 / 2,
        };
        let size = (150., 50.);
        let (blocked, _) = display.place(cursor, size);
        let _popup = Fixture::new(blocked);
        display = Display::read(reply.0, monitor).unwrap();
        assert!(display.floats.rects.contains(&blocked));
        let (alternate, _) = display.place(cursor, size);
        assert_eq!(overlap(alternate, blocked), 0);
        let start = Instant::now();
        let mut last = None;
        for _ in 0..90 {
            wait_frame();
            if display.at.elapsed() >= Duration::from_millis(100) {
                display = Display::read(reply.0, monitor).unwrap();
            }
            cursor.y += 1;
            let (next, _) = display.place(cursor, size);
            move_window(reply.0, last, next, last.is_none()).unwrap();
            last = Some(next);
        }
        println!(
            "90 native positioning ticks in {:?} ({:.1} Hz)",
            start.elapsed(),
            90. / start.elapsed().as_secs_f64()
        );
        let mut actual = RECT::default();
        unsafe { GetWindowRect(reply.0, &mut actual) }.unwrap();
        let (x, y, _, _) = last.unwrap();
        assert_eq!((actual.left, actual.top), (x, y));
        assert_ne!(unsafe { GetForegroundWindow() }, reply.0);
        assert_ne!(foreground, reply.0);
    }
}
