//! Preserve the live top-level stack for desktop observations. The
//! resulting HWNDs still pass through the regular capture, masking,
//! approval and input checks. No retargeting at dispatch is permitted.
use super::*;
use windows::Win32::{
    Foundation::{E_ACCESSDENIED, POINT},
    Graphics::Gdi::ClientToScreen,
    UI::WindowsAndMessaging::{
        GetClientRect, GetTopWindow, GetWindowLongPtrW, GetWindowRect, GWL_EXSTYLE, GWL_STYLE,
        GW_HWNDNEXT, WS_CAPTION, WS_CHILD, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WS_THICKFRAME,
    },
};

fn shell_class(class: &str) -> bool {
    matches!(
        class,
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "Windows.UI.Core.CoreWindow"
            | "XamlExplorerHostIslandWindow"
            | "#32768"
    )
}

fn surface_style(style: u32, ex: u32, class: &str) -> bool {
    let passthrough = WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
    style & WS_CHILD.0 == 0
        && ex & passthrough != passthrough
        && (style & WS_POPUP.0 != 0
            || ex & (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0) != 0
            || shell_class(class))
}

fn valid_rect(rect: RECT) -> bool {
    rect.right.checked_sub(rect.left).is_some_and(|n| n > 0)
        && rect.bottom.checked_sub(rect.top).is_some_and(|n| n > 0)
}

// DWM may omit frame bounds for a borderless tool window. Never fall
// back to virtualized resize borders. Both client corners must coincide
// with the outer rectangle in the caller's physical DPI context.
fn borderless_bounds(window: HWND) -> Option<RECT> {
    let style = unsafe { GetWindowLongPtrW(window, GWL_STYLE) } as u32;
    let ex = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
    if style & (WS_CAPTION.0 | WS_THICKFRAME.0) != 0
        || !surface_style(style, ex, &window_class(window).ok()?)
    {
        return None;
    }
    let mut outer = RECT::default();
    let mut client = RECT::default();
    unsafe {
        GetWindowRect(window, &mut outer).ok()?;
        GetClientRect(window, &mut client).ok()?;
        let mut from = POINT {
            x: client.left,
            y: client.top,
        };
        let mut to = POINT {
            x: client.right,
            y: client.bottom,
        };
        if !ClientToScreen(window, &mut from).as_bool()
            || !ClientToScreen(window, &mut to).as_bool()
        {
            return None;
        }
        client = RECT {
            left: from.x,
            top: from.y,
            right: to.x,
            bottom: to.y,
        };
    }
    (valid_rect(outer) && outer == client).then_some(outer)
}

pub(super) fn bounds(window: HWND) -> Result<RECT, CoreError> {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    let mut rect = RECT::default();
    let result = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut rect as *mut RECT).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
    };
    match result {
        Ok(()) if valid_rect(rect) => Ok(rect),
        Err(e) if e.code() == E_ACCESSDENIED => {
            Err(platform_error("read visible physical window bounds", e))
        }
        _ => {
            borderless_bounds(window).ok_or_else(|| invalid("No verified physical surface bounds."))
        }
    }
}

fn hit_surface(window: HWND) -> bool {
    let mut client = RECT::default();
    if !unsafe {
        IsWindowVisible(window).as_bool()
            && !IsIconic(window).as_bool()
            && GetClientRect(window, &mut client).is_ok()
            && GetAncestor(window, GA_ROOT) == window
    } {
        return false;
    }
    let style = unsafe { GetWindowLongPtrW(window, GWL_STYLE) } as u32;
    let ex = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
    if !surface_style(style, ex, &window_class(window).unwrap_or_default()) {
        return false;
    }
    let Ok(r) = bounds(window) else { return false };
    // A visual overlay or an inactive, cloaked shell host is not evidence
    // for the window underneath. Require a real unoccluded native hit.
    let x = r.left.midpoint(r.right);
    let y = r.top.midpoint(r.bottom);
    [
        (x, y),
        (x.midpoint(r.right), y.midpoint(r.bottom)),
        (x.midpoint(r.left), y.midpoint(r.top)),
    ]
    .into_iter()
    .any(|p| unsafe { GetAncestor(window_at(p), GA_ROOT) == window })
}

// EnumWindows can omit packaged UI. Preserve the relative order of
// every existing surface. Abort on a concurrent reorder, lost anchor or
// cycle. A newly appeared surface never becomes a target for an old frame.
fn additions(
    known: &[HWND],
    foreground: HWND,
    mut top: HWND,
    next: impl Fn(HWND) -> Option<HWND>,
    hit: impl Fn(HWND) -> bool,
) -> Option<Vec<(usize, HWND)>> {
    let mut seen = Vec::new();
    let mut extras = Vec::new();
    let mut index = 0usize;
    for _ in 0..128 {
        if top.0.is_null() || seen.contains(&top) {
            return None;
        }
        seen.push(top);
        if known.get(index) == Some(&top) {
            if top == foreground {
                return Some(extras);
            }
            index += 1;
        } else if top == foreground || known.contains(&top) {
            return None;
        } else if hit(top) {
            if extras.len() == 8 {
                return None;
            }
            extras.push((index, top));
        }
        top = next(top)?;
    }
    None
}

pub(super) fn include_overlays(windows: &mut Vec<Window>, foreground: HWND) {
    if foreground.0.is_null() || windows.is_empty() {
        return;
    }
    let Ok(top) = (unsafe { GetTopWindow(None) }) else {
        return;
    };
    let known: Vec<_> = windows.iter().map(|w| HWND(w.as_raw_hwnd())).collect();
    let Some(extras) = additions(
        &known,
        foreground,
        top,
        |w| unsafe { GetWindow(w, GW_HWNDNEXT) }.ok(),
        hit_surface,
    ) else {
        return;
    };
    if unsafe { GetForegroundWindow() } != foreground {
        return;
    }
    for (index, window) in extras.into_iter().rev() {
        windows.insert(index, Window::from_raw_hwnd(window.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_desktop_notification_z_order_requires_hits_and_a_known_foreground() {
        let sequence = [1, 2, 3, 4, 5, 6, 7].map(hwnd);
        let next = |w| {
            sequence
                .iter()
                .position(|id| *id == w)
                .and_then(|i| sequence.get(i + 1))
                .copied()
        };
        let visible = |w| w != hwnd(5);
        let known = [1, 4, 7].map(hwnd);
        let found = additions(&known, hwnd(7), hwnd(1), next, visible).unwrap();
        assert_eq!(found, vec![(1, hwnd(2)), (1, hwnd(3)), (2, hwnd(6))]);
        assert!(additions(&[4, 1, 7].map(hwnd), hwnd(7), hwnd(1), next, visible).is_none());
        assert!(additions(&known, hwnd(9), hwnd(1), next, visible).is_none());
        assert!(additions(&known, hwnd(7), hwnd(1), |_| Some(hwnd(1)), visible).is_none());
        assert!(additions(&known, hwnd(7), hwnd(1), next, |_| false)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn fast_desktop_notification_filter_keeps_shell_and_tool_windows_not_child_or_passthrough() {
        for class in [
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
            "NotifyIconOverflowWindow",
            "Windows.UI.Core.CoreWindow",
        ] {
            assert!(surface_style(0, 0, class));
            assert!(!surface_style(WS_CHILD.0, 0, class));
            assert!(!surface_style(
                WS_POPUP.0,
                WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0,
                class
            ));
        }
        assert!(surface_style(WS_POPUP.0, WS_EX_NOACTIVATE.0, "QtWindow"));
        assert!(surface_style(0, WS_EX_TOOLWINDOW.0, ""));
        assert!(!surface_style(0, 0, "Unclassified"));
        let r = RECT {
            left: -420,
            top: -400,
            right: -15,
            bottom: -50,
        };
        assert!(valid_rect(r));
        assert!(!valid_rect(RECT { right: r.left, ..r }));
        assert!(!valid_rect(RECT { top: r.bottom, ..r }));
        assert!(!valid_rect(RECT {
            left: i32::MIN,
            right: i32::MAX,
            ..r
        }));
    }
}
