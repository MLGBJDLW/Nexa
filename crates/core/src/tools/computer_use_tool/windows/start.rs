//! Recognition only. Never activate a process, focus a control, read a
//! query, invoke a result or issue an input grant from this module.
use super::*;
use windows::Win32::{
    Storage::Packaging::Appx::GetPackageFamilyName,
    UI::Accessibility::{CUIAutomation8, UIA_ProcessIdPropertyId},
};

pub fn chord(sequence: &str) -> Option<&'static str> {
    let mut keys = sequence.split('+').map(str::trim);
    let modifier = keys.next()?;
    if !modifier.eq_ignore_ascii_case("win") && !modifier.eq_ignore_ascii_case("windows") {
        return None;
    }
    match (keys.next(), keys.next()) {
        (None, None) => Some("win"),
        (Some(s), None) if s.eq_ignore_ascii_case("s") => Some("win+s"),
        (Some(s), None) if s.eq_ignore_ascii_case("t") => Some("win+t"),
        (Some(s), None) if s.eq_ignore_ascii_case("n") => Some("win+n"),
        _ => None,
    }
}

// The fast desktop boundary checks the resolved virtual keys too, even
// if a caller omitted the higher-level proposal validator or used aliases.
pub(super) fn allowed_keys(name: &str, keys: &[VIRTUAL_KEY], single: bool) -> bool {
    if keys.contains(&VK_LWIN) || keys.contains(&VK_RWIN) {
        return single
            && (keys == [VK_LWIN]
                || b"STN"
                    .iter()
                    .any(|c| keys == [VK_LWIN, VIRTUAL_KEY(u16::from(*c))]));
    }
    !(host_name(name) && keys.contains(&VK_RETURN))
}

// Package family binds the publisher as well as the name. Matching a
// localized caption, a generic CoreWindow or the executable alone would
// allow a look-alike window to receive a search.
const HOSTS: &[(&str, &str, &str)] = &[
    (
        "StartMenuExperienceHost.exe",
        "Microsoft.Windows.StartMenuExperienceHost_cw5n1h2txyewy",
        "start",
    ),
    (
        "SearchHost.exe",
        "MicrosoftWindows.Client.CBS_cw5n1h2txyewy",
        "search",
    ),
    (
        "SearchApp.exe",
        "Microsoft.Windows.Search_cw5n1h2txyewy",
        "search",
    ),
    (
        "SearchUI.exe",
        "Microsoft.Windows.Cortana_cw5n1h2txyewy",
        "search",
    ),
];

pub fn host_name(name: &str) -> bool {
    HOSTS
        .iter()
        .any(|(exe, _, _)| name.eq_ignore_ascii_case(exe))
}

fn classify(name: &str, family: &str) -> Option<&'static str> {
    HOSTS.iter().find_map(|(exe, package, kind)| {
        (name.eq_ignore_ascii_case(exe) && family.eq_ignore_ascii_case(package)).then_some(*kind)
    })
}

pub(in crate::tools::computer_use_tool) fn system_host(w: &WindowSnapshot) -> bool {
    verified_surface(w).is_some()
}

pub(in crate::tools::computer_use_tool) fn verified_surface(
    w: &WindowSnapshot,
) -> Option<&'static str> {
    if !host_name(&w.app_name) {
        return None;
    }
    classify(&w.app_name, &package(w.pid)?)
}

pub(super) fn package(pid: u32) -> Option<String> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buffer = [0u16; 256];
    let mut len = buffer.len() as u32;
    let result =
        unsafe { GetPackageFamilyName(process, &mut len, Some(PWSTR(buffer.as_mut_ptr()))) };
    let _ = unsafe { CloseHandle(process) };
    result.ok().ok()?;
    String::from_utf16(buffer.get(..(len as usize).checked_sub(1)?)?).ok()
}

// Opening Start is an OS gesture. This check never makes the Nexa
// window a routable target, including for text, Win+S or pointer input.
pub fn own_start_source(sequence: &str, w: &WindowSnapshot) -> bool {
    matches!(sequence, "win" | "win+t" | "win+n")
        && w.pid == std::process::id()
        && w.window_class == "Tauri Window"
        && w.focused
        && w.observation_only
        && !w.minimized
        && w.modal_owner.is_none()
        && w.width > 0
        && w.height > 0
}

// The registered command bar is intentionally absent from captured pixels.
// Match the live HWND as well as the process. Its contents stay masked.
pub fn registered_bar(w: &WindowSnapshot) -> bool {
    own_start_source("win", w)
        && w.title == "Nexa Computer Use"
        && crate::tools::computer_pointer_feedback::registered_status_window(w.id)
}

pub(super) fn verify_panel(sequence: &str, expected: &WindowSnapshot) -> Result<(), CoreError> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, GWL_EXSTYLE, WS_EX_TRANSPARENT,
    };
    if !own_start_source(sequence, expected) {
        return Err(invalid(
            "Only Start, the taskbar or notifications can be opened from Nexa.",
        ));
    }
    let bar = registered_bar(expected);
    let verify = || -> Result<WindowSnapshot, CoreError> {
        let (_, w) = current_window_for_access(expected, true)
            .map_err(|_| invalid("Nexa no longer owns the observed window. No key was sent."))?;
        let panel = hwnd(w.id);
        let queue =
            input_state::queue().ok_or_else(|| invalid("No active input queue for Start."))?;
        if !own_start_source(sequence, &w)
            || !same_capture_geometry(expected, &w)
            || expected.input_epoch != w.input_epoch
            || capture::ensure_visible(&w).is_err()
            || registered_bar(&w) != bar
            || (!bar && capture::excluded_from_capture(&w))
            || queue.hwndActive != panel
            || !queue.hwndMenuOwner.0.is_null()
            || !queue.hwndCapture.0.is_null()
            || unsafe {
                !IsWindowEnabled(panel).as_bool()
                    || GetAncestor(panel, GA_ROOT) != panel
                    || GetWindowLongPtrW(panel, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0
                    || (!queue.hwndFocus.0.is_null()
                        && GetAncestor(queue.hwndFocus, GA_ROOT) != panel)
            }
        {
            return Err(invalid(
                "Nexa window state changed before Start. No key was sent.",
            ));
        }
        Ok(w)
    };
    let w = verify()?;
    if editor::private_focus(&w) != Some(false) || editor::protected_form(&w) != Some(false) {
        return Err(invalid(
            "The active Nexa window could not be cleared for Start. No key was sent.",
        ));
    }
    verify()?;
    Ok(())
}

fn keyboard_owner(w: &WindowSnapshot) -> Option<u64> {
    let gui = input_state::queue()?;
    let mut pid = 0;
    (gui.hwndActive == hwnd(w.id)
        && !gui.hwndFocus.0.is_null()
        && gui.hwndCapture.0.is_null()
        && gui.hwndMenuOwner.0.is_null()
        && unsafe {
            GetAncestor(gui.hwndFocus, GA_ROOT) == gui.hwndActive
                && GetWindowThreadProcessId(gui.hwndFocus, Some(&mut pid)) != 0
                && pid == w.pid
                && IsWindowVisible(gui.hwndFocus).as_bool()
                && IsWindowEnabled(gui.hwndFocus).as_bool()
        })
    .then_some(gui.hwndFocus.0 as usize as u64)
}

pub fn inspect(
    w: &WindowSnapshot,
    expected_focus: u64,
    require_editor: bool,
) -> Option<&'static str> {
    if !w.focused || w.observation_only || w.minimized || !host_name(&w.app_name) {
        return None;
    }
    let _physical = PhysicalPixels::enter().ok()?;
    let kind = classify(&w.app_name, &package(w.pid)?)?;
    let (_, current) = current_window(w).ok()?;
    capture::ensure_visible(&current).ok()?;
    if !current.focused
        || current.input_epoch != w.input_epoch
        || !same_capture_geometry(w, &current)
        || capture::excluded_from_capture(&current)
        || keyboard_owner(w) != Some(expected_focus)
        || (require_editor && (kind != "search" || !editable(&current)))
    {
        return None;
    }
    (keyboard_owner(w) == Some(expected_focus)
        && foreground_receiver() == Some((w.id, w.pid, w.process_started_at_100ns)))
    .then_some(kind)
}

pub fn search_editor(w: &WindowSnapshot) -> bool {
    keyboard_owner(w).is_some_and(|focus| inspect(w, focus, true) == Some("search"))
}

// Only the focused OS search box may use field-level freshness. The shell
// continuously repaints suggested results even before any typing. Bind to
// the actual keyboard owner and the same visible input bounds, never a
// result, a browser search box or a caption. Do not read the query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchBox {
    focus: u64,
    bounds: [i32; 4],
    id: &'static str,
}

pub fn search_box(w: &WindowSnapshot, focus: u64) -> Option<SearchBox> {
    let _physical = PhysicalPixels::enter().ok()?;
    if inspect(w, focus, false) != Some("search") {
        return None;
    }
    let mut field = None;
    if !inspect_editor(w, &mut field) || keyboard_owner(w) != Some(focus) {
        return None;
    }
    let (bounds, id) = field?;
    Some(SearchBox { focus, bounds, id })
}

impl SearchBox {
    pub(super) fn matches(self, w: &WindowSnapshot) -> bool {
        search_box(w, self.focus) == Some(self)
    }
}

fn editable(w: &WindowSnapshot) -> bool {
    inspect_editor(w, &mut None)
}

fn inspect_editor(w: &WindowSnapshot, proof: &mut Option<([i32; 4], &'static str)>) -> bool {
    // A UIA Edit in the verified Windows search host, not a selected
    // result, embedded web content or an arbitrary top-level window.
    let mut check = || -> windows::core::Result<bool> {
        unsafe {
            let client: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            let limits = client.cast::<IUIAutomation2>()?;
            limits.SetConnectionTimeout(160)?;
            limits.SetTransactionTimeout(160)?;
            let request = client.CreateCacheRequest()?;
            request.SetTreeScope(TreeScope_Element)?;
            for id in [
                UIA_ProcessIdPropertyId,
                UIA_AutomationIdPropertyId,
                UIA_ControlTypePropertyId,
                UIA_HasKeyboardFocusPropertyId,
                UIA_IsEnabledPropertyId,
                UIA_IsOffscreenPropertyId,
                UIA_IsPasswordPropertyId,
                UIA_ValueIsReadOnlyPropertyId,
                UIA_BoundingRectanglePropertyId,
            ] {
                request.AddProperty(id)?;
            }
            request.AddPattern(UIA_ValuePatternId)?;
            let field = client.GetFocusedElementBuildCache(&request)?;
            let role = field.CachedControlType()?;
            if field.CachedProcessId()? as u32 != w.pid
                || (role != UIA_EditControlTypeId && role != UIA_ComboBoxControlTypeId)
                || !field.CachedHasKeyboardFocus()?.as_bool()
                || field.CachedIsOffscreen()?.as_bool()
                || !field.CachedIsEnabled()?.as_bool()
                || field.CachedIsPassword()?.as_bool()
                || field
                    .GetCachedPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)?
                    .CachedIsReadOnly()?
                    .as_bool()
            {
                return Ok(false);
            }
            let rect = field.CachedBoundingRectangle()?;
            if rect.right <= rect.left || rect.bottom <= rect.top {
                return Ok(false);
            }
            if let Ok(id) = field.CachedAutomationId() {
                let id = id.to_string();
                if let Some(known) = ["SearchBox", "SearchTextBox", "SearchBoxTextBox"]
                    .into_iter()
                    .find(|s| *s == id.as_str())
                {
                    *proof = Some(([rect.left, rect.top, rect.right, rect.bottom], known));
                }
            }
            let point = (
                rect.left.midpoint(rect.right),
                rect.top.midpoint(rect.bottom),
            );
            let hit = GetAncestor(window_at(point), GA_ROOT);
            if hit == hwnd(w.id) {
                return Ok(true);
            }
            // Windows 11 can present the SearchHost edit through the
            // StartMenuExperienceHost surface. The keyboard owner and
            // focused Edit must still belong to SearchHost. Only accept
            // this specific companion package under the physical center.
            if hit.0.is_null()
                || !matches!(
                    classify(&w.app_name, &package(w.pid).unwrap_or_default()),
                    Some("search")
                )
            {
                return Ok(false);
            }
            let Ok(front) = snapshot(&Window::from_raw_hwnd(hit.0)) else {
                return Ok(false);
            };
            Ok(front.session_id == w.session_id
                && !front.observation_only
                && !front.minimized
                && classify(&front.app_name, &package(front.pid).unwrap_or_default())
                    == Some("start")
                && capture::ensure_visible(&front).is_ok()
                && !capture::excluded_from_capture(&front)
                && GetAncestor(window_at(point), GA_ROOT) == hit
                && GetForegroundWindow() == hwnd(w.id))
        }
    };
    let Ok(_apartment) = ComApartment::initialize() else {
        return false;
    };
    check().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_surface_requires_an_exact_system_host_and_package_pair() {
        for (name, package, kind) in HOSTS {
            assert_eq!(classify(&name.to_uppercase(), package), Some(*kind));
            assert_eq!(classify(name, &format!("{package}.fake")), None);
            assert_eq!(classify("ShellExperienceHost.exe", package), None);
        }
        assert_eq!(classify(HOSTS[0].0, HOSTS[1].1), None);
        assert_eq!(classify("SearchHost.exe", ""), None);
    }

    #[test]
    fn start_chords_do_not_accept_macros_or_other_system_shortcuts() {
        for key in ["WIN", " windows "] {
            assert_eq!(chord(key), Some("win"));
            assert!(navigation_chord(key));
        }
        for key in ["win+s", "Windows + S"] {
            assert_eq!(chord(key), Some("win+s"));
            assert!(navigation_chord(key));
        }
        for key in ["win+t", "win+n"] {
            assert_eq!(chord(key), Some(key));
            assert!(navigation_chord(key));
        }
        for key in [
            "win+r",
            "win+shift+s",
            "win+s+enter",
            "win+n+enter",
            "wi n+s",
            "win+",
            "s",
        ] {
            assert_eq!(chord(key), None);
            assert!(!navigation_chord(key));
        }
    }

    #[test]
    fn start_navigation_admits_only_single_visible_menu_chords_and_no_enter_launch() {
        let win = [VK_LWIN];
        let search = [VK_LWIN, VIRTUAL_KEY(b'S' as u16)];
        assert!(allowed_keys("fixture.exe", &win, true));
        assert!(allowed_keys(HOSTS[0].0, &search, true));
        assert!(!allowed_keys("fixture.exe", &search, false));
        for key in [b'T', b'N'] {
            let chord = [VK_LWIN, VIRTUAL_KEY(u16::from(key))];
            assert!(allowed_keys("fixture.exe", &chord, true));
            assert!(!allowed_keys("fixture.exe", &chord, false));
        }
        for key in [b'R', b'1', b'X'] {
            assert!(!allowed_keys(
                "fixture.exe",
                &[VK_LWIN, VIRTUAL_KEY(key as u16)],
                true
            ));
        }
        for (host, _, _) in HOSTS {
            assert!(!allowed_keys(host, &[VK_RETURN], true));
            assert!(!allowed_keys(host, &[VK_CONTROL, VK_RETURN], true));
        }
        assert!(allowed_keys("fixture.exe", &[VK_RETURN], true));
    }
}
