//! Last-resort switch to one already enumerated application window.
//! Z-order is not proof of Alt+Tab order. Never synthesize keys or try
//! another window if the requested one is unavailable.
use super::*;
use crate::tools::computer_input::{physical_epoch, InputEpoch};
use windows::Win32::{
    Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
    System::RemoteDesktop::{
        WTSActive, WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfoEx, WTSINFOEXW,
        WTS_CURRENT_SESSION, WTS_SESSIONSTATE_UNLOCK,
    },
    UI::WindowsAndMessaging::{
        GetWindowPlacement, IsHungAppWindow, ShowWindowAsync, WINDOWPLACEMENT,
    },
};

const CHANGED: &str =
    "The exact window or input owner changed. Inspect the desktop before continuing.";
const UNCONFIRMED: &str = "The foreground switch was not confirmed. Do not repeat it.";

fn foreground() -> u64 {
    unsafe { GetForegroundWindow() }.0 as usize as u64
}

// Only the state and session identifier are inspected. Do not copy any
// account fields into the action trace or the model's observation.
fn unlocked(session: u32) -> bool {
    let mut buffer = PWSTR::null();
    let mut bytes = 0;
    unsafe {
        if WTSQuerySessionInformationW(
            None,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buffer,
            &mut bytes,
        )
        .is_err()
            || buffer.is_null()
        {
            return false;
        }
        let valid = bytes as usize >= std::mem::size_of::<WTSINFOEXW>() && {
            let info = &*buffer.0.cast::<WTSINFOEXW>();
            info.Level == 1 && {
                let state = &info.Data.WTSInfoExLevel1;
                state.SessionId == session
                    && state.SessionState == WTSActive
                    && state.SessionFlags == WTS_SESSIONSTATE_UNLOCK as i32
            }
        };
        WTSFreeMemory(buffer.0.cast());
        valid
    }
}

fn restore_bounds(handle: HWND) -> Result<RECT, CoreError> {
    let mut placement = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    unsafe { GetWindowPlacement(handle, &mut placement) }.map_err(|_| invalid(CHANGED))?;
    let bounds = placement.rcNormalPosition;
    if bounds.right <= bounds.left || bounds.bottom <= bounds.top {
        return Err(invalid(CHANGED));
    }
    Ok(bounds)
}

fn same_target(expected: &WindowSnapshot, now: &WindowSnapshot) -> bool {
    !expected.observation_only
        && !now.observation_only
        && expected.modal_owner.is_none()
        && now.modal_owner.is_none()
        && expected.input_epoch == now.input_epoch
        && expected.app_name == now.app_name
        && expected.maximized == now.maximized
        && same_capture_geometry(expected, now)
}

fn verify_target(expected: &WindowSnapshot) -> Result<(), CoreError> {
    let handle = hwnd(expected.id);
    let (_, now) = current_window(expected)?;
    if !same_target(expected, &now)
        || !browser::eligible(handle)
        || start::host_name(&now.app_name)
        || unsafe { IsHungAppWindow(handle).as_bool() || GetAncestor(handle, GA_ROOT) != handle }
        || unsafe { GetWindow(handle, GW_ENABLEDPOPUP) }.is_ok_and(|popup| popup != handle)
    {
        return Err(invalid(CHANGED));
    }
    if now.minimized {
        // A minimized window has no visible client rectangle yet. Hidden
        // windows and those cloaked on another virtual desktop stay blocked.
        let mut cloaked = 0u32;
        unsafe {
            DwmGetWindowAttribute(
                handle,
                DWMWA_CLOAKED,
                std::ptr::addr_of_mut!(cloaked).cast(),
                std::mem::size_of::<u32>() as u32,
            )
        }
        .map_err(|_| invalid(CHANGED))?;
        if cloaked != 0 {
            return Err(invalid(CHANGED));
        }
    } else {
        capture::ensure_visible(&now)?;
    }
    check_input_receiver(&now, false)?;
    if fast_private_window(&now) {
        return Err(invalid("The existing window is protected or unavailable."));
    }
    Ok(())
}

fn verify_source(source: &WindowSnapshot) -> Result<(), CoreError> {
    if start::own_start_source("win", source) {
        return start::verify_panel("win", source);
    }
    let (_, now) = current_window(source)?;
    if !now.focused
        || !same_capture_geometry(source, &now)
        || now.input_epoch != source.input_epoch
        || fast_private_window(&now)
    {
        return Err(invalid(CHANGED));
    }
    capture::ensure_visible(&now)?;
    check_input_receiver(&now, false)
}

/// The caller owns the desktop arbiter and cross-process permit until this
/// function returns. No retry may reinterpret a posted restore as not sent.
pub fn activate(
    target: &WindowSnapshot,
    source: u64,
    epoch: InputEpoch,
    can_send: impl Fn() -> bool,
    attempted: &mut bool,
) -> Result<(), CoreError> {
    let _dpi = PhysicalPixels::enter()?;
    let deadline = Instant::now() + Duration::from_millis(1900);
    let handle = hwnd(target.id);
    let current = || {
        epoch.is_monitored() && can_send() && Instant::now() < deadline && physical_epoch() == epoch
    };
    if *attempted || source == 0 || target.id == 0 || !current() || foreground() != source {
        return Err(invalid(CHANGED));
    }
    let mut original = snapshot(&Window::from_raw_hwnd(hwnd(source).0))?;
    original.modal_owner = observed_modal_owner(&original);
    if !original.focused || original.session_id != target.session_id || !unlocked(target.session_id)
    {
        return Err(invalid(CHANGED));
    }
    let before = |expected: &WindowSnapshot| -> Result<(), CoreError> {
        if !current() || foreground() != source {
            return Err(invalid(CHANGED));
        }
        verify_source(&original)?;
        verify_target(expected)?;
        // Privacy and accessibility checks may have waited on another UI
        // thread. Check identity, the user's foreground and revoke state last.
        let (_, live) = current_window(expected)?;
        if !same_target(expected, &live)
            || !unlocked(live.session_id)
            || !input_state::queue().is_some_and(|gui| {
                gui.hwndActive == hwnd(source)
                    && gui.hwndMenuOwner.0.is_null()
                    && gui.hwndCapture.0.is_null()
            })
            || !current()
            || foreground() != source
        {
            return Err(invalid(CHANGED));
        }
        Ok(())
    };
    let mut expected = target.clone();
    if target.minimized {
        let bounds = restore_bounds(handle)?;
        before(target)?;
        *attempted = true;
        if !unsafe { ShowWindowAsync(handle, SW_RESTORE) }.as_bool() {
            return Err(invalid(UNCONFIRMED));
        }
        let end = Instant::now() + Duration::from_millis(450);
        while unsafe { IsIconic(handle) }.as_bool() {
            if !current() || ![source, target.id].contains(&foreground()) || Instant::now() >= end {
                return Err(invalid(UNCONFIRMED));
            }
            thread::sleep(Duration::from_millis(12));
        }
        // Restoration legitimately changes the minimized rectangle. Bind
        // the new geometry only on the same process and restore placement.
        let (_, restored) = current_window(target)?;
        if restored.minimized
            || restored.input_epoch != target.input_epoch
            || restore_bounds(handle)? != bounds
        {
            return Err(invalid(UNCONFIRMED));
        }
        expected = restored;
    }
    if foreground() != target.id {
        before(&expected)?;
        *attempted = true;
        let accepted = unsafe { SetForegroundWindow(handle) }.as_bool();
        if !accepted && foreground() == source && current() {
            // Respect Windows' foreground policy. Ask the verified top-level
            // provider at most once. No child selection or text lookup.
            let _apartment = ComApartment::initialize()?;
            let automation: IUIAutomation = unsafe {
                CoCreateInstance(
                    &windows::Win32::UI::Accessibility::CUIAutomation8,
                    None,
                    CLSCTX_INPROC_SERVER,
                )
            }
            .map_err(|_| invalid(UNCONFIRMED))?;
            let limits = automation
                .cast::<IUIAutomation2>()
                .map_err(|_| invalid(UNCONFIRMED))?;
            let root = unsafe {
                limits
                    .SetConnectionTimeout(150)
                    .map_err(|_| invalid(UNCONFIRMED))?;
                limits
                    .SetTransactionTimeout(150)
                    .map_err(|_| invalid(UNCONFIRMED))?;
                automation
                    .ElementFromHandle(handle)
                    .map_err(|_| invalid(UNCONFIRMED))?
            };
            if unsafe { root.CurrentProcessId() }.ok() != Some(target.pid as i32)
                || unsafe { root.CurrentNativeWindowHandle() }.ok() != Some(handle)
            {
                return Err(invalid(UNCONFIRMED));
            }
            if foreground() != target.id {
                before(&expected)?;
                let _ = unsafe { root.SetFocus() };
            }
        }
    }
    let end = Instant::now() + Duration::from_millis(450);
    while foreground() != target.id {
        if !current() || foreground() != source || Instant::now() >= end {
            return Err(invalid(UNCONFIRMED));
        }
        thread::sleep(Duration::from_millis(12));
    }
    verify_target(&expected)?;
    if !current()
        || !unlocked(target.session_id)
        || foreground_receiver() != Some((target.id, target.pid, target.process_started_at_100ns))
        || !current()
    {
        return Err(invalid(UNCONFIRMED));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_switch_rejects_changed_owner_geometry_and_protected_targets() {
        let expected: WindowSnapshot = serde_json::from_value(serde_json::json!({
            "id":75,"pid":7,"processStartedAt100ns":55,"sessionId":2,
            "executablePathHash":"fixture","windowClass":"Example","appName":"editor.exe",
            "title":"Example","x":-940,"y":60,"width":700,"height":500,"dpi":144,
            "minimized":true,"maximized":false,"focused":false
        }))
        .unwrap();
        assert!(same_target(&expected, &expected));
        for change in [
            |w: &mut WindowSnapshot| w.process_started_at_100ns += 1,
            |w: &mut WindowSnapshot| w.id += 1,
            |w: &mut WindowSnapshot| w.session_id += 1,
            |w: &mut WindowSnapshot| w.x += 1,
            |w: &mut WindowSnapshot| w.dpi = 96,
            |w: &mut WindowSnapshot| w.minimized = false,
            |w: &mut WindowSnapshot| w.executable_path_hash.clear(),
            |w: &mut WindowSnapshot| w.observation_only = true,
        ] {
            let mut changed = expected.clone();
            change(&mut changed);
            assert!(!same_target(&expected, &changed));
        }
    }
}
