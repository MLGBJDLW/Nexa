//! Frameless, non-taskbar overlays. Tao keeps WS_CAPTION on undecorated
//! top-level windows and rewrites both styles on visibility/focus changes.
//! A native caption redraw then shows through the transparent Pet region.
use tauri::WebviewWindow;
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetWindowLongW, SetWindowLongW, SetWindowPos, GWL_EXSTYLE, GWL_STYLE, MA_NOACTIVATE,
            STYLESTRUCT, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
            WM_MOUSEACTIVATE, WM_NCACTIVATE, WM_NCDESTROY, WM_STYLECHANGING, WS_EX_APPWINDOW,
            WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_WINDOWEDGE, WS_OVERLAPPEDWINDOW, WS_POPUP,
        },
    },
};

fn frameless_style(style: u32) -> u32 {
    // Preserve visibility and child/sibling clipping. The HWND title stays
    // intact for the desktop controller's identity check when avoiding Stop.
    (style | WS_POPUP.0) & !WS_OVERLAPPEDWINDOW.0
}

fn tool_style(style: u32) -> u32 {
    (style | WS_EX_TOOLWINDOW.0) & !(WS_EX_APPWINDOW.0 | WS_EX_WINDOWEDGE.0)
}

unsafe extern "system" fn overlay_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_STYLECHANGING if l.0 != 0 => {
            // Win32 supplies a writable STYLESTRUCT for this synchronous
            // notification. Leave activation, click-through and DPI to Tao.
            let change = unsafe { &mut *(l.0 as *mut STYLESTRUCT) };
            if w.0 as i32 == GWL_STYLE.0 {
                change.styleNew = frameless_style(change.styleNew);
            } else if w.0 as i32 == GWL_EXSTYLE.0 {
                change.styleNew = tool_style(change.styleNew);
            }
        }
        WM_NCACTIVATE => {
            // Let Tao observe activation for keyboard input. -1 asks
            // DefWindowProc to skip its non-client repaint on this edge.
            return unsafe { DefSubclassProc(hwnd, msg, w, LPARAM(-1)) };
        }
        WM_MOUSEACTIVATE => {
            if unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_NOACTIVATE.0 != 0 {
                // Still deliver the click to Stop or Expand.
                return LRESULT(MA_NOACTIVATE as isize);
            }
            // A rapid app switch followed by a mic click can fall between
            // samples. At this point the previous app still owns the keyboard.
            nexa_core::tools::computer_use_tool::remember_fast_panel_focus(hwnd.0 as usize as u64);
        }
        WM_NCDESTROY => unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(overlay_proc), id);
        },
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, w, l) }
}

// Must run on the window's UI thread, while hidden. A repeated registration
// of the same callback and id updates the existing subclass.
fn install(hwnd: HWND) -> bool {
    unsafe {
        let installed = SetWindowSubclass(hwnd, Some(overlay_proc), 1, 0).as_bool();
        let current = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let desired = frameless_style(current);
        let current_ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let desired_ex = tool_style(current_ex);
        if desired != current {
            SetWindowLongW(hwnd, GWL_STYLE, desired as i32);
        }
        if desired_ex != current_ex {
            SetWindowLongW(hwnd, GWL_EXSTYLE, desired_ex as i32);
        }
        if desired != current || desired_ex != current_ex {
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );
        }
        installed
            && GetWindowLongW(hwnd, GWL_STYLE) as u32 == desired
            && GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 == desired_ex
    }
}

pub(super) fn attach(window: &WebviewWindow) {
    if !window.hwnd().is_ok_and(|h| install(HWND(h.0))) {
        log::warn!("Could not keep the Computer Use overlay frameless and out of Alt+Tab");
    }
}

// Transparent WebView2 corners can still consume clicks. Limit only the
// status window to a short perch and a full-width editor. The reply overlay
// has its own click-through window. Never clip the passive Stop control.
fn fit_region(hwnd: HWND, width: i32, height: i32, scale: f64, pet: bool) -> bool {
    use windows::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, DeleteObject, SetWindowRgn, RGN_ERROR, RGN_OR,
    };
    let half = (66. * scale).ceil() as i32;
    let seam = (56. * scale).floor() as i32;
    // SetWindowRgn takes ownership only on success. If a shape fails, fall
    // back to a full window so the emergency Stop always remains reachable.
    unsafe {
        if !pet || width <= 2 * half || height <= seam {
            return SetWindowRgn(hwnd, None, true) != 0;
        }
        let body = CreateRectRgn(0, seam, width, height);
        let crown = CreateRectRgn(width / 2 - half, 0, width / 2 + half, seam);
        let ready = !body.is_invalid()
            && !crown.is_invalid()
            && CombineRgn(Some(body), Some(body), Some(crown), RGN_OR) != RGN_ERROR;
        if !crown.is_invalid() {
            let _ = DeleteObject(crown.into());
        }
        if ready && SetWindowRgn(hwnd, Some(body), true) != 0 {
            return true;
        }
        if !body.is_invalid() {
            let _ = DeleteObject(body.into());
        }
        let _ = SetWindowRgn(hwnd, None, true);
        false
    }
}

pub(super) fn fit_pet_region(
    window: &WebviewWindow,
    size: tauri::PhysicalSize<u32>,
    scale: f64,
    pet: bool,
) {
    if let Ok(handle) = window.hwnd() {
        if !fit_region(
            HWND(handle.0),
            size.width as i32,
            size.height as i32,
            scale,
            pet,
        ) {
            log::debug!("Could not update the Pet hit region");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetWindowTextW, IsWindowVisible, SendMessageW, WS_CAPTION,
        WS_CLIPSIBLINGS, WS_EX_LAYERED, WS_EX_TRANSPARENT, WS_SYSMENU,
    };

    #[test]
    fn hidden_overlay_survives_repeated_native_style_changes() {
        // Never show or activate a test window on the user's desktop.
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_APPWINDOW | WS_EX_NOACTIVATE | WS_EX_WINDOWEDGE,
                w!("STATIC"),
                w!("Nexa Computer Use"),
                WS_CAPTION | WS_SYSMENU | WS_CLIPSIBLINGS,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            assert!(install(hwnd));
            assert!(install(hwnd));
            assert_eq!(
                GetWindowLongW(hwnd, GWL_STYLE) as u32,
                (WS_POPUP | WS_CLIPSIBLINGS).0
            );
            {
                use windows::Win32::Graphics::Gdi::{
                    CreateRectRgn, DeleteObject, GetWindowRgn, PtInRegion, RGN_ERROR,
                };
                let probe = CreateRectRgn(0, 0, 0, 0);
                assert!(!probe.is_invalid());
                for scale in [1., 1.25, 2.] {
                    let width = (310. * scale) as i32;
                    let height = (120. * scale) as i32;
                    assert!(fit_region(hwnd, width, height, scale, true));
                    assert_ne!(GetWindowRgn(hwnd, probe), RGN_ERROR);
                    assert!(!PtInRegion(probe, 12, 10).as_bool());
                    assert!(PtInRegion(probe, width / 2, 10).as_bool());
                    assert!(PtInRegion(probe, width - 15, height - 20).as_bool());
                }
                assert!(fit_region(hwnd, 350, 76, 1., false));
                assert_eq!(GetWindowRgn(hwnd, probe), RGN_ERROR);
                let _ = DeleteObject(probe.into());
            }
            for flags in [
                0,                                                          // editor
                WS_EX_NOACTIVATE.0,                                         // collapsed bar or Stop
                WS_EX_NOACTIVATE.0 | WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0, // caption
                0,                                                          // reopen editor
            ] {
                // Reproduce Tao's full style rewrite on show, focus, collapse
                // and reopen, including a non-client activation redraw.
                SetWindowLongW(
                    hwnd,
                    GWL_STYLE,
                    (WS_CAPTION | WS_SYSMENU | WS_CLIPSIBLINGS).0 as i32,
                );
                SetWindowLongW(
                    hwnd,
                    GWL_EXSTYLE,
                    (WS_EX_APPWINDOW.0 | WS_EX_WINDOWEDGE.0 | flags) as i32,
                );
                SendMessageW(hwnd, WM_NCACTIVATE, Some(WPARAM(1)), None);
                SendMessageW(hwnd, WM_NCACTIVATE, None, None);
                assert_eq!(
                    GetWindowLongW(hwnd, GWL_STYLE) as u32,
                    (WS_POPUP | WS_CLIPSIBLINGS).0
                );
                let mut title = [0u16; 64];
                let count = GetWindowTextW(hwnd, &mut title) as usize;
                assert_eq!(
                    String::from_utf16_lossy(&title[..count]),
                    "Nexa Computer Use"
                );
                assert_eq!(
                    GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
                    WS_EX_TOOLWINDOW.0 | flags
                );
                if flags & WS_EX_NOACTIVATE.0 != 0 {
                    assert_eq!(
                        SendMessageW(hwnd, WM_MOUSEACTIVATE, None, None).0,
                        MA_NOACTIVATE as isize
                    );
                }
            }
            assert!(!IsWindowVisible(hwnd).as_bool());
            DestroyWindow(hwnd).unwrap();
        }
    }
}
