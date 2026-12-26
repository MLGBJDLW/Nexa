//! The control bar and cursor caption are tools, never Alt+Tab destinations.
//! Tao's skip_taskbar removes a taskbar button, but each visibility and
//! focusability transition rebuilds the extended style with WS_EX_APPWINDOW.
use tauri::WebviewWindow;
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetWindowLongW, SetWindowLongW, SetWindowPos, GWL_EXSTYLE, MA_NOACTIVATE, STYLESTRUCT,
            SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
            WM_MOUSEACTIVATE, WM_NCDESTROY, WM_STYLECHANGING, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW,
        },
    },
};

fn tool_style(style: u32) -> u32 {
    (style | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0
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
        WM_STYLECHANGING if w.0 as i32 == GWL_EXSTYLE.0 && l.0 != 0 => {
            // Win32 supplies a writable STYLESTRUCT for this synchronous
            // notification. Leave activation, click-through and DPI to Tao.
            let change = unsafe { &mut *(l.0 as *mut STYLESTRUCT) };
            change.styleNew = tool_style(change.styleNew);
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
        let current = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let desired = tool_style(current);
        if desired != current {
            SetWindowLongW(hwnd, GWL_EXSTYLE, desired as i32);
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
        installed && GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 == desired
    }
}

pub(super) fn attach(window: &WebviewWindow) {
    if !window.hwnd().is_ok_and(|h| install(HWND(h.0))) {
        log::warn!("Could not exclude the Computer Use overlay from Alt+Tab");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, IsWindowVisible, SendMessageW, WS_EX_LAYERED,
        WS_EX_TRANSPARENT, WS_POPUP,
    };

    #[test]
    fn hidden_overlay_survives_repeated_native_style_changes() {
        // Never show or activate a test window on the user's desktop.
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_APPWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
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
            for flags in [
                0,                                                          // editor
                WS_EX_NOACTIVATE.0,                                         // collapsed bar or Stop
                WS_EX_NOACTIVATE.0 | WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0, // caption
                0,                                                          // reopen editor
            ] {
                SetWindowLongW(hwnd, GWL_EXSTYLE, (WS_EX_APPWINDOW.0 | flags) as i32);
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
