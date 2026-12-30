use super::super::computer_pointer_feedback::{PointerGlyph, StatusGuard};
use super::{permits_semantic_click, ComputerUseMode, ControlDelivery};
use crate::browser_runtime::absolute_pointer_input;
use std::ffi::c_void;
#[cfg(test)]
use std::sync::mpsc;
use std::sync::OnceLock;
use std::thread;
use std::time::Instant;

use image::{imageops::FilterType, DynamicImage, RgbaImage};
use windows::core::{Interface, BSTR, PWSTR};
use windows::Win32::{
    Foundation::{CloseHandle, FILETIME, HWND, RECT},
    System::{
        Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_MULTITHREADED,
        },
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{
            GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
    UI::{
        Accessibility::{
            CUIAutomation, ExpandCollapseState_Collapsed, ExpandCollapseState_Expanded,
            ExpandCollapseState_LeafNode, ExpandCollapseState_PartiallyExpanded, IUIAutomation,
            IUIAutomation2, IUIAutomationCacheRequest, IUIAutomationElement,
            IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern,
            IUIAutomationSelectionItemPattern, IUIAutomationTextPattern,
            IUIAutomationTogglePattern, IUIAutomationValuePattern, ToggleState_Indeterminate,
            ToggleState_Off, ToggleState_On, TreeScope_Element, UIA_AutomationIdPropertyId,
            UIA_BoundingRectanglePropertyId, UIA_ButtonControlTypeId, UIA_CheckBoxControlTypeId,
            UIA_ComboBoxControlTypeId, UIA_ControlTypePropertyId, UIA_DataItemControlTypeId,
            UIA_DocumentControlTypeId, UIA_EditControlTypeId,
            UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_ExpandCollapsePatternId,
            UIA_HasKeyboardFocusPropertyId, UIA_HyperlinkControlTypeId, UIA_InvokePatternId,
            UIA_IsEnabledPropertyId, UIA_IsKeyboardFocusablePropertyId, UIA_IsOffscreenPropertyId,
            UIA_IsPasswordPropertyId, UIA_ListItemControlTypeId, UIA_MenuItemControlTypeId,
            UIA_NamePropertyId, UIA_PaneControlTypeId, UIA_RadioButtonControlTypeId,
            UIA_SelectionItemIsSelectedPropertyId, UIA_SelectionItemPatternId,
            UIA_SliderControlTypeId, UIA_SpinnerControlTypeId, UIA_TabItemControlTypeId,
            UIA_TextControlTypeId, UIA_TextPatternId, UIA_TogglePatternId,
            UIA_ToggleToggleStatePropertyId, UIA_TreeItemControlTypeId,
            UIA_ValueIsReadOnlyPropertyId, UIA_ValuePatternId, UIA_ValueValuePropertyId,
            UIA_WindowControlTypeId, UIA_CONTROLTYPE_ID,
        },
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, GetKeyboardLayout, IsWindowEnabled, SendInput, VkKeyScanExW, HKL,
            INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
            KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
            MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
            MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT,
            MOUSE_EVENT_FLAGS, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END,
            VK_ESCAPE, VK_F1, VK_HOME, VK_LBUTTON, VK_LEFT, VK_LWIN, VK_MBUTTON, VK_MENU, VK_NEXT,
            VK_PRIOR, VK_RBUTTON, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
        },
        WindowsAndMessaging::{
            GetAncestor, GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindow,
            GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed,
            SetForegroundWindow, ShowWindow, WindowFromPoint, GA_ROOT, GW_ENABLEDPOPUP, GW_OWNER,
            SW_RESTORE, WHEEL_DELTA,
        },
    },
};
use windows_capture::window::Window;

#[path = "windows/browser.rs"]
pub(in crate::tools) mod browser;
#[path = "windows/capture.rs"]
mod capture;
#[path = "windows/editor.rs"]
pub(in crate::tools) mod editor;
#[path = "windows/frame.rs"]
mod frame;
#[path = "windows/input_state.rs"]
pub(super) mod input_state;
use frame::{
    annotate_elements, annotate_pixels, capture_model_pixels, encode_png, model_pixels,
    resized_png, WindowPixels,
};
#[path = "windows/click.rs"]
mod click;
#[path = "windows/menus.rs"]
mod menus;
#[path = "windows/pointer.rs"]
pub(super) mod pointer;
#[path = "windows/probe.rs"]
mod probe;
#[path = "windows/start.rs"]
pub(super) mod start;
#[path = "windows/surfaces.rs"]
mod surfaces;
#[path = "windows/switch_existing.rs"]
pub(super) mod switch_existing;
#[path = "windows/taskbar.rs"]
pub(in crate::tools) mod taskbar;
use capture::capture_rgba;
pub(super) use probe::{FastProbe, Hint};

use super::{
    before_control_commit, before_control_commit_as, screenshot_difference,
    screenshot_guard_patch_matches, screenshot_signatures_match, CaptureMode, CaptureOptions,
    CapturedWindow, ControlAction, ControlArgs, ControlCommitTracker, ControlFailure,
    ControlOutcome, CoordinateSpace, CoreError, ElementBounds, ModalHandoff, ObservedWindow,
    PreCommitFailureKind, TextRangeEvidence, TextRangeKind, UiElementSnapshot, UiElementState,
    UiElementValue, VisualVerification, WindowSnapshot,
};

// Coordinate-bearing screenshots must already fit the same pixel envelope
// used by the model image normalizer. The dispatcher may re-encode a noisy
// PNG to bounded JPEG, but it must never resize pixels after observation
// metadata and the single-use control token have been published.
const MAX_CAPTURE_EDGE: u32 = crate::media::MAX_LLM_IMAGE_DIMENSION;
const MAX_NATIVE_CAPTURE_PIXELS: u64 = 16_777_216;
const MAX_SCREENSHOT_PNG_BYTES: usize = 12 * 1024 * 1024;
const INPUT_SETTLE: Duration = Duration::from_millis(70);
const POST_ACTION_STATE_BUDGET: Duration = Duration::from_millis(1_200);
const POST_ACTION_SAMPLE_INTERVAL: Duration = Duration::from_millis(50);

use std::time::Duration;

fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::InvalidInput(message.into())
}

fn platform_error(context: &str, error: impl std::fmt::Display) -> CoreError {
    CoreError::Internal(format!("{context}: {error}"))
}

/// WGC and UI Automation report physical pixels. Pool threads can inherit
/// a DPI-unaware host/test context, so scope every native input/capture to
/// physical coordinates and restore the previous context on all exits.
pub(in crate::tools) struct PhysicalPixels(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT);

impl PhysicalPixels {
    pub(in crate::tools) fn enter() -> Result<Self, CoreError> {
        use windows::Win32::UI::HiDpi::{
            SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        let previous =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        if previous.0.is_null() {
            return Err(platform_error(
                "enter physical desktop coordinates",
                windows::core::Error::from_thread(),
            ));
        }
        Ok(Self(previous))
    }
}

impl Drop for PhysicalPixels {
    fn drop(&mut self) {
        unsafe {
            windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(self.0);
        }
    }
}

fn process_identity(pid: u32) -> Result<(u64, String, String, u32), CoreError> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .map_err(|error| platform_error("open target process for identity", error))?;
    let result = (|| {
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) }
            .map_err(|error| platform_error("read target process creation time", error))?;
        let process_started_at_100ns =
            (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime);

        let mut path_buffer = vec![0_u16; 32_768];
        let mut path_len = path_buffer.len() as u32;
        unsafe {
            QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(path_buffer.as_mut_ptr()),
                &mut path_len,
            )
        }
        .map_err(|error| platform_error("read target executable identity", error))?;
        let executable_path = String::from_utf16_lossy(&path_buffer[..path_len as usize]);
        let executable_name = std::path::Path::new(executable_path.trim())
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.trim().is_empty())
            .ok_or_else(|| invalid("Target executable identity has no safe file name."))?
            .to_string();
        let executable_path_hash =
            blake3::hash(executable_path.trim().to_ascii_lowercase().as_bytes())
                .to_hex()
                .to_string();

        let mut session_id = 0_u32;
        unsafe { ProcessIdToSessionId(pid, &mut session_id) }
            .map_err(|error| platform_error("read target process session", error))?;
        Ok((
            process_started_at_100ns,
            executable_path_hash,
            executable_name,
            session_id,
        ))
    })();
    let _ = unsafe { CloseHandle(process) };
    result
}

fn host_executable_hash() -> Result<&'static str, CoreError> {
    static HASH: OnceLock<String> = OnceLock::new();
    if let Some(hash) = HASH.get() {
        return Ok(hash.as_str());
    }
    let hash = process_identity(std::process::id())?.1;
    let _ = HASH.set(hash);
    HASH.get()
        .map(String::as_str)
        .ok_or_else(|| CoreError::Internal("Host executable identity is unavailable.".into()))
}

fn host_executable_name() -> Result<&'static str, CoreError> {
    static NAME: OnceLock<String> = OnceLock::new();
    if let Some(name) = NAME.get() {
        return Ok(name.as_str());
    }
    let name = process_identity(std::process::id())?.2;
    let _ = NAME.set(name);
    NAME.get()
        .map(String::as_str)
        .ok_or_else(|| CoreError::Internal("Host executable name is unavailable.".into()))
}

fn window_class(handle: HWND) -> Result<String, CoreError> {
    let mut buffer = vec![0_u16; 512];
    let length = unsafe { GetClassNameW(handle, &mut buffer) };
    if length <= 0 {
        return Err(platform_error(
            "read target window class",
            windows::core::Error::from_thread(),
        ));
    }
    Ok(String::from_utf16_lossy(&buffer[..length as usize]))
}

fn protected_system_process(app_name: &str) -> bool {
    matches!(
        app_name.trim().to_ascii_lowercase().as_str(),
        "consent"
            | "consent.exe"
            | "credentialuibroker"
            | "credentialuibroker.exe"
            | "lockapp"
            | "lockapp.exe"
            | "logonui"
            | "logonui.exe"
            | "lsass"
            | "lsass.exe"
            | "winlogon"
            | "winlogon.exe"
    )
}

// Some UIA providers activate their child button itself during Invoke.
// EnumWindows only enumerates the top level. Keep the Win32 focus control
// for keyboard checks and use its verified root for desktop inventory.
fn foreground_surface() -> HWND {
    let active = unsafe { GetForegroundWindow() };
    if active.0.is_null() {
        return active;
    }
    let root = unsafe { GetAncestor(active, GA_ROOT) };
    if root == active || root.0.is_null() {
        return active;
    }
    let (mut child_pid, mut root_pid) = (0, 0);
    let thread = unsafe { GetWindowThreadProcessId(active, Some(&mut child_pid)) };
    if thread != 0
        && unsafe { GetWindowThreadProcessId(root, Some(&mut root_pid)) } == thread
        && child_pid == root_pid
        && unsafe {
            windows::Win32::UI::WindowsAndMessaging::IsChild(root, active).as_bool()
                && IsWindowVisible(active).as_bool()
                && GetForegroundWindow() == active
        }
    {
        root
    } else {
        active
    }
}

fn snapshot(window: &Window) -> Result<WindowSnapshot, CoreError> {
    let _physical_pixels = PhysicalPixels::enter()?;
    let handle = window.as_raw_hwnd();
    // GetWindowRect includes invisible resize borders and may be DPI
    // virtualized. WGC captures the compositor's visible frame instead.
    let rect = if unsafe { IsIconic(HWND(handle)).as_bool() } {
        window
            .rect()
            .map_err(|error| platform_error("read minimized window bounds", error))?
    } else {
        surfaces::bounds(HWND(handle))?
    };
    let mut native_pid = 0_u32;
    let thread_id = unsafe { GetWindowThreadProcessId(HWND(handle), Some(&mut native_pid)) };
    if thread_id == 0 || native_pid == 0 {
        return Err(platform_error(
            "read native window owner",
            windows::core::Error::from_thread(),
        ));
    }
    let reported_pid = window
        .process_id()
        .map_err(|error| platform_error("read window pid", error))?;
    if reported_pid != native_pid {
        return Err(invalid("Window owner changed during enumeration."));
    }
    let (process_started_at_100ns, executable_path_hash, executable_name, session_id) =
        process_identity(native_pid)?;
    let observation_only = native_pid == std::process::id()
        || executable_path_hash == host_executable_hash()?
        || executable_name.eq_ignore_ascii_case(host_executable_name()?);
    Ok(WindowSnapshot {
        dpi: unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(HWND(handle)) },
        input_epoch: super::super::computer_input::window_epoch(handle as usize as u64),
        id: handle as usize as u64,
        pid: native_pid,
        process_started_at_100ns,
        executable_path_hash,
        window_class: window_class(HWND(handle))?,
        session_id,
        app_name: executable_name,
        title: window
            .title()
            .map_err(|error| platform_error("read window title", error))?,
        x: rect.left,
        y: rect.top,
        width: (rect.right - rect.left).max(0) as u32,
        height: (rect.bottom - rect.top).max(0) as u32,
        minimized: unsafe { IsIconic(HWND(handle)).as_bool() },
        maximized: unsafe { IsZoomed(HWND(handle)).as_bool() },
        focused: foreground_surface() == HWND(handle),
        observation_only,
        layered_tool: false,
        modal_owner: None,
    })
}

fn observation_time_ms() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

fn same_process_instance(left: &WindowSnapshot, right: &WindowSnapshot) -> bool {
    left.pid == right.pid
        && left.process_started_at_100ns == right.process_started_at_100ns
        && left.executable_path_hash == right.executable_path_hash
        && left.session_id == right.session_id
}

fn modal_pair(child: HWND, owner: HWND) -> bool {
    unsafe {
        child != owner
            && IsWindowVisible(child).as_bool()
            && IsWindowEnabled(child).as_bool()
            && !IsWindowEnabled(owner).as_bool()
            && GetAncestor(child, GA_ROOT) == child
            && GetWindow(child, GW_OWNER).ok() == Some(owner)
            && GetWindow(owner, GW_ENABLEDPOPUP).ok() == Some(child)
    }
}

// GW_ENABLEDPOPUP returns the first enabled popup when several are owned.
// A disabled owner plus a palette alongside a dialog is ambiguous.
fn sole_enabled_modal(child: HWND, owner: HWND) -> bool {
    use windows::core::BOOL;
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::UI::WindowsAndMessaging::EnumWindows;
    struct Check {
        owner: HWND,
        child: HWND,
    }
    unsafe extern "system" fn check(window: HWND, data: LPARAM) -> BOOL {
        let check = unsafe { &*(data.0 as *const Check) };
        let other = window != check.child
            && unsafe { GetWindow(window, GW_OWNER) }.ok() == Some(check.owner)
            && unsafe { IsWindowVisible(window).as_bool() && IsWindowEnabled(window).as_bool() };
        BOOL::from(!other)
    }
    let check_data = Check { owner, child };
    unsafe { EnumWindows(Some(check), LPARAM(std::ptr::addr_of!(check_data) as isize)) }.is_ok()
}

/// Establish both directions of the native modal relationship. An ordinary
/// modeless palette can share both the process and the owner HWND.
fn observed_modal_owner(window: &WindowSnapshot) -> Option<Box<WindowSnapshot>> {
    let child = hwnd(window.id);
    if window.observation_only
        || protected_system_process(&window.app_name)
        || window.window_class == "#32768"
    {
        return None;
    }
    let owner = unsafe { GetWindow(child, GW_OWNER) }.ok()?;
    if !modal_pair(child, owner) {
        return None;
    }
    let snapshot = snapshot(&Window::from_raw_hwnd(owner.0)).ok()?;
    let mut live_child_pid = 0;
    unsafe { GetWindowThreadProcessId(child, Some(&mut live_child_pid)) };
    if snapshot.observation_only
        || protected_system_process(&snapshot.app_name)
        || !same_process_instance(window, &snapshot)
        || live_child_pid != window.pid
        || !sole_enabled_modal(child, owner)
        || !modal_pair(child, owner)
    {
        return None;
    }
    Some(Box::new(snapshot))
}

/// Discover a direct child using native inventory metadata alone. Reading its
/// pixels or accessibility tree requires a separate observation.
fn enabled_modal_child(owner: &WindowSnapshot) -> Option<WindowSnapshot> {
    let owner_hwnd = hwnd(owner.id);
    if unsafe { IsWindowEnabled(owner_hwnd) }.as_bool() {
        return None;
    }
    // A modal can itself open a dialog. The owner will be disabled by now,
    // so validate its direct identity here, independent of its former role.
    let candidate = unsafe { GetWindow(owner_hwnd, GW_ENABLEDPOPUP) }.ok()?;
    if !modal_pair(candidate, owner_hwnd) {
        return None;
    }
    let mut child = snapshot(&Window::from_raw_hwnd(candidate.0)).ok()?;
    let live_owner = observed_modal_owner(&child)?;
    if !modal_owner_matches(Some(owner), Some(&live_owner)) {
        return None;
    }
    child.modal_owner = Some(live_owner);
    Some(child)
}

fn modal_owner_matches(
    expected: Option<&WindowSnapshot>,
    current: Option<&WindowSnapshot>,
) -> bool {
    match (expected, current) {
        (None, None) => true,
        (Some(expected), Some(current)) => {
            super::desktop_target_identity(expected) == super::desktop_target_identity(current)
                && expected.window_class == current.window_class
        }
        _ => false,
    }
}

/// A dialog may close before its owner processes an asynchronous close or
/// re-enable message. Use the same post-action deadline and inventory only.
fn modal_destination_after_close(
    observed: &WindowSnapshot,
    deadline: Instant,
    tracker: &ControlCommitTracker,
) -> (Option<ModalHandoff>, Option<WindowSnapshot>) {
    let Some(expected) = observed.modal_owner.as_deref() else {
        return (None, None);
    };
    let handle = hwnd(expected.id);
    let mut previously_available = false;
    loop {
        if tracker.cancellation_requested() {
            return (None, None);
        }
        if !unsafe { IsWindow(Some(handle)) }.as_bool() {
            return (None, Some(expected.clone()));
        }
        let owner = current_window(expected)
            .ok()
            .map(|(_, owner)| owner)
            .filter(|owner| {
                !owner.minimized
                    && unsafe {
                        IsWindowVisible(handle).as_bool() && IsWindowEnabled(handle).as_bool()
                    }
            });
        let now = Instant::now();
        if let Some(owner) = owner {
            if previously_available || now >= deadline {
                return (
                    Some(ModalHandoff {
                        target: owner,
                        observation_not_before_ms: observation_time_ms(),
                    }),
                    None,
                );
            }
            previously_available = true;
        } else {
            previously_available = false;
        }
        if now >= deadline {
            return (None, None);
        }
        thread::sleep(POST_ACTION_SAMPLE_INTERVAL.min(deadline - now));
    }
}

fn enumerated_windows() -> Result<Vec<(Window, WindowSnapshot)>, CoreError> {
    enumerate_windows(false)
}

fn enumerate_windows(desktop: bool) -> Result<Vec<(Window, WindowSnapshot)>, CoreError> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClientRect, GetWindowLongPtrW, GWL_EXSTYLE, GWL_STYLE, WS_CHILD,
        WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };
    struct Inventory {
        desktop: bool,
        foreground: HWND,
        windows: Vec<Window>,
    }
    // windows-capture's convenience enumeration unconditionally excludes
    // GetCurrentProcessId(). Enumerate top-level HWNDs ourselves so read-only
    // observation can include the host; the WGC capture path stays shared.
    unsafe extern "system" fn collect(window: HWND, context: LPARAM) -> BOOL {
        let inventory = unsafe { &mut *(context.0 as *mut Inventory) };
        let mut client = RECT::default();
        let ex = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
        let eligible = unsafe {
            IsWindowVisible(window).as_bool()
                && GetClientRect(window, &mut client).is_ok()
                && GetWindowLongPtrW(window, GWL_STYLE) & WS_CHILD.0 as isize == 0
                && if inventory.desktop {
                    let passthrough = WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0;
                    // A restored Qt window or the focus-taking control bar
                    // may still carry temporary click-through styles. Keep
                    // its real position in the stack for read-only capture.
                    !IsIconic(window).as_bool()
                        && (ex & passthrough != passthrough || window == inventory.foreground)
                } else {
                    ex & WS_EX_TOOLWINDOW.0 == 0
                }
        };
        if eligible {
            inventory.windows.push(Window::from_raw_hwnd(window.0));
        }
        BOOL(1)
    }
    let mut inventory = Inventory {
        desktop,
        foreground: foreground_surface(),
        windows: Vec::new(),
    };
    unsafe {
        EnumWindows(
            Some(collect),
            LPARAM(std::ptr::addr_of_mut!(inventory) as isize),
        )
    }
    .map_err(|error| platform_error("enumerate top-level windows", error))?;
    // EnumWindows only promises desktop-app windows. A packaged Start
    // or Search surface can own the keyboard yet be absent from its list.
    // Recover only the actual signed system host. Insert at its real Z
    // position (including overlays); do not assume a foreground is topmost.
    if desktop
        && !inventory.foreground.0.is_null()
        && !inventory
            .windows
            .iter()
            .any(|w| w.as_raw_hwnd() == inventory.foreground.0)
    {
        use windows::Win32::UI::WindowsAndMessaging::{GetWindow, GW_HWNDPREV};
        let foreground = inventory.foreground;
        let candidate = Window::from_raw_hwnd(foreground.0);
        if snapshot(&candidate).ok().is_some_and(|w| {
            w.focused
                && !w.minimized
                && (start::system_host(&w) || taskbar::system_panel(&w))
                && capture::ensure_visible(&w).is_ok()
        }) {
            let mut current = foreground;
            let position = (0..256).find_map(|_| {
                let Ok(prev) = (unsafe { GetWindow(current, GW_HWNDPREV) }) else {
                    return Some(0);
                };
                if prev == current || prev == foreground {
                    return None;
                }
                current = prev;
                inventory
                    .windows
                    .iter()
                    .position(|w| w.as_raw_hwnd() == prev.0)
                    .map(|i| i + 1)
            });
            if let Some(index) = position.filter(|_| unsafe { GetForegroundWindow() } == foreground)
            {
                inventory.windows.insert(index, candidate);
            }
        }
    }
    if desktop {
        surfaces::include_overlays(&mut inventory.windows, inventory.foreground);
    }
    let mut result = Vec::new();
    for window in inventory.windows {
        let Ok(mut snapshot) = snapshot(&window) else {
            continue;
        };
        if snapshot.width == 0 || snapshot.height == 0 {
            continue;
        }
        if desktop {
            if capture::ensure_visible(&snapshot).is_err() {
                continue;
            }
            // Keep non-controllable surfaces as occluders. Untitled shell
            // windows, palettes and dialogs are part of the desktop too.
            snapshot.observation_only |= protected_system_process(&snapshot.app_name)
                || capture::excluded_from_capture(&snapshot);
            let ex = unsafe { GetWindowLongPtrW(hwnd(snapshot.id), GWL_EXSTYLE) } as u32;
            let layered_tool = WS_EX_LAYERED.0 | WS_EX_TOOLWINDOW.0;
            snapshot.layered_tool = !snapshot.focused && ex & layered_tool == layered_tool;
            if snapshot.focused {
                let passthrough = WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0;
                snapshot.observation_only |= ex & passthrough == passthrough;
            }
            snapshot.modal_owner = observed_modal_owner(&snapshot);
        } else if snapshot.title.trim().is_empty() || protected_system_process(&snapshot.app_name) {
            continue;
        }
        result.push((window, snapshot));
    }
    Ok(result)
}

// Remember identity only before an explicitly opened bar takes keyboard
// focus. A switch to another app invalidates the hint. No title or pixels
// are read on the UI thread.
struct PanelFocus {
    panel: u64,
    previous: u64,
    pid: u32,
    thread_id: u32,
    started: u64,
    at: Instant,
}
static PANEL_FOCUS: std::sync::Mutex<Option<PanelFocus>> = std::sync::Mutex::new(None);
const PANEL_FOCUS_TTL: Duration = Duration::from_secs(120);

pub(super) fn remember_panel_focus(panel: u64) {
    let window = unsafe { GetForegroundWindow() };
    let previous = window.0 as usize as u64;
    if panel == 0 || previous == 0 || previous == panel {
        return;
    }
    let mut pid = 0;
    let thread_id = unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    // The microphone consent dialog can temporarily cover the same panel.
    // Its owner still has to be foreground for restoration to be possible.
    if pid == std::process::id() && matches!(window_class(window).as_deref(), Ok("#32770")) {
        return;
    }
    if let Ok(mut slot) = PANEL_FOCUS.lock() {
        if pid == 0 || thread_id == 0 || pid == std::process::id() {
            *slot = None;
            return;
        }
        if let Some(hint) = slot.as_mut().filter(|h| {
            h.panel == panel && h.previous == previous && h.pid == pid && h.thread_id == thread_id
        }) {
            hint.at = Instant::now();
            return;
        }
        // A different window supersedes the old recipient even when its
        // identity is unavailable or it is protected from automation.
        *slot = None;
        let Ok((started, _, name, _)) = process_identity(pid) else {
            return;
        };
        browser::remember_foreground(window);
        if protected_system_process(&name) {
            return;
        }
        *slot = Some(PanelFocus {
            panel,
            previous,
            pid,
            thread_id,
            started,
            at: Instant::now(),
        });
    }
}

/// Only yield keyboard focus if the panel itself is still in front. Never
/// override a user's switch to another app, or resurrect an old handle.
pub(in crate::tools) fn restore_panel_focus(wait: bool) -> bool {
    let target = {
        let Ok(slot) = PANEL_FOCUS.lock() else {
            return false;
        };
        let Some(hint) = slot.as_ref() else {
            return false;
        };
        let front = unsafe { GetForegroundWindow() };
        if front != hwnd(hint.panel) || hint.at.elapsed() > PANEL_FOCUS_TTL {
            return false;
        }
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(front, Some(&mut owner)) };
        if owner != std::process::id() {
            return false;
        }
        let w = hwnd(hint.previous);
        let mut pid = 0;
        let tid = unsafe { GetWindowThreadProcessId(w, Some(&mut pid)) };
        if tid != hint.thread_id
            || pid != hint.pid
            || !process_identity(pid).is_ok_and(|(time, _, name, _)| {
                time == hint.started && !protected_system_process(&name)
            })
            || unsafe {
                !IsWindowVisible(w).as_bool()
                    || IsIconic(w).as_bool()
                    || !IsWindowEnabled(w).as_bool()
                    || GetForegroundWindow() != front
            }
        {
            return false;
        }
        (w, front)
    };
    let _ = unsafe { SetForegroundWindow(target.0) };
    if !wait {
        return unsafe { GetForegroundWindow() } == target.0;
    }
    for _ in 0..32 {
        let active = unsafe { GetForegroundWindow() };
        if active == target.0 {
            return true;
        }
        if !active.0.is_null() && active != target.1 {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    false
}

/// Preserve front-to-back order for resolving a point from a numbered frame.
pub(super) fn fast_surfaces() -> Result<Vec<WindowSnapshot>, super::fast_live::TextViewError> {
    fast_surfaces_for(inventory_foreground())
}

pub(super) fn inventory_foreground() -> u64 {
    foreground_surface().0 as usize as u64
}

pub(super) fn fast_surfaces_for(
    foreground: u64,
) -> Result<Vec<WindowSnapshot>, super::fast_live::TextViewError> {
    use super::fast_live::TextViewError;
    let _physical = PhysicalPixels::enter().map_err(|_| TextViewError::CaptureUnavailable)?;
    let before = hwnd(foreground);
    let windows: Vec<_> = enumerate_windows(true)
        .map_err(|_| TextViewError::CaptureUnavailable)?
        .into_iter()
        .map(|(_, w)| w)
        .collect();
    let after = foreground_surface();
    // Detect a handoff before the expensive bitmap read and UIA scans.
    // A missing, elevated or cloaked foreground must never be guessed.
    if before.0.is_null() || before != after {
        return Err(TextViewError::ForegroundChanged);
    }
    if !windows.iter().any(|w| hwnd(w.id) == before) {
        return Err(TextViewError::ForegroundUnavailable);
    }
    if !foreground_matches(&windows) {
        return Err(TextViewError::ForegroundChanged);
    }
    if let Some(w) = windows.iter().find(|w| w.focused && !w.observation_only) {
        browser::remember_snapshot(w);
    }
    Ok(windows)
}

pub(super) fn is_layered(id: u64) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, GWL_EXSTYLE, WS_EX_LAYERED};
    (unsafe { GetWindowLongPtrW(hwnd(id), GWL_EXSTYLE) } as u32) & WS_EX_LAYERED.0 != 0
}

pub(super) fn isolated_foreground(expected: &WindowSnapshot) -> Option<RgbaImage> {
    if !expected.focused || expected.observation_only || expected.minimized {
        return None;
    }
    let _physical = PhysicalPixels::enter().ok()?;
    let verify = || {
        let (window, current) = current_window(expected).ok()?;
        capture::ensure_visible(&current).ok()?;
        check_input_receiver(&current, false).ok()?;
        (current.focused
            && current.input_epoch == expected.input_epoch
            && same_capture_surface(expected, &current)
            && !capture::excluded_from_capture(&current))
        .then_some(window)
    };
    let image = capture::foreground_only(verify()?, expected)?;
    verify()?;
    (!fast_private_window(expected)).then_some(image)
}

/// The desktop compositor does not use the per-window WGC permissions.
/// Check exclusions after reading pixels as well as before committing.
pub(super) fn fast_private_window(window: &WindowSnapshot) -> bool {
    screen_protection(window).unwrap_or(true)
}

/// A temporarily unavailable UIA provider is still masked. Distinguish it
/// from an affirmative exclusion so the original pixels can be discarded
/// before one completely independent read of the same receiver.
pub(super) fn screen_protection(window: &WindowSnapshot) -> Option<bool> {
    if protected_system_process(&window.app_name) || capture::excluded_from_capture(window) {
        return Some(true);
    }
    if window.focused && editor::private_focus(window)? {
        return Some(true);
    }
    editor::protected_form(window)
}

/// An elevated or protected owner may not have disclosed its snapshot.
/// Never publish pixels from a foreground missing from this inventory.
pub(super) fn foreground_matches(windows: &[WindowSnapshot]) -> bool {
    let active = foreground_surface();
    let mut focused = windows.iter().filter(|w| w.focused);
    let expected = focused.next().map(|w| hwnd(w.id));
    !active.0.is_null() && expected == Some(active) && focused.next().is_none()
}

/// Validate the actual foreground after a system switch without using a
/// panel hint, window caption or a guessed position in the switcher.
pub(super) fn foreground_receiver() -> Option<(u64, u32, u64)> {
    let handle = foreground_surface();
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(handle, Some(&mut pid)) };
    if pid == 0 || pid == std::process::id() {
        return None;
    }
    let (started, _, name, _) = process_identity(pid).ok()?;
    (!protected_system_process(&name) && foreground_surface() == handle).then_some((
        handle.0 as usize as u64,
        pid,
        started,
    ))
}

// SendInput does not distinguish a UIPI refusal from other failures. Check
// the actual integrity labels before delivery and still check accepted counts.
fn integrity_level(process: windows::Win32::Foundation::HANDLE) -> Option<u32> {
    use windows::Win32::{
        Security::{
            GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenIntegrityLevel,
            TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
        },
        System::Threading::OpenProcessToken,
    };
    let mut token = windows::Win32::Foundation::HANDLE::default();
    // The aligned buffer holds TOKEN_MANDATORY_LABEL and a maximum-sized SID.
    let mut buffer = [0usize; 32];
    let mut length = 0;
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let result = GetTokenInformation(
            token,
            TokenIntegrityLevel,
            Some(buffer.as_mut_ptr().cast()),
            std::mem::size_of_val(&buffer) as u32,
            &mut length,
        );
        let _ = CloseHandle(token);
        result.ok()?;
        let sid = (*buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        let last = (*GetSidSubAuthorityCount(sid)).checked_sub(1)?;
        Some(*GetSidSubAuthority(sid, u32::from(last)))
    }
}

fn check_input_receiver(window: &WindowSnapshot, pointer: bool) -> Result<(), CoreError> {
    use windows::Win32::System::Threading::GetCurrentProcess;
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, window.pid) }
        .map_err(|_| invalid("Cannot verify the target process for input."))?;
    let level = integrity_level(process);
    unsafe {
        let _ = CloseHandle(process);
    }
    let Some((sender, receiver)) = integrity_level(unsafe { GetCurrentProcess() }).zip(level)
    else {
        return Err(invalid(
            "Cannot verify Windows input integrity. No input was sent.",
        ));
    };
    if receiver > sender {
        return Err(invalid(
            "An elevated window blocks input. Select a normal window.",
        ));
    }
    check_input_queue(window, pointer)
}

fn check_input_queue(window: &WindowSnapshot, pointer: bool) -> Result<(), CoreError> {
    use windows::Win32::UI::WindowsAndMessaging::{GetGUIThreadInfo, GUITHREADINFO};
    let target = hwnd(window.id);
    let thread = unsafe { GetWindowThreadProcessId(target, None) };
    if thread == 0 || !unsafe { IsWindowEnabled(target) }.as_bool() {
        return Err(invalid(
            "The receiver is unavailable or blocked by a dialog.",
        ));
    }
    // A click may target a visible background window. The foreground queue
    // can own a capture even when WindowFromPoint identifies our target.
    for queue in [0, thread] {
        let mut gui = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        unsafe { GetGUIThreadInfo(queue, &mut gui) }
            .map_err(|_| invalid("Windows could not verify the active input queue."))?;
        if pointer && !gui.hwndCapture.0.is_null() && !menus::owns_pointer_capture(window, &gui) {
            return Err(invalid(
                "Mouse capture is active. Wait for release and observe again.",
            ));
        }
        if !gui.hwndMenuOwner.0.is_null()
            && gui.hwndMenuOwner != target
            && unsafe { GetAncestor(gui.hwndMenuOwner, GA_ROOT) } != target
            // A native popup is a separate top-level hit surface. Only
            // accept its own active menu loop, never another app's menu.
            && !(pointer && input_state::native_menu(window, &gui))
        {
            return Err(invalid(
                "Another window owns the active menu. Observe again.",
            ));
        }
        if queue == 0 && gui.hwndActive == target {
            break;
        }
    }
    Ok(())
}

pub(super) fn check_fast_surface(
    window: &WindowSnapshot,
    points: &[(i32, i32)],
    navigation: bool,
) -> Result<(), CoreError> {
    let _physical = PhysicalPixels::enter()?;
    let (_, current) = current_window(window)?;
    capture::ensure_visible(&current)?;
    check_input_receiver(&current, !points.is_empty())?;
    // A browser can update its tab title long after the OS reports the
    // switch. Navigation is bound to the same process, HWND, geometry,
    // input epoch and foreground, not the changing document title.
    if window.input_epoch != current.input_epoch {
        return Err(invalid("User input took over after the frame was sampled."));
    }
    if !same_capture_geometry(window, &current) || (!navigation && window.title != current.title) {
        return Err(invalid(crate::live_analysis::control_session::STALE_VIEW));
    }
    if fast_private_window(&current) {
        return Err(invalid("The target is protected. No input was sent."));
    }
    if points.is_empty() && !current.focused {
        return Err(invalid("Keyboard focus left the observed desktop window."));
    }
    for &point in points {
        ensure_point_targets_window(point, &current)?;
    }
    Ok(())
}

/// Read-only shortcut hints require the real keyboard owner, never the
/// control bar's remembered target or an active dialog/tool window.
pub(super) fn shortcut_focus(window: &WindowSnapshot, focus: u64) -> bool {
    let Some(gui) = input_state::queue() else {
        return false;
    };
    let target = hwnd(window.id);
    let mut pid = 0;
    focus != 0
        && gui.hwndActive == target
        && gui.hwndFocus == hwnd(focus)
        && gui.hwndCapture.0.is_null()
        && gui.hwndMenuOwner.0.is_null()
        && gui.hwndMoveSize.0.is_null()
        && browser::eligible(target)
        && unsafe {
            IsWindowEnabled(target).as_bool()
                && IsWindowEnabled(gui.hwndFocus).as_bool()
                && IsWindowVisible(gui.hwndFocus).as_bool()
                && GetAncestor(gui.hwndFocus, GA_ROOT) == target
                && GetWindowThreadProcessId(gui.hwndFocus, Some(&mut pid)) != 0
                && pid == window.pid
                && GetWindow(target, GW_ENABLEDPOPUP).is_ok_and(|p| p == target)
        }
}

pub(super) fn focused_control_target(windows: &[WindowSnapshot]) -> Option<u64> {
    let front = unsafe { GetForegroundWindow() }.0 as usize as u64;
    let slot = PANEL_FOCUS.lock().ok()?;
    let hint = slot.as_ref();
    if let Some(active) = windows
        .iter()
        .find(|w| w.id == front && w.focused && !w.observation_only && !w.minimized)
    {
        return Some(active.id);
    }
    let hint = hint?;
    if front != hint.panel || hint.at.elapsed() > PANEL_FOCUS_TTL {
        return None;
    }
    let window = windows.iter().find(|w| {
        w.id == hint.previous
            && w.pid == hint.pid
            && w.process_started_at_100ns == hint.started
            && !w.observation_only
            && !w.minimized
    })?;
    let mut pid = 0;
    let tid = unsafe { GetWindowThreadProcessId(hwnd(window.id), Some(&mut pid)) };
    (tid == hint.thread_id && pid == hint.pid).then_some(window.id)
}

// Keep the native stacking order. Minimized apps participate in
// discovery only. No focus changes or background pixel reads here.
pub(super) fn running_windows() -> Result<Vec<WindowSnapshot>, CoreError> {
    Ok(enumerated_windows()?
        .into_iter()
        .filter_map(|(_, w)| {
            (!w.observation_only
                && browser::eligible(hwnd(w.id))
                && !capture::excluded_from_capture(&w)
                && (w.minimized || capture::ensure_visible(&w).is_ok())
                && !matches!(
                    w.window_class.as_str(),
                    "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
                ))
            .then_some(w)
        })
        .collect())
}

pub(super) fn list_windows() -> Result<Vec<WindowSnapshot>, CoreError> {
    let mut windows = enumerated_windows()?
        .into_iter()
        .map(|(_, mut snapshot)| {
            snapshot.modal_owner = observed_modal_owner(&snapshot);
            snapshot
        })
        .collect::<Vec<_>>();
    windows.sort_by(|left, right| {
        right
            .focused
            .cmp(&left.focused)
            .then_with(|| {
                left.app_name
                    .to_ascii_lowercase()
                    .cmp(&right.app_name.to_ascii_lowercase())
            })
            .then_with(|| left.title.cmp(&right.title))
            .then_with(|| left.id.cmp(&right.id))
    });
    Ok(windows)
}

fn current_window(expected: &WindowSnapshot) -> Result<(Window, WindowSnapshot), CoreError> {
    current_window_for_access(expected, false)
}

fn current_window_for_access(
    expected: &WindowSnapshot,
    allow_host: bool,
) -> Result<(Window, WindowSnapshot), CoreError> {
    let handle = hwnd(expected.id);
    if !unsafe { IsWindow(Some(handle)).as_bool() } {
        return Err(CoreError::NotFound(format!(
            "Observed window {} no longer exists.",
            expected.id
        )));
    }
    let window = Window::from_raw_hwnd(handle.0);
    let mut current = snapshot(&window)?;
    if current.pid != expected.pid
        || current.process_started_at_100ns != expected.process_started_at_100ns
        || current.executable_path_hash != expected.executable_path_hash
        || current.window_class != expected.window_class
        || current.session_id != expected.session_id
        || current.app_name != expected.app_name
    {
        return Err(invalid(format!(
            "Window {} changed owner since observation; refusing stale desktop access.",
            expected.id
        )));
    }
    if !allow_host && current.observation_only {
        return Err(invalid(
            "Nexa windows and approval surfaces are protected from computer control.",
        ));
    }
    if protected_system_process(&current.app_name) {
        return Err(invalid(
            "Windows credential, consent, lock, and logon surfaces are protected from computer control.",
        ));
    }
    if expected.modal_owner.is_some() {
        current.modal_owner = observed_modal_owner(&current);
        if !modal_owner_matches(
            expected.modal_owner.as_deref(),
            current.modal_owner.as_deref(),
        ) {
            return Err(invalid(
                "The modal owner relationship changed. Observe the window again.",
            ));
        }
    }
    Ok((window, current))
}

pub(super) fn verify_modal_target(expected: &WindowSnapshot) -> Result<(), CoreError> {
    current_window(expected).map(|_| ())
}

pub(super) fn user_share_windows() -> Result<Vec<super::UserShareWindow>, CoreError> {
    use base64::Engine;
    let mut sources = enumerated_windows()?
        .into_iter()
        .filter(|(_, window)| !window.minimized)
        .take(100)
        .map(|(_, window)| {
            let encoded = serde_json::to_vec(&window)
                .map_err(|error| platform_error("encode window source", error))?;
            Ok(super::UserShareWindow {
                id: base64::engine::general_purpose::STANDARD.encode(encoded),
                title: window.title,
                app_name: window.app_name,
                width: window.width,
                height: window.height,
            })
        })
        .collect::<Result<Vec<_>, CoreError>>()?;
    sources.sort_by(|left, right| {
        left.app_name
            .cmp(&right.app_name)
            .then_with(|| left.title.cmp(&right.title))
    });
    Ok(sources)
}

pub(super) fn capture_user_share_window(source_id: &str) -> Result<String, CoreError> {
    let _physical_pixels = PhysicalPixels::enter()?;
    use base64::Engine;
    if source_id.len() > 16_384 {
        return Err(invalid("Invalid window sharing source"));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(source_id)
        .map_err(|error| platform_error("decode window sharing source", error))?;
    let expected: WindowSnapshot = serde_json::from_slice(&bytes)
        .map_err(|error| platform_error("decode window sharing identity", error))?;
    let (window, current) = current_window_for_access(&expected, true)?;
    if current.minimized {
        return Err(invalid(
            "The shared window is minimized; restore it and start sharing again.",
        ));
    }
    let image = capture_rgba(window, &current)?.image;
    current_window_for_access(&expected, true)?;
    let image = DynamicImage::ImageRgba8(image)
        .thumbnail(MAX_CAPTURE_EDGE, MAX_CAPTURE_EDGE)
        .to_rgb8();
    let mut encoded = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, 70)
        .encode(
            image.as_raw(),
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|error| platform_error("encode shared window frame", error))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(encoded))
}

fn same_capture_surface(left: &WindowSnapshot, right: &WindowSnapshot) -> bool {
    left.title == right.title && same_capture_geometry(left, right)
}

fn same_capture_geometry(left: &WindowSnapshot, right: &WindowSnapshot) -> bool {
    left.id == right.id
        && left.dpi == right.dpi
        && left.pid == right.pid
        && left.process_started_at_100ns == right.process_started_at_100ns
        && left.executable_path_hash == right.executable_path_hash
        && left.window_class == right.window_class
        && left.session_id == right.session_id
        && left.x == right.x
        && left.y == right.y
        && left.width == right.width
        && left.height == right.height
        && left.minimized == right.minimized
}

struct ComApartment;

impl ComApartment {
    fn initialize() -> Result<Self, CoreError> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map_err(|error| platform_error("initialize Windows COM apartment", error))?;
        Ok(Self)
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn create_automation() -> Result<IUIAutomation, CoreError> {
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(|error| platform_error("create Windows UI Automation client", error))?;
    if let Ok(timeouts) = automation.cast::<IUIAutomation2>() {
        unsafe {
            let _ = timeouts.SetConnectionTimeout(750);
            let _ = timeouts.SetTransactionTimeout(1_000);
        }
    }
    Ok(automation)
}

fn control_role(control_type: UIA_CONTROLTYPE_ID) -> &'static str {
    match control_type {
        value if value == UIA_ButtonControlTypeId => "button",
        value if value == UIA_CheckBoxControlTypeId => "checkbox",
        value if value == UIA_ComboBoxControlTypeId => "combobox",
        value if value == UIA_DataItemControlTypeId => "data_item",
        value if value == UIA_DocumentControlTypeId => "document",
        value if value == UIA_EditControlTypeId => "edit",
        value if value == UIA_HyperlinkControlTypeId => "link",
        value if value == UIA_ListItemControlTypeId => "list_item",
        value if value == UIA_MenuItemControlTypeId => "menu_item",
        value if value == UIA_PaneControlTypeId => "pane",
        value if value == UIA_RadioButtonControlTypeId => "radio_button",
        value if value == UIA_SliderControlTypeId => "slider",
        value if value == UIA_SpinnerControlTypeId => "spinner",
        value if value == UIA_TabItemControlTypeId => "tab_item",
        value if value == UIA_TextControlTypeId => "text",
        value if value == UIA_TreeItemControlTypeId => "tree_item",
        value if value == UIA_WindowControlTypeId => "window",
        _ => "control",
    }
}

fn element_actions(
    control_type: UIA_CONTROLTYPE_ID,
    enabled: bool,
    focusable: bool,
    password: bool,
    invokable: bool,
    read_only: Option<bool>,
) -> Vec<String> {
    if !enabled {
        return Vec::new();
    }
    let mut actions = Vec::new();
    if focusable
        || matches!(
            control_type,
            value if value == UIA_ButtonControlTypeId
                || value == UIA_CheckBoxControlTypeId
                || value == UIA_ComboBoxControlTypeId
                || value == UIA_DataItemControlTypeId
                || value == UIA_EditControlTypeId
                || value == UIA_HyperlinkControlTypeId
                || value == UIA_ListItemControlTypeId
                || value == UIA_MenuItemControlTypeId
                || value == UIA_RadioButtonControlTypeId
                || value == UIA_SliderControlTypeId
                || value == UIA_SpinnerControlTypeId
                || value == UIA_TabItemControlTypeId
                || value == UIA_TreeItemControlTypeId
        )
    {
        actions.push("click".to_string());
    }
    if invokable {
        actions.push("invoke".to_string());
    }
    if !password && read_only == Some(false) {
        actions.push("set_value".to_string());
    }
    actions
}

fn semantic_cache_request(
    automation: &IUIAutomation,
) -> Result<IUIAutomationCacheRequest, CoreError> {
    let request = unsafe { automation.CreateCacheRequest() }
        .map_err(|error| platform_error("create UI Automation cache request", error))?;
    for property in [
        UIA_AutomationIdPropertyId,
        UIA_BoundingRectanglePropertyId,
        UIA_ControlTypePropertyId,
        UIA_HasKeyboardFocusPropertyId,
        UIA_IsEnabledPropertyId,
        UIA_IsKeyboardFocusablePropertyId,
        UIA_IsOffscreenPropertyId,
        UIA_IsPasswordPropertyId,
        UIA_NamePropertyId,
        UIA_ValueIsReadOnlyPropertyId,
        UIA_ToggleToggleStatePropertyId,
        UIA_SelectionItemIsSelectedPropertyId,
        UIA_ExpandCollapseExpandCollapseStatePropertyId,
    ] {
        unsafe { request.AddProperty(property) }
            .map_err(|error| platform_error("configure UI Automation cache", error))?;
    }
    for pattern in [
        UIA_InvokePatternId,
        UIA_ValuePatternId,
        UIA_TogglePatternId,
        UIA_SelectionItemPatternId,
        UIA_ExpandCollapsePatternId,
    ] {
        unsafe { request.AddPattern(pattern) }
            .map_err(|error| platform_error("cache UI Automation patterns", error))?;
    }
    unsafe { request.SetTreeScope(TreeScope_Element) }
        .map_err(|error| platform_error("scope UI Automation cache", error))?;
    Ok(request)
}

fn value_cache_request(automation: &IUIAutomation) -> Result<IUIAutomationCacheRequest, CoreError> {
    let request = unsafe { automation.CreateCacheRequest() }
        .map_err(|error| platform_error("create UI Automation value cache", error))?;
    for property in [UIA_IsPasswordPropertyId, UIA_ValueValuePropertyId] {
        unsafe { request.AddProperty(property) }
            .map_err(|error| platform_error("configure UI Automation value cache", error))?;
    }
    unsafe { request.AddPattern(UIA_ValuePatternId) }
        .map_err(|error| platform_error("cache UI Automation value pattern", error))?;
    unsafe { request.SetTreeScope(TreeScope_Element) }
        .map_err(|error| platform_error("scope UI Automation value cache", error))?;
    Ok(request)
}

fn retain_element_value(
    element: &IUIAutomationElement,
    snapshot: &mut UiElementSnapshot,
    request: &IUIAutomationCacheRequest,
    remaining: &mut usize,
) {
    // Never request Value for a password or an unrecognized provider.
    // Values are fetched only for retained elements, after the bounded
    // metadata scan. The fresh cache includes IsPassword in the same read.
    if snapshot.password || snapshot.state.read_only.is_none() {
        return;
    }
    let Ok(current) = (unsafe { element.BuildUpdatedCache(request) }) else {
        return;
    };
    if unsafe { current.CachedIsPassword() }.map_or(true, |password| password.as_bool()) {
        snapshot.password = true;
        snapshot.name.clear();
        snapshot.actions.retain(|action| action != "set_value");
        return;
    }
    let Ok(pattern) =
        (unsafe { current.GetCachedPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) })
    else {
        return;
    };
    if let Ok(value) = unsafe { pattern.CachedValue() } {
        snapshot.state.value = Some(UiElementValue::bounded(&value.to_string(), remaining));
    }
}

fn truncate_text(value: BSTR, max_chars: usize) -> String {
    let value = value.to_string();
    if value.chars().count() <= max_chars {
        value
    } else {
        value.chars().take(max_chars).collect()
    }
}

fn clipped_element_bounds(
    rect: RECT,
    window: &WindowSnapshot,
    image_width: u32,
    image_height: u32,
) -> Option<(ElementBounds, ElementBounds)> {
    let window_right = i64::from(window.x) + i64::from(window.width);
    let window_bottom = i64::from(window.y) + i64::from(window.height);
    let left = i64::from(rect.left).max(i64::from(window.x));
    let top = i64::from(rect.top).max(i64::from(window.y));
    let right = i64::from(rect.right).min(window_right);
    let bottom = i64::from(rect.bottom).min(window_bottom);
    if right <= left || bottom <= top || window.width == 0 || window.height == 0 {
        return None;
    }
    let screen_bounds = ElementBounds {
        x: left as i32,
        y: top as i32,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
    };
    let scale_x = image_width as f64 / window.width as f64;
    let scale_y = image_height as f64 / window.height as f64;
    let image_bounds = ElementBounds {
        x: (((left - i64::from(window.x)) as f64 * scale_x).round() as i32)
            .clamp(0, image_width.saturating_sub(1) as i32),
        y: (((top - i64::from(window.y)) as f64 * scale_y).round() as i32)
            .clamp(0, image_height.saturating_sub(1) as i32),
        width: (((right - left) as f64 * scale_x).round() as u32)
            .max(1)
            .min(image_width),
        height: (((bottom - top) as f64 * scale_y).round() as u32)
            .max(1)
            .min(image_height),
    };
    Some((image_bounds, screen_bounds))
}

fn cached_element_snapshot(
    element: &IUIAutomationElement,
    window: &WindowSnapshot,
    image_width: u32,
    image_height: u32,
) -> Option<UiElementSnapshot> {
    let offscreen = unsafe { element.CachedIsOffscreen() }
        .ok()
        .is_some_and(|value| value.as_bool());
    if offscreen {
        return None;
    }
    let control_type = unsafe { element.CachedControlType() }.ok()?;
    let rect = unsafe { element.CachedBoundingRectangle() }.ok()?;
    let (bounds, screen_bounds) = clipped_element_bounds(rect, window, image_width, image_height)?;
    let mut name = unsafe { element.CachedName() }
        .map(|value| truncate_text(value, 256))
        .unwrap_or_default();
    let automation_id = unsafe { element.CachedAutomationId() }
        .map(|value| truncate_text(value, 128))
        .unwrap_or_default();
    let enabled = unsafe { element.CachedIsEnabled() }.ok()?.as_bool();
    let focused = unsafe { element.CachedHasKeyboardFocus() }
        .ok()
        .is_some_and(|value| value.as_bool());
    let keyboard_focusable = unsafe { element.CachedIsKeyboardFocusable() }
        .ok()
        .is_some_and(|value| value.as_bool());
    let password = unsafe { element.CachedIsPassword() }.ok()?.as_bool();
    if password {
        name.clear();
    }
    let read_only =
        unsafe { element.GetCachedPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }
            .ok()
            .and_then(|pattern| unsafe { pattern.CachedIsReadOnly() }.ok())
            .map(|value| value.as_bool());
    let toggle_state =
        unsafe { element.GetCachedPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) }
            .ok()
            .and_then(|pattern| unsafe { pattern.CachedToggleState() }.ok())
            .and_then(|state| match state {
                value if value == ToggleState_Off => Some("off"),
                value if value == ToggleState_On => Some("on"),
                value if value == ToggleState_Indeterminate => Some("indeterminate"),
                _ => None,
            });
    let selected = unsafe {
        element.GetCachedPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
    }
    .ok()
    .and_then(|pattern| unsafe { pattern.CachedIsSelected() }.ok())
    .map(|value| value.as_bool());
    let expand_collapse_state = unsafe {
        element
            .GetCachedPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
    }
    .ok()
    .and_then(|pattern| unsafe { pattern.CachedExpandCollapseState() }.ok())
    .and_then(|state| match state {
        value if value == ExpandCollapseState_Collapsed => Some("collapsed"),
        value if value == ExpandCollapseState_Expanded => Some("expanded"),
        value if value == ExpandCollapseState_PartiallyExpanded => Some("partially_expanded"),
        value if value == ExpandCollapseState_LeafNode => Some("leaf"),
        _ => None,
    });
    let invokable =
        unsafe { element.GetCachedPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) }
            .is_ok()
            || toggle_state.is_some()
            || selected.is_some()
            || expand_collapse_state.is_some_and(|state| state != "leaf");
    let mut actions = element_actions(
        control_type,
        enabled,
        keyboard_focusable,
        password,
        invokable,
        read_only,
    );
    if enabled && expand_collapse_state.is_some_and(|state| state != "leaf") {
        actions.extend(["expand".to_owned(), "collapse".to_owned()]);
    }
    let interactive = !actions.is_empty();
    if !focused
        && !interactive
        && control_type != UIA_DocumentControlTypeId
        && name.trim().is_empty()
        && read_only.is_none()
    {
        return None;
    }
    Some(UiElementSnapshot {
        menu_image: None,
        menu_target: None,
        id: String::new(),
        role: control_role(control_type).to_string(),
        name,
        automation_id,
        bounds,
        enabled,
        focused,
        keyboard_focusable,
        interactive,
        password,
        actions,
        state: UiElementState {
            value: None,
            read_only,
            toggle_state,
            selected,
            expand_collapse_state,
            text_ranges: None,
        },
        screen_bounds,
    })
}

/// Read only the requested range type from one retained editor/document. The
/// bounded GetText call applies inside the provider, before crossing COM.
fn read_text_ranges(
    element: &IUIAutomationElement,
    kind: TextRangeKind,
) -> Option<TextRangeEvidence> {
    const MAX_RANGES: i32 = 8;
    const MAX_UNITS: usize = 1024;
    unsafe {
        if element.CurrentIsPassword().ok()?.as_bool() {
            return None;
        }
        let pattern = element
            .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .ok()?;
        let ranges = match kind {
            TextRangeKind::Selection => pattern.GetSelection(),
            TextRangeKind::Visible => pattern.GetVisibleRanges(),
        }
        .ok()?;
        let count = ranges.Length().ok()?;
        let mut evidence = TextRangeEvidence {
            kind,
            ranges: Vec::new(),
            truncated: count > MAX_RANGES,
        };
        let mut remaining = MAX_UNITS;
        for index in 0..count.min(MAX_RANGES) {
            if remaining == 0 {
                evidence.truncated = true;
                break;
            }
            let range = ranges.GetElement(index).ok()?;
            // A document can contain nested editors. Don't return text from
            // embedded controls or from a password/unknown enclosing element.
            if range
                .GetEnclosingElement()
                .ok()?
                .CurrentIsPassword()
                .ok()?
                .as_bool()
                || range.GetChildren().ok()?.Length().ok()? != 0
            {
                return None;
            }
            let raw = range.GetText((remaining + 1) as i32).ok()?;
            let mut units: &[u16] = &raw;
            if units.len() > remaining {
                units = &units[..remaining];
                if units
                    .last()
                    .is_some_and(|last| (0xD800..=0xDBFF).contains(last))
                {
                    units = &units[..units.len() - 1];
                }
                evidence.truncated = true;
                remaining = 0;
            } else {
                remaining -= units.len();
            }
            if !units.is_empty() {
                evidence.ranges.push(String::from_utf16_lossy(units));
            }
        }
        if element.CurrentIsPassword().ok()?.as_bool() {
            return None;
        }
        Some(evidence)
    }
}

// UIA returns S_OK and a null element at the end of a branch. windows-rs
// represents that result as Error::empty(). Preserve actual provider failures.
fn walk_neighbor(
    result: windows::core::Result<IUIAutomationElement>,
) -> Result<Option<IUIAutomationElement>, CoreError> {
    match result {
        Ok(element) => Ok(Some(element)),
        Err(error) if error.code() == windows::core::Error::empty().code() => Ok(None),
        Err(error) => Err(platform_error(
            "walk the target window accessibility tree",
            error,
        )),
    }
}

/// Traverse the selected window's control view depth first. Cache just the
/// current node; FindAllBuildCache(Descendants) can materialize the entire UI
/// before a local output limit has a chance to take effect.
fn visit_controls(
    automation: &IUIAutomation,
    root: &IUIAutomationElement,
    request: &IUIAutomationCacheRequest,
    limit: usize,
    visit: impl FnMut(&IUIAutomationElement) -> Result<(), CoreError>,
) -> Result<bool, CoreError> {
    let walker = unsafe { automation.ControlViewWalker() }
        .map_err(|error| platform_error("open the control-view walker", error))?;
    let deadline = Instant::now() + Duration::from_secs(2);
    walk_controls(
        automation,
        &walker,
        root,
        request,
        limit,
        || Instant::now() < deadline,
        visit,
    )
}

fn walk_controls(
    automation: &IUIAutomation,
    walker: &windows::Win32::UI::Accessibility::IUIAutomationTreeWalker,
    root: &IUIAutomationElement,
    request: &IUIAutomationCacheRequest,
    limit: usize,
    valid: impl Fn() -> bool,
    mut visit: impl FnMut(&IUIAutomationElement) -> Result<(), CoreError>,
) -> Result<bool, CoreError> {
    if !valid() {
        return Ok(false);
    }
    // A filtered walker flattens all nodes excluded by its condition. If
    // that includes the starting HWND, "next sibling" can leave the HWND.
    // Refuse that view before requesting even the first child.
    let anchored = unsafe { walker.NormalizeElement(root) }
        .and_then(|normalized| unsafe { automation.CompareElements(root, &normalized) })
        .is_ok_and(|same| same.as_bool());
    if !anchored || !valid() {
        return Err(invalid(
            "The control view is not rooted at the requested window.",
        ));
    }
    let mut next = walk_neighbor(unsafe { walker.GetFirstChildElementBuildCache(root, request) })?;
    let mut parents = Vec::new();
    let mut visited = 0;
    while let Some(mut current) = next.take() {
        if visited >= limit || !valid() {
            return Ok(false);
        }
        visit(&current)?;
        visited += 1;
        if !valid() {
            return Ok(false);
        }
        next = walk_neighbor(unsafe { walker.GetFirstChildElementBuildCache(&current, request) })?;
        if next.is_some() {
            parents.push(current);
            continue;
        }
        loop {
            if !valid() {
                return Ok(false);
            }
            next = walk_neighbor(unsafe {
                walker.GetNextSiblingElementBuildCache(&current, request)
            })?;
            if next.is_some() {
                break;
            }
            let Some(parent) = parents.pop() else {
                return Ok(true);
            };
            current = parent;
        }
    }
    Ok(true)
}

// Query only the name and bounds of an exact foreground button. No
// editable values, patterns, window text export, or generated input. An
// incomplete walk cannot establish uniqueness, even after one hit.
pub(super) fn named_button_center(
    probe: &FastProbe,
    window: &WindowSnapshot,
    label: &str,
    valid: impl Fn() -> bool,
) -> Option<(i32, i32)> {
    if !valid() || !window.focused || window.minimized || window.observation_only {
        return None;
    }
    let _physical = PhysicalPixels::enter().ok()?;
    // Includes the current window's private focus and protected form checks.
    check_fast_surface(window, &[], false).ok()?;
    let automation = &probe.automation;
    let request = &probe.request;
    let root = unsafe { automation.ElementFromHandle(hwnd(window.id)) }.ok()?;
    if !valid() {
        return None;
    }
    let mut hit = None;
    let walker = unsafe { automation.ControlViewWalker() }.ok()?;
    let complete = walk_controls(automation, &walker, &root, request, 192, &valid, |node| {
        if !valid() {
            return Err(invalid("Local guide lookup expired."));
        }
        let unavailable = || invalid("The button cannot be verified.");
        if unsafe { node.CachedControlType() }.map_err(|_| unavailable())?
            != UIA_ButtonControlTypeId
            || unsafe { node.CachedIsOffscreen() }
                .map_err(|_| unavailable())?
                .as_bool()
            || unsafe { node.CachedIsPassword() }
                .map_err(|_| unavailable())?
                .as_bool()
        {
            return Ok(());
        }
        let name = unsafe { node.CachedName() }.map_err(|_| unavailable())?;
        if name.len() > 64 || !name.to_string().trim().eq_ignore_ascii_case(label) {
            return Ok(());
        }
        if hit.is_some()
            || !unsafe { node.CachedIsEnabled() }
                .map_err(|_| unavailable())?
                .as_bool()
        {
            return Err(unavailable());
        }
        let rect = unsafe { node.CachedBoundingRectangle() }.map_err(|_| unavailable())?;
        let (w, h) = (
            rect.right.saturating_sub(rect.left),
            rect.bottom.saturating_sub(rect.top),
        );
        if !(12..=900).contains(&w)
            || !(12..=300).contains(&h)
            || rect.left < window.x
            || rect.top < window.y
            || rect.right > window.x.saturating_add_unsigned(window.width)
            || rect.bottom > window.y.saturating_add_unsigned(window.height)
        {
            return Err(unavailable());
        }
        hit = Some((node.clone(), rect.left + w / 2, rect.top + h / 2));
        Ok(())
    })
    .ok()?;
    if !valid() || !complete {
        return None;
    }
    let (expected, x, y) = hit?;
    let at =
        unsafe { automation.ElementFromPoint(windows::Win32::Foundation::POINT { x, y }) }.ok()?;
    if !unsafe { automation.CompareElements(&expected, &at) }
        .ok()?
        .as_bool()
        || !valid()
    {
        return None;
    }
    check_fast_surface(window, &[(x, y)], false).ok()?;
    Some((x, y))
}

fn text_context_target<'a>(
    controls: impl Iterator<Item = (bool, bool, &'a str)>,
    truncated: bool,
) -> Option<usize> {
    let mut documents = 0;
    let mut document = None;
    for (index, (focused, password, role)) in controls.enumerate() {
        if focused && password {
            return None;
        }
        if focused && matches!(role, "edit" | "document") {
            return Some(index);
        }
        if role == "document" {
            documents += 1;
            document = (!password).then_some(index);
        }
    }
    if truncated || documents != 1 {
        return None;
    }
    document
}

fn collect_elements(
    window: &WindowSnapshot,
    image_width: u32,
    image_height: u32,
    options: CaptureOptions,
) -> Result<(Vec<UiElementSnapshot>, bool), CoreError> {
    let max_elements = options.max_elements;
    let _apartment = ComApartment::initialize()?;
    let automation = create_automation()?;
    let request = semantic_cache_request(&automation)?;
    let root = unsafe { automation.ElementFromHandle(hwnd(window.id)) }
        .map_err(|error| platform_error("inspect target window with UI Automation", error))?;
    let mut projected = Vec::new();
    let complete = visit_controls(
        &automation,
        &root,
        &request,
        max_elements.saturating_mul(8).clamp(100, 2_000),
        |element| {
            if let Some(snapshot) =
                cached_element_snapshot(element, window, image_width, image_height)
            {
                projected.push((snapshot, element.clone()));
            }
            Ok(())
        },
    )?;
    projected.sort_by_key(|(element, _)| {
        (
            !element.focused,
            element.state.selected != Some(true),
            !element.interactive,
            element.bounds.y,
            element.bounds.x,
        )
    });
    let truncated = !complete || projected.len() > max_elements;
    projected.truncate(max_elements);
    let value_request = value_cache_request(&automation)?;
    let mut remaining_value_characters = 8_192;
    for (index, (snapshot, element)) in projected.iter_mut().enumerate() {
        snapshot.id = format!("e{}", index + 1);
        retain_element_value(
            element,
            snapshot,
            &value_request,
            &mut remaining_value_characters,
        );
    }
    if let Some(kind) = options.text_context {
        // Prefer the focused editor. Otherwise only a unique document gives a
        // definite target. Never substitute another field for a protected one.
        let target = text_context_target(
            projected
                .iter()
                .map(|(s, _)| (s.focused, s.password, s.role.as_str())),
            truncated,
        );
        if let Some((s, element)) = target.and_then(|index| projected.get_mut(index)) {
            s.state.text_ranges = read_text_ranges(element, kind);
        }
    }
    Ok((
        projected
            .into_iter()
            .map(|(snapshot, _)| snapshot)
            .collect(),
        truncated,
    ))
}

pub(super) fn capture_window(
    expected: &WindowSnapshot,
    options: CaptureOptions,
) -> Result<CapturedWindow, CoreError> {
    let _capture_scope = options
        .include_elements
        .then(|| capture::ActionScope::enter(expected));
    observe_window_pixels(
        capture_model_pixels(expected, options.detail_region)?,
        options,
    )
}

pub(super) fn capture_for_wait(
    expected: &WindowSnapshot,
    options: CaptureOptions,
    baseline: Option<super::WaitBaseline>,
) -> Result<Option<CapturedWindow>, CoreError> {
    let pixels = capture_model_pixels(expected, options.detail_region)?;
    if baseline.is_some_and(|baseline| baseline.can_discard(&super::frame_signature(&pixels.image)))
    {
        return Ok(None);
    }
    observe_window_pixels(pixels, options).map(Some)
}

fn observe_window_pixels(
    pixels: WindowPixels,
    options: CaptureOptions,
) -> Result<CapturedWindow, CoreError> {
    let mut capture = capture_elements_for_pixels(pixels, options, true, collect_elements)?;
    if options.include_elements {
        menus::observe(&mut capture, options)?;
        if capture.snapshot.modal_owner.is_some() {
            current_window_for_access(&capture.snapshot, true)?;
        }
    }
    Ok(capture)
}

fn capture_window_with_elements(
    expected: &WindowSnapshot,
    options: CaptureOptions,
    collect: impl FnOnce(
        &WindowSnapshot,
        u32,
        u32,
        CaptureOptions,
    ) -> Result<(Vec<UiElementSnapshot>, bool), CoreError>,
) -> Result<CapturedWindow, CoreError> {
    capture_elements_for_pixels(
        capture_model_pixels(expected, options.detail_region)?,
        options,
        false,
        collect,
    )
}

fn capture_elements_for_pixels(
    pixels: WindowPixels,
    options: CaptureOptions,
    retry_unstable: bool,
    collect: impl FnOnce(
        &WindowSnapshot,
        u32,
        u32,
        CaptureOptions,
    ) -> Result<(Vec<UiElementSnapshot>, bool), CoreError>,
) -> Result<CapturedWindow, CoreError> {
    let _physical_pixels = PhysicalPixels::enter()?;
    let WindowPixels {
        started_at,
        captured_at_ms: observation_captured_at_ms,
        detail,
        snapshot: post_capture,
        image,
        native_dimensions: (native_image_width, native_image_height),
        backend: capture_backend,
    } = pixels;
    let modal_owner = post_capture.modal_owner.clone();
    let (image_width, image_height) = image.dimensions();
    let signature = super::frame_signature(&image);
    let mut guard = super::frame_guard(&image);
    let (mut elements, truncated, mut semantic_error) = if options.include_elements {
        match collect(&post_capture, image_width, image_height, options) {
            Ok((elements, truncated)) => (elements, truncated, None),
            Err(error) => (Vec::new(), false, Some(error.to_string())),
        }
    } else {
        (Vec::new(), false, None)
    };
    let mut final_snapshot = current_window_for_access(&post_capture, true)?.1;
    capture::ensure_visible(&final_snapshot)?;
    if !same_capture_surface(&post_capture, &final_snapshot) {
        return Err(invalid(
            "Target identity, title, or geometry changed while collecting UI semantics. Capture again.",
        ));
    }
    if options.include_elements && semantic_error.is_none() {
        let (verification_window, verification_snapshot) =
            current_window_for_access(&final_snapshot, true)?;
        if !same_capture_surface(&final_snapshot, &verification_snapshot) {
            return Err(invalid(
                "Target changed before semantic observation verification. Capture again.",
            ));
        }
        let verification_start = Instant::now();
        let verification_ms = observation_time_ms();
        let frame = capture_rgba(verification_window, &verification_snapshot)?;
        let native_dimensions = frame.native_dimensions;
        let verification = model_pixels(frame.image);
        let consistent = verification.dimensions() == image.dimensions()
            && screenshot_signatures_match(&signature, &super::frame_signature(&verification));
        if !consistent {
            // The first paint can settle while UIA walks a newly opened
            // window. Discard every old mapping and bracket one new walk
            // with fresh pixels. Never replay input or follow a new target.
            if retry_unstable
                && post_capture.input_epoch
                    == super::super::computer_input::window_epoch(post_capture.id)
                && modal_owner_matches(
                    modal_owner.as_deref(),
                    observed_modal_owner(&verification_snapshot).as_deref(),
                )
            {
                let fresh = if options.detail_region.is_some() {
                    capture_model_pixels(&post_capture, options.detail_region)?
                } else {
                    let mut snapshot = current_window_for_access(&post_capture, true)?.1;
                    snapshot.modal_owner.clone_from(&modal_owner);
                    WindowPixels {
                        started_at: verification_start,
                        captured_at_ms: verification_ms,
                        detail: None,
                        snapshot,
                        image: verification,
                        native_dimensions,
                        backend: frame.backend,
                    }
                };
                if same_capture_surface(&post_capture, &fresh.snapshot)
                    && post_capture.input_epoch == fresh.snapshot.input_epoch
                    && modal_owner_matches(
                        modal_owner.as_deref(),
                        fresh.snapshot.modal_owner.as_deref(),
                    )
                {
                    return capture_elements_for_pixels(fresh, options, false, collect_elements);
                }
            }
            elements.clear();
            semantic_error = Some("Window pixels changed while collecting UI semantics. Element mappings were withheld; observe again for current controls.".into());
        }
    }
    if !modal_owner_matches(
        modal_owner.as_deref(),
        observed_modal_owner(&final_snapshot).as_deref(),
    ) {
        return Err(invalid(
            "The modal owner relationship changed during capture. Observe again.",
        ));
    }
    if post_capture.input_epoch != super::super::computer_input::window_epoch(post_capture.id) {
        elements.clear();
        semantic_error = Some("The target changed during capture. Pixels remain read-only evidence; capture again before input. Element mappings were withheld.".into());
    }
    final_snapshot.input_epoch = post_capture.input_epoch;
    final_snapshot.modal_owner = modal_owner;
    let png = encode_png(&image)?;
    guard.frame_hashes = Some((blake3::hash(image.as_raw()), blake3::hash(&png)));
    let annotated_png = if options.mode == CaptureMode::SetOfMarks {
        Some(annotate_pixels(image, &elements)?)
    } else {
        None
    };
    Ok(CapturedWindow {
        screen: None,
        detail,
        menu_images: Vec::new(),
        started_at,
        snapshot: final_snapshot,
        png,
        signature,
        guard,
        capture_backend,
        image_width,
        image_height,
        native_image_width,
        native_image_height,
        elements,
        semantic_enabled: options.include_elements,
        semantic_truncated: truncated && semantic_error.is_none(),
        semantic_error,
        annotated_png,
        observation_captured_at_ms,
    })
}

struct LiveElement {
    automation: IUIAutomation,
    element: IUIAutomationElement,
    snapshot: UiElementSnapshot,
    _apartment: ComApartment,
}

struct ResolvedPointerTarget {
    point: (i32, i32),
    live: Option<LiveElement>,
}

fn show_element_feedback(
    status: &mut StatusGuard,
    window: &WindowSnapshot,
    element: Option<&UiElementSnapshot>,
    glyph: PointerGlyph,
) {
    // Never move the physical cursor for semantic or keyboard input. Only
    // decorate a visible point that still belongs to the intended window.
    let point = element.and_then(|element| {
        let bounds = &element.screen_bounds;
        (bounds.width > 0 && bounds.height > 0).then(|| {
            (
                bounds.x.saturating_add((bounds.width / 2) as i32),
                bounds.y.saturating_add((bounds.height / 2) as i32),
            )
        })
    });
    if let Some(location) = point.or_else(|| cursor_position().ok()) {
        if unsafe { GetAncestor(window_at(location), GA_ROOT) } == hwnd(window.id) {
            status.show_target(location, point.is_some(), glyph);
        }
    }
}

fn semantic_identity_matches(expected: &UiElementSnapshot, current: &UiElementSnapshot) -> bool {
    if expected.role != current.role
        || expected.name != current.name
        || expected.password != current.password
        || expected.state.read_only != current.state.read_only
        || expected.state.toggle_state != current.state.toggle_state
        || expected.state.selected != current.state.selected
        || expected.state.expand_collapse_state != current.state.expand_collapse_state
    {
        return false;
    }
    if !expected.automation_id.is_empty() && expected.automation_id != current.automation_id {
        return false;
    }
    let tolerance = 8_i32;
    expected.screen_bounds.x.abs_diff(current.screen_bounds.x) <= tolerance as u32
        && expected.screen_bounds.y.abs_diff(current.screen_bounds.y) <= tolerance as u32
        && expected
            .screen_bounds
            .width
            .abs_diff(current.screen_bounds.width)
            <= tolerance as u32
        && expected
            .screen_bounds
            .height
            .abs_diff(current.screen_bounds.height)
            <= tolerance as u32
}

fn resolve_live_element(
    window: &WindowSnapshot,
    observed: &ObservedWindow,
    expected: &UiElementSnapshot,
) -> Result<LiveElement, CoreError> {
    let (image_width, image_height) = observed
        .image_width
        .zip(observed.image_height)
        .ok_or_else(|| invalid("Semantic actions require a captured-window observation."))?;
    resolve_element_on_surface(window, expected, image_width, image_height)
}

fn resolve_element_on_surface(
    window: &WindowSnapshot,
    expected: &UiElementSnapshot,
    image_width: u32,
    image_height: u32,
) -> Result<LiveElement, CoreError> {
    let apartment = ComApartment::initialize()?;
    let automation = create_automation()?;
    let request = semantic_cache_request(&automation)?;
    let root = unsafe { automation.ElementFromHandle(hwnd(window.id)) }
        .map_err(|error| platform_error("open target window UI Automation root", error))?;
    let mut matched = None;
    let complete = visit_controls(&automation, &root, &request, 2_000, |element| {
        let Some(current) = cached_element_snapshot(element, window, image_width, image_height)
        else {
            return Ok(());
        };
        if semantic_identity_matches(expected, &current) {
            if !current.enabled {
                return Err(invalid(format!(
                    "Element {} is disabled; refusing semantic action.",
                    expected.id
                )));
            }
            if matched.is_some() {
                return Err(invalid(format!(
                    "Element {} is ambiguous because multiple live UI Automation controls match its observed identity. Capture again or use an explicit approved coordinate fallback.",
                    expected.id
                )));
            }
            matched = Some((element.clone(), current));
        }
        Ok(())
    })?;
    if !complete {
        return Err(invalid("Cannot establish a unique semantic target in the incomplete accessibility tree. Inspect fresh pixels and use a verified coordinate if appropriate."));
    }
    let Some((element, mut snapshot)) = matched else {
        return Err(invalid(format!(
            "Element {} changed or disappeared since observation. Capture the window again.",
            expected.id
        )));
    };
    if let Some(value) = expected.state.value.as_ref() {
        let request = value_cache_request(&automation)?;
        retain_element_value(&element, &mut snapshot, &request, &mut 1_024);
        if snapshot.password
            || snapshot
                .state
                .value
                .as_ref()
                .map(|current| &current.fingerprint)
                != Some(&value.fingerprint)
        {
            return Err(invalid(format!(
                "Element {} value changed or became unreadable since observation. Capture again before input.",
                expected.id,
            )));
        }
    }
    Ok(LiveElement {
        automation,
        element,
        snapshot,
        _apartment: apartment,
    })
}

fn live_element_point(
    live: &LiveElement,
    window: &WindowSnapshot,
) -> Result<(i32, i32), CoreError> {
    let mut clickable = windows::Win32::Foundation::POINT::default();
    use windows::Win32::UI::Accessibility::UIA_E_NOCLICKABLEPOINT;
    let advertised = match unsafe { live.element.GetClickablePoint(&mut clickable) } {
        Ok(available) => available.as_bool(),
        Err(error) if error.code().0 as u32 == UIA_E_NOCLICKABLEPOINT => false,
        Err(error) => {
            return Err(platform_error(
                "resolve exact UI Automation click point",
                error,
            ))
        }
    };
    // Some providers omit a clickable point for visible controls. Accept the
    // clipped midpoint only if the live UIA hit test below identifies the target.
    let point = if advertised {
        (clickable.x, clickable.y)
    } else {
        let bounds = &live.snapshot.screen_bounds;
        (
            bounds.x.saturating_add((bounds.width / 2) as i32),
            bounds.y.saturating_add((bounds.height / 2) as i32),
        )
    };
    let right = i64::from(window.x) + i64::from(window.width);
    let bottom = i64::from(window.y) + i64::from(window.height);
    if i64::from(point.0) < i64::from(window.x)
        || i64::from(point.1) < i64::from(window.y)
        || i64::from(point.0) >= right
        || i64::from(point.1) >= bottom
    {
        return Err(invalid(
            "The live UI Automation click point is outside the approved target window. Capture again.",
        ));
    }
    // UIA hit-tests the visible desktop. Move only our registered Stop
    // surface before this first hit test, just as the HWND check does for
    // coordinate input. Both proofs of ownership are still required.
    super::super::computer_pointer_feedback::avoid_status_at(point);
    ensure_point_matches_live_element(live, point)?;
    Ok(point)
}

fn ensure_point_matches_live_element(
    live: &LiveElement,
    point: (i32, i32),
) -> Result<(), CoreError> {
    let hit = unsafe {
        live.automation
            .ElementFromPoint(windows::Win32::Foundation::POINT {
                x: point.0,
                y: point.1,
            })
    }
    .map_err(|error| platform_error("hit-test UI Automation target", error))?;
    let walker = unsafe { live.automation.ControlViewWalker() }
        .map_err(|error| platform_error("create UI Automation target walker", error))?;
    let mut candidate = Some(hit);
    for _ in 0..64 {
        let Some(element) = candidate else {
            break;
        };
        let matches = unsafe { live.automation.CompareElements(&element, &live.element) }
            .map_err(|error| platform_error("compare UI Automation hit target", error))?;
        if matches.as_bool() {
            return Ok(());
        }
        candidate = unsafe { walker.GetParentElement(&element) }.ok();
    }
    Err(invalid(format!(
        "The verified click point no longer belongs to element {} or one of its descendants; capture again.",
        live.snapshot.id
    )))
}

fn invoke_element(
    element: &IUIAutomationElement,
    window: &WindowSnapshot,
    commit_tracker: &ControlCommitTracker,
    verify: impl FnOnce() -> Result<(), CoreError>,
) -> Result<&'static str, ControlFailure> {
    let commit = || {
        commit_tracker.progress(crate::observed_interaction::InteractionPhase::Committing);
        commit_tracker.result_as(PreCommitFailureKind::ObservationStale, verify())?;
        commit_tracker.result(commit_tracker.mark())
    };
    // Checkboxes may advertise Invoke as well as Toggle. The semantic
    // toggle avoids the native Invoke proxy's activating click path.
    if let Ok(pattern) =
        unsafe { element.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) }
    {
        let before = before_control_commit(
            unsafe { pattern.CurrentToggleState() }
                .map_err(|error| platform_error("read UI Automation toggle state", error)),
        )?;
        let route = if let Some(button) = native_child_handle(element, window, "button") {
            native_checkbox_toggle(button, window, before.0, commit_tracker, commit)?;
            "native_checkbox_notification"
        } else {
            commit()?;
            commit_tracker.delivered(
                unsafe { pattern.Toggle() }
                    .map_err(|error| platform_error("toggle UI Automation element", error)),
            )?;
            "toggle_pattern"
        };
        // Some providers enqueue Toggle and return before their UI thread
        // applies it. Read back the semantic state; never repeat the input.
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            let state = commit_tracker.result(
                unsafe { pattern.CurrentToggleState() }
                    .map_err(|error| platform_error("verify UI Automation toggle state", error)),
            )?;
            if state != before {
                break;
            }
            if Instant::now() >= deadline {
                return Err(commit_tracker.failure(invalid("The checkbox did not report a changed state after Toggle. Capture again before retrying; the action may still be pending.")));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        return Ok(route);
    }
    if let Ok(pattern) =
        unsafe { element.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) }
    {
        commit()?;
        commit_tracker.delivered(
            unsafe { pattern.Invoke() }
                .map_err(|error| platform_error("invoke UI Automation element", error)),
        )?;
        return Ok("invoke_pattern");
    }
    if let Ok(pattern) = unsafe {
        element.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
    } {
        commit()?;
        commit_tracker.delivered(
            unsafe { pattern.Select() }
                .map_err(|error| platform_error("select UI Automation element", error)),
        )?;
        return Ok("selection_item_pattern");
    }
    if let Ok(pattern) = unsafe {
        element
            .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
    } {
        let state = before_control_commit(
            unsafe { pattern.CurrentExpandCollapseState() }
                .map_err(|error| platform_error("read expand/collapse state", error)),
        )?;
        if state == ExpandCollapseState_Expanded {
            commit()?;
            commit_tracker.delivered(
                unsafe { pattern.Collapse() }
                    .map_err(|error| platform_error("collapse UI Automation element", error)),
            )?;
            return Ok("collapse_pattern");
        }
        if state == ExpandCollapseState_Collapsed || state == ExpandCollapseState_PartiallyExpanded
        {
            commit()?;
            commit_tracker.delivered(
                unsafe { pattern.Expand() }
                    .map_err(|error| platform_error("expand UI Automation element", error)),
            )?;
            return Ok("expand_pattern");
        }
    }
    Err(ControlFailure::pre_commit(invalid(
        "Target does not expose an invokable UI Automation pattern. Capture again and use click as an approved fallback.",
    )))
}

fn supports_semantic_invoke(element: &IUIAutomationElement) -> bool {
    unsafe {
        element
            .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
            .is_ok()
            || element
                .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                    UIA_SelectionItemPatternId,
                )
                .is_ok()
            || element
                .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
                .is_ok()
            || element
                .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                    UIA_ExpandCollapsePatternId,
                )
                .is_ok()
    }
}

fn native_child_handle(
    element: &IUIAutomationElement,
    window: &WindowSnapshot,
    expected_class: &str,
) -> Option<HWND> {
    unsafe { element.CurrentNativeWindowHandle() }
        .ok()
        .filter(|handle| !handle.0.is_null())
        .filter(|handle| {
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(*handle, Some(&mut pid)) };
            pid == window.pid
                && unsafe {
                    windows::Win32::UI::WindowsAndMessaging::IsChild(hwnd(window.id), *handle)
                }
                .as_bool()
        })
        .filter(|handle| {
            let mut class = [0_u16; 128];
            let length = unsafe { GetClassNameW(*handle, &mut class) };
            String::from_utf16_lossy(&class[..length.max(0) as usize])
                .eq_ignore_ascii_case(expected_class)
        })
}

fn set_element_value(
    element: &IUIAutomationElement,
    live: &UiElementSnapshot,
    window: &WindowSnapshot,
    value: &str,
    commit_tracker: &ControlCommitTracker,
) -> Result<&'static str, ControlFailure> {
    let current_is_password =
        before_control_commit(unsafe { element.CurrentIsPassword() }.map_err(|error| {
            platform_error(
                "verify UI Automation password state before setting value",
                error,
            )
        }))?;
    if live.password || current_is_password.as_bool() {
        return Err(ControlFailure::pre_commit_as(
            PreCommitFailureKind::Refused,
            invalid(
            "Refusing set_value on a password element. Secrets must never enter computer-use tool arguments.",
            ),
        ));
    }
    let pattern = before_control_commit(unsafe {
        element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
    }
    .map_err(|_| {
        invalid(
            "Target does not expose the UI Automation Value pattern. Use an approved foreground input only if the user explicitly requested it.",
        )
    }))?;
    let read_only = before_control_commit(
        unsafe { pattern.CurrentIsReadOnly() }
            .map_err(|error| platform_error("read UI Automation value state", error)),
    )?;
    if read_only.as_bool() {
        return Err(ControlFailure::pre_commit_as(
            PreCommitFailureKind::Refused,
            invalid("Target UI Automation value is read-only."),
        ));
    }
    // The Windows EDIT accessibility proxy may focus its HWND in SetValue.
    // For an identity-checked native EDIT child, WM_SETTEXT performs the
    // same value replacement without activating the desktop window.
    let native_edit = native_child_handle(element, window, "edit");
    commit_tracker.result(commit_tracker.mark())?;
    let route = if let Some(handle) = native_edit {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            SendMessageTimeoutW, SMTO_ABORTIFHUNG, SMTO_BLOCK, WM_SETTEXT,
        };
        let text: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let mut retained = 0_usize;
        let delivered = unsafe {
            SendMessageTimeoutW(
                handle,
                WM_SETTEXT,
                WPARAM(0),
                LPARAM(text.as_ptr() as isize),
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                1_000,
                Some(&mut retained),
            )
        };
        if delivered.0 != 0 {
            commit_tracker.interaction.confirm_input_sent();
        }
        commit_tracker.result(if delivered.0 != 0 && retained != 0 {
            Ok(())
        } else {
            Err(invalid(
                "Native edit did not acknowledge the value replacement. Observe before retrying.",
            ))
        })?;
        "native_edit_value"
    } else {
        commit_tracker.delivered(
            unsafe { pattern.SetValue(&BSTR::from(value)) }
                .map_err(|error| platform_error("set UI Automation value", error)),
        )?;
        "value_pattern"
    };
    let actual = commit_tracker.result(
        unsafe { pattern.CurrentValue() }
            .map_err(|error| platform_error("verify UI Automation value", error)),
    )?;
    commit_tracker.result(if actual == value { Ok(()) } else {
        Err(invalid("The application did not retain the requested value exactly. Input was delivered; inspect the window before retrying."))
    })?;
    Ok(route)
}

fn native_checkbox_message(
    target: HWND,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> Result<usize, CoreError> {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    };
    let mut result = 0;
    let delivered = unsafe {
        SendMessageTimeoutW(
            target,
            message,
            WPARAM(wparam),
            LPARAM(lparam),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            1_000,
            Some(&mut result),
        )
    };
    if delivered.0 == 0 {
        return Err(invalid(
            "Native checkbox message was not acknowledged. Observe before retrying.",
        ));
    }
    Ok(result)
}

fn native_checkbox_toggle(
    button: HWND,
    window: &WindowSnapshot,
    observed_state: i32,
    commit_tracker: &ControlCommitTracker,
    commit: impl FnOnce() -> Result<(), ControlFailure>,
) -> Result<(), ControlFailure> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetDlgCtrlID, GetParent, GetWindowLongW, IsChild, BM_GETCHECK, BM_SETCHECK, BN_CLICKED,
        BS_3STATE, BS_AUTO3STATE, BS_AUTOCHECKBOX, BS_CHECKBOX, BS_TYPEMASK, GWL_STYLE, WM_COMMAND,
    };
    let style = unsafe { GetWindowLongW(button, GWL_STYLE) } & BS_TYPEMASK;
    let automatic = style == BS_AUTOCHECKBOX || style == BS_AUTO3STATE;
    let three_state = style == BS_3STATE || style == BS_AUTO3STATE;
    if !automatic && style != BS_CHECKBOX && style != BS_3STATE {
        return Err(ControlFailure::pre_commit_as(
            PreCommitFailureKind::Refused,
            invalid("Native BUTTON has no supported checkbox style; no input was sent."),
        ));
    }
    let parent = before_control_commit(
        unsafe { GetParent(button) }
            .map_err(|error| platform_error("resolve native checkbox parent", error)),
    )?;
    let mut parent_pid = 0;
    unsafe { GetWindowThreadProcessId(parent, Some(&mut parent_pid)) };
    let control_id = unsafe { GetDlgCtrlID(button) };
    if parent_pid != window.pid
        || (parent != hwnd(window.id) && !unsafe { IsChild(hwnd(window.id), parent) }.as_bool())
        || !(0..=u16::MAX as i32).contains(&control_id)
        || !unsafe { IsWindowEnabled(button) }.as_bool()
        || !unsafe { IsWindowEnabled(parent) }.as_bool()
    {
        return Err(ControlFailure::pre_commit_as(
            PreCommitFailureKind::ObservationStale,
            invalid("Native checkbox parent, identifier, or enabled state changed. Capture again."),
        ));
    }
    let state = before_control_commit(native_checkbox_message(button, BM_GETCHECK, 0, 0))?;
    if state > if three_state { 2 } else { 1 } || state as i32 != observed_state {
        return Err(ControlFailure::pre_commit_as(
            PreCommitFailureKind::ObservationStale,
            invalid("Native checkbox state no longer matches the observed Toggle state."),
        ));
    }
    // BM_CLICK sends mouse-down/up, which can activate a background HWND.
    // For exact standard checkbox styles, reproduce the documented state
    // transition and the application's actual BN_CLICKED notification.
    // Manual checkbox styles leave the transition to that app handler.
    commit()?;
    if automatic {
        let next = (state + 1) % if three_state { 3 } else { 2 };
        commit_tracker.delivered(native_checkbox_message(button, BM_SETCHECK, next, 0))?;
        let retained = commit_tracker.result(native_checkbox_message(button, BM_GETCHECK, 0, 0))?;
        if retained != next {
            return Err(commit_tracker.failure(invalid(
                "Native checkbox did not retain its state transition. Observe before retrying.",
            )));
        }
    }
    // The exact parent receives control ID + HWND, just as for a real
    // checkbox click. A state-only BM_SETCHECK is never a successful action.
    commit_tracker.delivered(native_checkbox_message(
        parent,
        WM_COMMAND,
        control_id as usize | ((BN_CLICKED as usize) << 16),
        button.0 as isize,
    ))?;
    Ok(())
}

// A new renderer/editor may post its UIA focus event after the click. Retry
// discovery only, never the input. A native focused child is a second way
// to find the editor, not permission to type with unknown password state.
fn focused_editor(
    automation: &IUIAutomation,
    window: &WindowSnapshot,
    fast_text: bool,
) -> Result<IUIAutomationElement, CoreError> {
    use windows::Win32::UI::WindowsAndMessaging::{GetGUIThreadInfo, GUITHREADINFO};
    let start = Instant::now();
    let mut focused = unsafe { automation.GetFocusedElement() };
    if fast_text {
        for delay in [25, 50, 80] {
            if focused.is_ok() || start.elapsed() >= Duration::from_millis(200) {
                break;
            }
            thread::sleep(Duration::from_millis(delay));
            ensure_target_foreground(window)?;
            focused = unsafe { automation.GetFocusedElement() };
        }
        if focused.is_err() {
            ensure_target_foreground(window)?;
            let mut gui = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            if unsafe { GetGUIThreadInfo(0, &mut gui) }.is_ok()
                && gui.hwndActive == hwnd(window.id)
                && !gui.hwndFocus.0.is_null()
                && gui.hwndFocus != gui.hwndActive
                && unsafe { GetAncestor(gui.hwndFocus, GA_ROOT) } == gui.hwndActive
            {
                if let Ok(child) = unsafe { automation.ElementFromHandle(gui.hwndFocus) } {
                    let role = unsafe { child.CurrentControlType() }.ok();
                    if (role == Some(UIA_EditControlTypeId)
                        || role == Some(UIA_DocumentControlTypeId))
                        && unsafe { child.CurrentHasKeyboardFocus() }.is_ok_and(|v| v.as_bool())
                    {
                        return Ok(child);
                    }
                }
            }
        }
    }
    focused.map_err(|error| {
        invalid(format!(
            "Cannot verify the focused UI Automation element: {error}"
        ))
    })
}

fn ensure_safe_keyboard_focus(
    window: &WindowSnapshot,
    key_tip: bool,
    fast_text: bool,
) -> Result<(), CoreError> {
    let _apartment = ComApartment::initialize().map_err(|error| {
        invalid(format!(
            "Cannot verify the focused element's password state: {error}"
        ))
    })?;
    let automation = create_automation().map_err(|error| {
        invalid(format!(
            "Cannot verify the focused element's password state: {error}"
        ))
    })?;
    let focused = focused_editor(&automation, window, fast_text)?;
    let pid = unsafe { focused.CurrentProcessId() }
        .map_err(|error| invalid(format!("Cannot verify focused element owner: {error}")))?;
    if pid < 0 || pid as u32 != window.pid {
        let bounds = unsafe { focused.CurrentBoundingRectangle() }.map_err(|error| {
            invalid(format!(
                "Cannot prove that the cross-process focused element belongs to the approved window: {error}"
            ))
        })?;
        let point = (
            bounds.left.saturating_add((bounds.right - bounds.left) / 2),
            bounds.top.saturating_add((bounds.bottom - bounds.top) / 2),
        );
        ensure_point_targets_window(point, window).map_err(|_| {
            invalid(
                "UI Automation reports that keyboard focus left the approved target window; no text was sent.",
            )
        })?;
    }
    if key_tip {
        let role = unsafe { focused.CurrentControlType() }
            .map_err(|e| platform_error("verify shortcut focus", e))?;
        if role == UIA_EditControlTypeId || role == UIA_DocumentControlTypeId {
            return Err(invalid("KeyTip input stopped because keyboard focus is in an editable document or field. Observe again."));
        }
    }
    let password = unsafe { focused.CurrentIsPassword() }.map_err(|error| {
        invalid(format!(
            "Cannot verify the focused element's password state: {error}"
        ))
    })?;
    if password.as_bool() {
        return Err(invalid(
            "The focused UI Automation element is a password field. Secrets must never enter computer-use tool arguments.",
        ));
    }
    Ok(())
}

fn hwnd(window_id: u64) -> HWND {
    HWND(window_id as usize as *mut c_void)
}

fn focus_window(
    window: &WindowSnapshot,
    commit_tracker: &ControlCommitTracker,
    requested_focus: bool,
) -> Result<(), CoreError> {
    let before_focus = || {
        if requested_focus {
            commit_tracker.mark()
        } else {
            commit_tracker.check_input_target()
        }
    };
    let confirm_focus = || {
        if requested_focus {
            commit_tracker.interaction.confirm_input_sent();
        }
    };
    let handle = hwnd(window.id);
    unsafe {
        if !IsWindow(Some(handle)).as_bool() {
            return Err(invalid(format!("Window {} is no longer valid.", window.id)));
        }
        if IsIconic(handle).as_bool() {
            before_focus()?;
            let _ = ShowWindow(handle, SW_RESTORE);
            thread::sleep(INPUT_SETTLE);
            if !IsIconic(handle).as_bool() {
                confirm_focus();
            } else {
                return Err(invalid(
                    "Window restoration was not confirmed; observe before retrying.",
                ));
            }
        }
        if GetForegroundWindow() != handle {
            before_focus()?;
            if !SetForegroundWindow(handle).as_bool() {
                return Err(invalid(format!(
                    "Windows refused to focus window {}. Bring it to the foreground and retry.",
                    window.id
                )));
            }
            confirm_focus();
            thread::sleep(INPUT_SETTLE);
        }
    }
    if unsafe { GetForegroundWindow() } != handle {
        return Err(invalid(format!(
            "Window {} did not become foreground; no input was sent.",
            window.id
        )));
    }
    let (_, verified) = current_window(window)?;
    if verified.pid != window.pid || unsafe { GetForegroundWindow() } != handle {
        return Err(invalid(
            "Target identity or foreground focus changed before input; no input was sent.",
        ));
    }
    Ok(())
}

// A composed desktop point is already visible. Let the physical gesture
// determine activation naturally. Never raise a window just to move, click,
// scroll or show a guide. Window-scoped tools keep their original focus rules.
fn prepare_input(window: &WindowSnapshot, tracker: &ControlCommitTracker) -> Result<(), CoreError> {
    if capture::desktop_mapping().is_some() {
        tracker.check_input_target()?;
        return capture::ensure_visible(window);
    }
    focus_window(window, tracker, false)
}

fn ensure_pointer_receiver(window: &WindowSnapshot, point: (i32, i32)) -> Result<(), CoreError> {
    if capture::desktop_mapping().is_none() {
        return ensure_target_foreground(window);
    }
    let (_, verified) = current_window(window)?;
    if !same_capture_surface(window, &verified) {
        return Err(invalid("The visible desktop changed before pointer input."));
    }
    ensure_point_targets_window(point, &verified)
}

fn ensure_scroll_receiver(window: &WindowSnapshot, point: (i32, i32)) -> Result<(), CoreError> {
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, MOUSEWHEEL_ROUTING_MOUSE_POS, SPI_GETMOUSEWHEELROUTING,
    };
    ensure_pointer_receiver(window, point)?;
    if capture::desktop_mapping().is_some() && unsafe { GetForegroundWindow() } != hwnd(window.id) {
        // Some Windows configurations send the wheel to the focused app
        // instead of the item under the pointer. Do not scroll the wrong app.
        let mut routing = 0u32;
        unsafe {
            SystemParametersInfoW(
                SPI_GETMOUSEWHEELROUTING,
                0,
                Some(std::ptr::addr_of_mut!(routing).cast()),
                Default::default(),
            )
        }
        .map_err(|e| platform_error("check wheel routing", e))?;
        if routing != MOUSEWHEEL_ROUTING_MOUSE_POS {
            return Err(invalid(
                "Windows is not configured to scroll under the pointer.",
            ));
        }
    }
    Ok(())
}

fn ensure_target_foreground(window: &WindowSnapshot) -> Result<(), CoreError> {
    let (_, verified) = current_window(window)?;
    if verified.pid != window.pid || unsafe { GetForegroundWindow() } != hwnd(window.id) {
        return Err(invalid(
            "Foreground focus changed before input; refusing to send input to an uncertain target.",
        ));
    }
    Ok(())
}

fn observed_keyboard_focus(observed: &ObservedWindow) -> Option<&UiElementSnapshot> {
    let mut focused = observed.elements.iter().filter(|element| {
        element.focused
            && element.enabled
            && !element.password
            && element.menu_image.is_none()
            && element.role != "window"
            && element.role != "pane"
    });
    let target = focused.next()?;
    focused.next().is_none().then_some(target)
}

fn ensure_observation_fresh_after_focus(
    observed: &ObservedWindow,
    window: &WindowSnapshot,
) -> Result<(), CoreError> {
    if let Some(expected) = observed_keyboard_focus(observed) {
        let (_, current) = current_window(window)?;
        if !same_capture_surface(&current, &observed.snapshot) {
            return Err(invalid(
                "The approved keyboard window moved or changed identity.",
            ));
        }
        let live = resolve_live_element(&current, observed, expected)?;
        let focused = unsafe { live.automation.GetFocusedElement() }
            .map_err(|e| platform_error("read keyboard focus", e))?;
        if !unsafe { live.automation.CompareElements(&focused, &live.element) }
            .map_err(|e| platform_error("compare keyboard target", e))?
            .as_bool()
        {
            return Err(invalid(
                "Keyboard focus moved away from the observed control. Observe the window again.",
            ));
        }
        return ensure_target_foreground(&current);
    }
    let expected_signature = observed
        .screenshot_signature
        .as_deref()
        .ok_or_else(|| invalid("Foreground input requires a captured-window observation."))?;
    let WindowPixels {
        snapshot, image, ..
    } = capture_model_pixels(window, None)?;
    if !same_capture_surface(&snapshot, &observed.snapshot) {
        return Err(invalid(
            "Target geometry or title changed while acquiring focus. Re-observe before input.",
        ));
    }
    let current_signature = super::frame_signature(&image);
    if !screenshot_signatures_match(expected_signature, &current_signature) {
        return Err(invalid(
            "Target content changed while acquiring focus. No input was sent; re-observe the window.",
        ));
    }
    ensure_target_foreground(window)
}

/// Compare both ends of a drag against a single fresh surface. Checking
/// each endpoint with a separate read could combine two different paints.
pub(super) fn ensure_target_patches_fresh(
    observed: &ObservedWindow,
    window: &WindowSnapshot,
    points: impl IntoIterator<Item = (i32, i32)>,
) -> Result<(), CoreError> {
    check_target_patches(observed, window, points, None)
}

/// A desktop action has already checked the current surface immediately
/// before movement. Only this first comparison may consume that sample.
/// The final comparison before committing input always captures again.
fn check_target_patches(
    observed: &ObservedWindow,
    window: &WindowSnapshot,
    points: impl IntoIterator<Item = (i32, i32)>,
    preflight: Option<&WindowPixels>,
) -> Result<(), CoreError> {
    let mut points = points.into_iter().peekable();
    if points.peek().is_none() {
        return Ok(());
    }
    let expected = observed.screenshot_guard.as_ref().ok_or_else(|| {
        invalid("Target-local freshness data is unavailable. Capture the window again.")
    })?;
    let sampled_now;
    let pixels = match preflight {
        Some(pixels) => pixels,
        None => {
            sampled_now = capture_model_pixels(window, None)?;
            &sampled_now
        }
    };
    if !same_capture_surface(&pixels.snapshot, &observed.snapshot) {
        return Err(invalid(
            "The approved target window moved or changed identity. Observe it again.",
        ));
    }
    let sampled = matching_png_hash(&pixels.image, observed)
        .is_none()
        .then(|| super::frame_guard(&pixels.image));
    let current = sampled.as_ref().unwrap_or(expected);
    let normalize = |point: i32, origin: i32, span: u32| {
        (f64::from(point) - f64::from(origin)) / f64::from(span.saturating_sub(1).max(1))
    };
    if !points.all(|(x, y)| {
        screenshot_guard_patch_matches(
            expected,
            current,
            normalize(x, window.x, window.width),
            normalize(y, window.y, window.height),
            !observed.snapshot.focused && pixels.snapshot.focused,
        )
    }) {
        return Err(invalid(
            "The approved target region changed since observation. Capture the window again before further input.",
        ));
    }
    Ok(())
}

fn record_input_dispatch(
    tracker: &ControlCommitTracker,
    inputs: &[INPUT],
    dispatch: impl FnOnce() -> u32,
) -> u32 {
    let start = Instant::now();
    let sent = dispatch();
    let ack = Instant::now();
    let mut state = tracker.pointer.lock().unwrap_or_else(|e| e.into_inner());
    let delivered = if let Some(pointer) = state.as_mut() {
        pointer.record(inputs, sent, start, ack);
        pointer.delivered()
    } else {
        sent > 0
    };
    if delivered {
        tracker.interaction.confirm_input_sent();
    }
    sent
}

#[cfg(test)]
mod dispatch_tests {
    use super::*;
    use crate::observed_interaction::{InputDelivery, ObservedEvidence};

    #[test]
    fn partial_input_batches_release_only_nexas_accepted_presses() {
        let pairs = [VK_CONTROL, VK_SHIFT, VK_MENU]
            .map(|key| (virtual_key_input(key, false), virtual_key_input(key, true)));
        for (accepted, expected) in [
            (0, vec![]),
            (1, vec![]),
            (2, vec![VK_CONTROL]),
            (3, vec![VK_SHIFT, VK_CONTROL]),
            (4, vec![VK_MENU, VK_SHIFT, VK_CONTROL]),
            (5, vec![VK_SHIFT, VK_CONTROL]),
            (6, vec![VK_CONTROL]),
        ] {
            let mut first = true;
            let mut released = Vec::new();
            let result = dispatch_balanced_inputs(Some(INPUT::default()), &pairs, |batch| {
                if first {
                    first = false;
                    return accepted;
                }
                for input in batch {
                    let key = unsafe { input.Anonymous.ki };
                    assert!(key.dwFlags.contains(KEYEVENTF_KEYUP));
                    released.push(key.wVk);
                }
                batch.len()
            });
            assert!(result.is_err());
            assert_eq!(released, expected);
        }
    }

    #[test]
    fn computer_partial_dispatch_survives_later_failure_and_zero_acceptance() {
        let tracker = ControlCommitTracker::default();
        tracker.mark().unwrap();
        let keys = [virtual_key_input(VK_RETURN, false)];
        assert_eq!(record_input_dispatch(&tracker, &keys, || 0), 0);
        assert_eq!(
            tracker.interaction.failure().delivery,
            InputDelivery::MayHaveOccurred
        );
        assert_eq!(record_input_dispatch(&tracker, &keys, || 1), 1);
        assert_eq!(record_input_dispatch(&tracker, &keys, || 0), 0);
        let failure = tracker.failure(invalid("remaining input or readback failed"));
        let receipt = failure.interaction(&tracker.interaction);
        assert_eq!(receipt.delivery, InputDelivery::InputSent);
        assert_eq!(receipt.evidence, ObservedEvidence::Unavailable);
    }
}

fn send_input_tracked(inputs: &[INPUT], tracker: &ControlCommitTracker) -> u32 {
    record_input_dispatch(tracker, inputs, || unsafe {
        SendInput(inputs, std::mem::size_of::<INPUT>() as i32)
    })
}

fn move_cursor_frame(
    point: (i32, i32),
    context: &str,
    tracker: &ControlCommitTracker,
) -> Result<(), CoreError> {
    let input = absolute_pointer_input(point)?;
    // The preceding hit test or Stop-window adjustment may have yielded.
    tracker.check_input_target()?;
    if send_input_tracked(&[input], tracker) != 1 {
        return Err(invalid(format!(
            "Windows refused pointer motion during {context}"
        )));
    }
    let actual = cursor_position()?;
    if actual.0.abs_diff(point.0) > 1 || actual.1.abs_diff(point.1) > 1 {
        return Err(invalid(format!(
            "Windows moved the cursor to ({}, {}) instead of ({}, {}); refusing uncertain multi-display input.",
            actual.0, actual.1, point.0, point.1
        )));
    }
    Ok(())
}

/// Move the shared system cursor, checking for user takeover between frames.
fn approach_pointer(
    point: (i32, i32),
    window: &WindowSnapshot,
    tracker: &ControlCommitTracker,
    context: &str,
    stop_before: Option<HWND>,
) -> Result<pointer::Arrival, CoreError> {
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONULL};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    tracker.progress(crate::observed_interaction::InteractionPhase::Moving);
    let foreground = unsafe { GetForegroundWindow() };
    let epoch = crate::tools::computer_input::physical_epoch();
    let from = cursor_position()?;
    let scale = f64::from(unsafe { GetDpiForWindow(hwnd(window.id)) }.max(96)) / 96.0;
    let reduced = super::super::computer_pointer_feedback::reduced_motion();
    // A single HWND can draw an entire chat list. Do not pre-hover a
    // different row before a click. Keep the final move and button pair
    // in one checked batch. Native text editors may still use an approach
    // within the same editor. Explicit move/hover gestures are unchanged.
    let approach = if !reduced && tracker.mode.is_fast() {
        stop_before
            .filter(|&receiver| {
                let editable = window_class(receiver).is_ok_and(|name| {
                    let class = name.to_ascii_lowercase();
                    class == "edit" || class.starts_with("richedit") || class.contains(".edit.")
                });
                if !editable {
                    return false;
                }
                let mut rect = RECT::default();
                window_at(from) == receiver
                    || (unsafe {
                        windows::Win32::UI::WindowsAndMessaging::GetClientRect(receiver, &mut rect)
                    }
                    .is_ok()
                        && f64::from(rect.right) > 300.0 * scale
                        && f64::from(rect.bottom) > 160.0 * scale)
            })
            .map(|_| fast_click_approach(from, point, scale))
    } else {
        None
    };
    let (duration, points) = if reduced {
        (Duration::ZERO, vec![point])
    } else {
        crate::agent_pointer::paced_motion_path(
            from,
            approach.unwrap_or(point),
            scale,
            tracker.mode,
            tracker.pace,
        )
    };
    let started = Instant::now();
    let mut previous = from;
    for (index, next) in points.iter().copied().enumerate() {
        let due = duration.mul_f64((index + 1) as f64 / points.len() as f64);
        if let Some(remaining) = due.checked_sub(started.elapsed()) {
            thread::sleep(remaining);
        }
        tracker.ensure_running()?;
        ensure_pointer_receiver(window, point)?;
        ensure_cursor_at(previous, context)?;
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            ensure_mouse_button_not_physically_pressed(button)?;
        }
        // A straight path can cross empty space between offset monitors.
        // Do not ask Windows to clamp those intermediate physical points.
        let screen = unsafe {
            MonitorFromPoint(
                windows::Win32::Foundation::POINT {
                    x: next.0,
                    y: next.1,
                },
                MONITOR_DEFAULTTONULL,
            )
        };
        if screen.0.is_null() && (approach.is_some() || index + 1 < points.len()) {
            continue;
        }
        if approach.is_none() && stop_before.is_some_and(|receiver| window_at(next) == receiver) {
            break;
        }
        if next == previous {
            continue;
        }
        move_cursor_frame(next, context, tracker)?;
        previous = next;
    }
    tracker.ensure_running()?;
    ensure_cursor_at(previous, context)?;
    Ok(pointer::Arrival {
        from,
        at: previous,
        foreground,
        epoch,
    })
}

/// Only the last 24 logical pixels are reserved for atomic move/down/up.
/// End the glide at the edge instead of dropping an entire coarse frame.
fn fast_click_approach(from: (i32, i32), point: (i32, i32), scale: f64) -> (i32, i32) {
    let dx = f64::from(from.0) - f64::from(point.0);
    let dy = f64::from(from.1) - f64::from(point.1);
    let distance = dx.hypot(dy);
    let reserve = 24.0 * scale.max(1.0);
    if distance <= reserve {
        return from;
    }
    let ratio = reserve / distance;
    (
        (f64::from(point.0) + dx * ratio).round() as i32,
        (f64::from(point.1) + dy * ratio).round() as i32,
    )
}

fn ensure_cursor_at(point: (i32, i32), context: &str) -> Result<(), CoreError> {
    let actual = cursor_position()?;
    if actual != point {
        return Err(invalid(format!(
            "Cursor moved during {context}, indicating user takeover; no further input was sent."
        )));
    }
    Ok(())
}

fn window_at(point: (i32, i32)) -> HWND {
    unsafe {
        WindowFromPoint(windows::Win32::Foundation::POINT {
            x: point.0,
            y: point.1,
        })
    }
}

/// Layered tool windows can span a monitor while only a small toast is
/// clickable. Keep them in the capture and privacy stack. Only pass a
/// transparent part when the OS independently confirms the exact root
/// and process of a receiver already present in this numbered view.
pub(super) fn receiver_at(
    windows: &[WindowSnapshot],
    (x, y): (i32, i32),
) -> Option<&WindowSnapshot> {
    let mut stack = windows.iter().filter(|w| {
        x >= w.x && y >= w.y && x.abs_diff(w.x) < w.width && y.abs_diff(w.y) < w.height
    });
    let first = stack.next()?;
    if first.observation_only || !first.layered_tool {
        return Some(first);
    }
    let _dpi = PhysicalPixels::enter().ok()?;
    let hit = window_at((x, y));
    let root = unsafe { GetAncestor(hit, GA_ROOT) };
    let mut pid = 0;
    if hit.0.is_null()
        || root.0.is_null()
        || unsafe { GetWindowThreadProcessId(root, Some(&mut pid)) } == 0
    {
        return None;
    }
    for w in std::iter::once(first).chain(stack) {
        if w.observation_only {
            return None;
        }
        if hwnd(w.id) == root {
            return (pid == w.pid).then_some(w);
        }
        if !w.layered_tool || w.focused || w.modal_owner.is_some() {
            return None;
        }
    }
    None
}

pub(super) fn ensure_point_targets_window(
    point: (i32, i32),
    window: &WindowSnapshot,
) -> Result<(), CoreError> {
    super::super::computer_pointer_feedback::avoid_status_at(point);
    let hit = window_at(point);
    if hit.0.is_null() {
        return Err(invalid(
            "No live window owns the approved input point; refusing pointer input.",
        ));
    }
    let root = unsafe { GetAncestor(hit, GA_ROOT) };
    let root = if root.0.is_null() { hit } else { root };
    let mut owner_pid = 0_u32;
    let thread_id = unsafe { GetWindowThreadProcessId(root, Some(&mut owner_pid)) };
    if thread_id == 0 || root != hwnd(window.id) || owner_pid != window.pid {
        return Err(invalid(
            "Another window or overlay owns the approved input point; no pointer input was sent.",
        ));
    }
    Ok(())
}

fn image_point(
    x: Option<f64>,
    y: Option<f64>,
    coordinate_space: CoordinateSpace,
    observed: &ObservedWindow,
    current: &WindowSnapshot,
    label: &str,
) -> Result<(i32, i32), CoreError> {
    let x = x.ok_or_else(|| invalid(format!("{label} requires x.")))?;
    let y = y.ok_or_else(|| invalid(format!("{label} requires y.")))?;
    let (image_width, image_height) = observed
        .image_width
        .zip(observed.image_height)
        .ok_or_else(|| {
            invalid(format!(
                "{label} needs captured-image coordinates. Run computer_observe capture_window first."
            ))
        })?;
    let (native_image_width, native_image_height) = observed
        .native_image_width
        .zip(observed.native_image_height)
        .ok_or_else(|| {
            invalid(format!(
                "{label} needs capture transform metadata. Capture the window again."
            ))
        })?;
    if native_image_width.abs_diff(current.width) > 2
        || native_image_height.abs_diff(current.height) > 2
    {
        return Err(invalid(
            "The Windows capture frame and screen window geometry do not align safely for raw coordinates. Use a semantic element_id or re-observe after moving the window.",
        ));
    }
    let (image_x, image_y) = match coordinate_space {
        CoordinateSpace::DesktopPixels => {
            let mapping = observed
                .screen_mapping
                .ok_or_else(|| invalid("No shared desktop is bound to this window observation."))?;
            if !super::monitors::matches_display_bounds(mapping) {
                return Err(invalid(
                    "The desktop layout changed. Observe the screen again.",
                ));
            }
            return mapping.project(x, y, current);
        }
        CoordinateSpace::DetailPixels => {
            let region = observed
                .detail_region
                .ok_or_else(|| invalid("This observation has no detail image."))?;
            if !(0.0..f64::from(region.width)).contains(&x)
                || !(0.0..f64::from(region.height)).contains(&y)
            {
                return Err(invalid("Point is outside the observed detail image."));
            }
            let dx = region.x.saturating_add(x.floor() as u32);
            let dy = region.y.saturating_add(y.floor() as u32);
            if dx >= current.width || dy >= current.height {
                return Err(invalid("Detail point is outside the verified window."));
            }
            return Ok((current.x + dx as i32, current.y + dy as i32));
        }
        CoordinateSpace::CapturedImagePixels => {
            if !x.is_finite()
                || !y.is_finite()
                || x < 0.0
                || y < 0.0
                || x >= image_width as f64
                || y >= image_height as f64
            {
                return Err(invalid(format!(
                    "Point ({x}, {y}) is outside the captured image bounds {image_width}x{image_height}."
                )));
            }
            (x, y)
        }
        CoordinateSpace::Normalized(max) => {
            let max = f64::from(max);
            if !x.is_finite()
                || !y.is_finite()
                || !(0.0..=max).contains(&x)
                || !(0.0..=max).contains(&y)
            {
                return Err(invalid(format!(
                    "Normalized point ({x}, {y}) must be inside 0..{max}."
                )));
            }
            (
                (x / max) * image_width.saturating_sub(1) as f64,
                (y / max) * image_height.saturating_sub(1) as f64,
            )
        }
    };
    // The overview is resized from pixels, not a line between endpoints.
    // Map each interior sample to the centre of its source footprint. Keep
    // the outermost pixels directly addressable and never apply DPI twice.
    let map_axis = |pixel: f64, image: u32, native: u32| {
        if image <= 1 || native <= 1 || pixel == 0.0 {
            return 0.0;
        }
        if pixel >= f64::from(image - 1) {
            return f64::from(native - 1);
        }
        if matches!(coordinate_space, CoordinateSpace::Normalized(_)) {
            return pixel * f64::from(native - 1) / f64::from(image - 1);
        }
        (pixel + 0.5) * f64::from(native) / f64::from(image) - 0.5
    };
    let native_x = map_axis(image_x, image_width, native_image_width);
    let native_y = map_axis(image_y, image_height, native_image_height);
    let local_x = native_x
        .round()
        .clamp(0.0, current.width.saturating_sub(1) as f64) as i32;
    let local_y = native_y
        .round()
        .clamp(0.0, current.height.saturating_sub(1) as f64) as i32;
    Ok((current.x + local_x, current.y + local_y))
}

fn resolve_pointer_target(
    element_id: Option<&str>,
    x: Option<f64>,
    y: Option<f64>,
    coordinate_space: CoordinateSpace,
    observed: &ObservedWindow,
    current: &WindowSnapshot,
    label: &str,
) -> Result<ResolvedPointerTarget, CoreError> {
    if let Some(element_id) = element_id {
        let element = super::semantic_element(observed, element_id, label)?;
        if !element.enabled {
            return Err(invalid(format!(
                "Element {element_id} is disabled; refusing {label}."
            )));
        }
        let live = resolve_live_element(current, observed, element)?;
        let point = live_element_point(&live, current)?;
        return Ok(ResolvedPointerTarget {
            point,
            live: Some(live),
        });
    }
    Ok(ResolvedPointerTarget {
        point: image_point(x, y, coordinate_space, observed, current, label)?,
        live: None,
    })
}

/// Visual guidance uses a verified receiver but never activates an app,
/// changes the system cursor or dispatches mouse, keyboard or UIA input.
fn highlight_window(
    args: &ControlArgs,
    observed: &ObservedWindow,
    current: &WindowSnapshot,
    space: CoordinateSpace,
    status: &StatusGuard,
    tracker: &ControlCommitTracker,
) -> Result<bool, ControlFailure> {
    let target = tracker.result_as(
        PreCommitFailureKind::CoordinateTransform,
        resolve_pointer_target(
            args.element_id.as_deref(),
            args.x,
            args.y,
            space,
            observed,
            current,
            "highlight",
        ),
    )?;
    if args.guide_label.is_some()
        && observed.elements.iter().any(|element| {
            let rect = element.screen_bounds;
            element.password
                && (rect.x..rect.x.saturating_add_unsigned(rect.width)).contains(&target.point.0)
                && (rect.y..rect.y.saturating_add_unsigned(rect.height)).contains(&target.point.1)
        })
    {
        return Err(tracker.failure_as(
            PreCommitFailureKind::TargetUnavailable,
            invalid("Password fields cannot receive guide labels."),
        ));
    }
    let guard = observed
        .screenshot_guard
        .as_ref()
        .filter(|g| g.desktop.is_some());
    let mut points = vec![target.point];
    if let Some(g) = guard {
        points.extend_from_slice(&g.guide_points);
    }
    for &point in &points {
        tracker.result_as(
            PreCommitFailureKind::TargetOccluded,
            ensure_point_targets_window(point, current),
        )?;
    }
    tracker.result_as(
        PreCommitFailureKind::ObservationStale,
        ensure_target_patches_fresh(observed, current, points.iter().copied()),
    )?;
    if let Some(live) = &target.live {
        tracker.result_as(
            PreCommitFailureKind::ObservationStale,
            ensure_point_matches_live_element(live, target.point),
        )?;
    }
    let check = || {
        tracker.result(tracker.ensure_running())?;
        let (_, live) = tracker.result_as(
            PreCommitFailureKind::TargetUnavailable,
            current_window(current),
        )?;
        if !same_capture_surface(current, &live) {
            return Err(tracker.failure_as(
                PreCommitFailureKind::ObservationStale,
                invalid("The highlighted window moved or changed."),
            ));
        }
        if unsafe { GetAncestor(window_at(target.point), GA_ROOT) } != hwnd(current.id) {
            return Err(tracker.failure_as(
                PreCommitFailureKind::TargetOccluded,
                invalid("The highlight target is obscured."),
            ));
        }
        Ok(())
    };
    check()?;
    let bounds = (current.x, current.y, current.width, current.height);
    let unavailable = || {
        tracker.failure_as(
            PreCommitFailureKind::RuntimeUnavailable,
            invalid("A visible highlight could not be drawn."),
        )
    };
    if guard.is_some() && tracker.mode.is_fast() {
        // Only the host can mint this guard from the numbered surface.
        // The drawing owns no input handles, no image and no task queue.
        let owner = current.clone();
        let foreground = unsafe { GetForegroundWindow() }.0 as usize;
        let epoch = super::super::computer_input::discrete_epoch();
        let escape = super::super::computer_input::escape_epoch();
        let stopped = tracker.guide_stopped.clone();
        let watch = points.clone();
        let current_target = move || {
            !stopped.load(std::sync::atomic::Ordering::Acquire)
                && super::super::computer_input::escape_epoch() == escape
                && super::super::computer_input::discrete_epoch() == epoch
                && unsafe { GetForegroundWindow() }.0 as usize == foreground
                && current_window(&owner).is_ok_and(|(_, now)| same_capture_surface(&owner, &now))
                && watch
                    .iter()
                    .all(|&p| unsafe { GetAncestor(window_at(p), GA_ROOT) } == hwnd(owner.id))
        };
        use super::super::computer_pointer_feedback::fast_guides;
        let result = fast_guides::show(
            fast_guides::GuideSurface {
                target: current.id,
                bounds,
                scale: current.dpi.clamp(96, 768) as f64 / 96.,
            },
            points,
            args.highlight_style.unwrap_or(super::HighlightStyle::Arrow),
            args.guide_label.as_ref().map(|s| s.as_str().to_owned()),
            guard.and_then(|g| g.guide_ink),
            current_target,
        )
        .ok_or_else(unavailable)?;
        if let Err(cause) = tracker.ensure_running() {
            tracker
                .guide_stopped
                .store(true, std::sync::atomic::Ordering::Release);
            return Err(tracker.failure(cause));
        }
        return Ok(result);
    }
    let element = target.live.as_ref().map(|live| {
        let area = live.snapshot.screen_bounds;
        (area.x, area.y, area.width, area.height)
    });
    let marker = status
        .highlight(
            target.point,
            bounds,
            args.highlight_style.unwrap_or_default(),
            element,
            args.guide_label.as_ref(),
        )
        .ok_or_else(unavailable)?;
    let duration_ms = if args.guide_label.is_some() {
        4_000
    } else {
        1_300
    };
    let until = Instant::now() + Duration::from_millis(duration_ms);
    loop {
        if marker.dismissed() {
            return Ok(true);
        }
        check()?;
        if !marker.visible() {
            return Err(unavailable());
        }
        let remaining = until.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        thread::sleep(remaining.min(Duration::from_millis(32)));
    }
    Ok(marker.dismissed())
}

#[derive(Clone, Copy)]
enum MouseButton {
    Left,
    Right,
    Middle,
}

fn mouse_button(value: Option<&str>) -> Result<MouseButton, CoreError> {
    match value.unwrap_or("left").trim().to_ascii_lowercase().as_str() {
        "left" => Ok(MouseButton::Left),
        "right" => Ok(MouseButton::Right),
        "middle" => Ok(MouseButton::Middle),
        other => Err(invalid(format!("Unsupported mouse button '{other}'."))),
    }
}

fn mouse_button_flags(button: MouseButton) -> (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS) {
    match button {
        MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
    }
}

fn mouse_input(flags: MOUSE_EVENT_FLAGS, data: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0x4E58_4132,
            },
        },
    }
}

fn ensure_mouse_button_not_physically_pressed(button: MouseButton) -> Result<(), CoreError> {
    let key = match button {
        MouseButton::Left => VK_LBUTTON,
        MouseButton::Right => VK_RBUTTON,
        MouseButton::Middle => VK_MBUTTON,
    };
    if unsafe { GetAsyncKeyState(key.0 as i32) } < 0 {
        return Err(invalid(
            "The requested mouse button is physically pressed, indicating user takeover; no mouse button input was sent.",
        ));
    }
    Ok(())
}

// Press every input in order and release in reverse within one Windows batch.
// SendInput reports the length of the accepted prefix. Recover only presses
// Nexa actually delivered and did not already release.
fn send_balanced_inputs(
    prefix: Option<INPUT>,
    pairs: &[(INPUT, INPUT)],
    tracker: &ControlCommitTracker,
) -> Result<(), CoreError> {
    tracker.mark()?;
    dispatch_balanced_inputs(prefix, pairs, |batch| {
        send_input_tracked(batch, tracker) as usize
    })
}

fn dispatch_balanced_inputs(
    prefix: Option<INPUT>,
    pairs: &[(INPUT, INPUT)],
    mut dispatch: impl FnMut(&[INPUT]) -> usize,
) -> Result<(), CoreError> {
    let prefix_count = usize::from(prefix.is_some());
    let inputs: Vec<_> = prefix
        .into_iter()
        .chain(pairs.iter().map(|(down, _)| *down))
        .chain(pairs.iter().rev().map(|(_, up)| *up))
        .collect();
    let sent = dispatch(&inputs);
    if sent == inputs.len() {
        return Ok(());
    }
    let accepted = sent.saturating_sub(prefix_count);
    let held = accepted
        .min(pairs.len())
        .saturating_sub(accepted.saturating_sub(pairs.len()));
    let releases: Vec<_> = pairs[..held].iter().rev().map(|(_, up)| *up).collect();
    let mut released = 0;
    for _ in 0..2 {
        if released == releases.len() {
            break;
        }
        released += dispatch(&releases[released..]);
    }
    Err(invalid(format!("Windows accepted {sent} of {} input events. Released {released} of {held} remaining Nexa presses. Observe before retrying.", inputs.len())))
}

fn check_shortcut_conflicts(keys: &[VIRTUAL_KEY]) -> Result<(), CoreError> {
    if [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
        .iter()
        .chain(keys)
        .any(|key| unsafe { GetAsyncKeyState(key.0 as i32) } < 0)
    {
        return Err(invalid(
            "A shortcut key or modifier is physically held. Release it and observe again.",
        ));
    }
    Ok(())
}

fn modifier_keys(modifiers: &[super::ClickModifier]) -> Vec<VIRTUAL_KEY> {
    modifiers
        .iter()
        .map(|key| match key {
            super::ClickModifier::Shift => VK_SHIFT,
            super::ClickModifier::Ctrl => VK_CONTROL,
            super::ClickModifier::Alt => VK_MENU,
        })
        .collect()
}

fn send_mouse_click(
    button: MouseButton,
    point: Option<(i32, i32)>,
    modifiers: &[super::ClickModifier],
    tracker: &ControlCommitTracker,
) -> Result<(), CoreError> {
    send_checked_click(button, point, modifiers, tracker, || Ok(())).map(|_| ())
}

fn send_checked_click(
    button: MouseButton,
    point: Option<(i32, i32)>,
    modifiers: &[super::ClickModifier],
    tracker: &ControlCommitTracker,
    verify: impl FnOnce() -> Result<(), CoreError>,
) -> Result<Instant, CoreError> {
    let keys = modifier_keys(modifiers);
    let mut pairs: Vec<_> = keys
        .iter()
        .map(|key| {
            (
                virtual_key_input(*key, false),
                virtual_key_input(*key, true),
            )
        })
        .collect();
    let (down, up) = mouse_button_flags(button);
    pairs.push((mouse_input(down, 0), mouse_input(up, 0)));
    let motion = point.map(absolute_pointer_input).transpose()?;
    tracker.mark()?;
    // Persistence of the delivery intent may have yielded. Perform the
    // last native checks *after* it and before the down/up batch.
    verify()?;
    check_shortcut_conflicts(&keys)?;
    ensure_mouse_button_not_physically_pressed(button)?;
    tracker.check_input_target()?;
    let sent_at = Instant::now();
    dispatch_balanced_inputs(motion, &pairs, |batch| {
        send_input_tracked(batch, tracker) as usize
    })?;
    Ok(sent_at)
}

/// A background test runner may not be allowed to raise its child. Only the
/// known child window itself (no overlay or child control) may receive this
/// activation click. Use the ordinary balanced batch and input fence.
#[cfg(test)]
pub(super) fn activate_visible_fixture(
    expected: &WindowSnapshot,
    child_pid: u32,
    point: (i32, i32),
) -> Result<(), CoreError> {
    if expected.pid != child_pid {
        return Err(invalid("The fixture process changed."));
    }
    let tracker = ControlCommitTracker::default();
    tracker.begin_input_watch(expected.id, expected.input_epoch, true)?;
    let cursor = cursor_position()?;
    let foreground = unsafe { GetForegroundWindow() };
    let (_, current) = current_window(expected)?;
    capture::ensure_visible(&current)?;
    ensure_point_targets_window(point, &current)?;
    if !same_capture_surface(&current, expected)
        || window_at(point) != hwnd(expected.id)
        || unsafe { GetForegroundWindow() } != foreground
        || cursor_position()? != cursor
    {
        return Err(invalid(
            "The isolated test target is covered or changed. No input sent.",
        ));
    }
    send_mouse_click(MouseButton::Left, Some(point), &[], &tracker)
}

fn send_mouse_button(
    button: MouseButton,
    down: bool,
    tracker: &ControlCommitTracker,
) -> Result<(), CoreError> {
    let (down_flag, up_flag) = mouse_button_flags(button);
    let inputs = [mouse_input(if down { down_flag } else { up_flag }, 0)];
    if down {
        // Always let a compensating release through after a cancelled drag.
        tracker.check_input_target()?;
    }
    let sent = send_input_tracked(&inputs, tracker);
    if sent != 1 {
        return Err(CoreError::Internal(format!(
            "Windows rejected an injected mouse {} event; effect is uncertain.",
            if down { "press" } else { "release" }
        )));
    }
    Ok(())
}

fn send_scroll_steps(
    horizontal: bool,
    steps: i32,
    tracker: &ControlCommitTracker,
) -> Result<(), CoreError> {
    // Some clients consume only the sign of a wheel message. Submit one
    // standard detent per step in a single, non-interleaved batch.
    let inputs = pointer::wheel(horizontal, steps)?;
    check_shortcut_conflicts(&[])?;
    tracker.check_input_target()?;
    let sent = send_input_tracked(&inputs, tracker) as usize;
    if sent != inputs.len() {
        return Err(CoreError::Internal(format!(
            "Windows accepted {sent} of {} wheel events. Do not replay.",
            inputs.len()
        )));
    }
    Ok(())
}

fn named_key(
    value: &str,
    layout: HKL,
    modifiers: &[VIRTUAL_KEY],
) -> Result<VIRTUAL_KEY, CoreError> {
    let normalized = value.trim().to_ascii_lowercase();
    let key = match normalized.as_str() {
        "ctrl" | "control" => VK_CONTROL,
        "alt" | "option" => VK_MENU,
        "shift" => VK_SHIFT,
        "meta" | "win" | "windows" | "command" | "cmd" => VK_LWIN,
        "enter" | "return" => VK_RETURN,
        "tab" => VK_TAB,
        "media_play_pause" | "mediaplaypause" => VIRTUAL_KEY(0xb3),
        "volume_mute" => VIRTUAL_KEY(0xad),
        "volume_down" => VIRTUAL_KEY(0xae),
        "volume_up" => VIRTUAL_KEY(0xaf),
        "space" => VK_SPACE,
        "backspace" => VK_BACK,
        "delete" | "del" => VK_DELETE,
        "escape" | "esc" => VK_ESCAPE,
        "up" | "arrowup" => VK_UP,
        "down" | "arrowdown" => VK_DOWN,
        "left" | "arrowleft" => VK_LEFT,
        "right" | "arrowright" => VK_RIGHT,
        "home" => VK_HOME,
        "end" => VK_END,
        "pageup" => VK_PRIOR,
        "pagedown" => VK_NEXT,
        value if value.starts_with('f') && value[1..].parse::<u16>().is_ok() => {
            let number = value[1..].parse::<u16>().unwrap_or(0);
            if !(1..=12).contains(&number) {
                return Err(invalid(format!("Unsupported key name '{value}'.")));
            }
            VIRTUAL_KEY(VK_F1.0 + number - 1)
        }
        value if value.len() == 1 && value.as_bytes()[0].is_ascii_alphanumeric() => {
            VIRTUAL_KEY(value.as_bytes()[0].to_ascii_uppercase() as u16)
        }
        _ => {
            let mut chars = if normalized == "plus" { "+" } else { value }.chars();
            let Some(character) = chars.next() else {
                return Err(invalid("Key sequence contains an empty key."));
            };
            if chars.next().is_some() {
                return Err(invalid(format!("Unsupported key name '{value}'.")));
            }
            let mapped = unsafe { VkKeyScanExW(character as u16, layout) };
            if mapped == -1 {
                return Err(invalid(format!(
                    "The target window's keyboard layout cannot represent key '{value}'."
                )));
            }
            let required = (mapped as u16) >> 8;
            if required & !7 != 0
                || [(1, VK_SHIFT), (2, VK_CONTROL), (4, VK_MENU)]
                    .iter()
                    .any(|(flag, key)| required & flag != 0 && !modifiers.contains(key))
            {
                return Err(invalid(format!(
                    "The target window's keyboard layout requires additional explicit modifiers for '{value}'."
                )));
            }
            VIRTUAL_KEY(mapped as u16 & 0x00ff)
        }
    };
    Ok(key)
}

fn virtual_key_input(key: VIRTUAL_KEY, key_up: bool) -> INPUT {
    let mut flags = if matches!(
        key,
        value if value == VK_DELETE
            || value == VK_DOWN
            || value == VK_END
            || value == VK_HOME
            || value == VK_LEFT
            || value == VK_LWIN
            || value == VK_NEXT
            || value == VK_PRIOR
            || value == VK_RIGHT
            || value == VK_UP
            || matches!(value.0, 0xad..=0xaf | 0xb3)
    ) {
        KEYEVENTF_EXTENDEDKEY
    } else {
        Default::default()
    };
    if key_up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0x4E58_4132,
            },
        },
    }
}

fn shortcut_keys(sequence: &str, layout: HKL) -> Result<Vec<VIRTUAL_KEY>, CoreError> {
    let mut keys = Vec::new();
    for part in sequence.split('+') {
        let key = named_key(part, layout, &keys)?;
        if keys.contains(&key) {
            return Err(invalid("A shortcut chord cannot press the same key twice."));
        }
        keys.push(key);
    }
    Ok(keys)
}

// Only non-text navigation is exempt from element queries. The window,
// input epoch, approval, emergency stop and modifier guards still apply.
pub(super) fn navigation_chord(value: &str) -> bool {
    if super::fast_live::tab_chord(value) || start::chord(value).is_some() {
        return true;
    }
    let key = value.to_ascii_lowercase().replace(' ', "");
    matches!(
        key.as_str(),
        "tab"
            | "shift+tab"
            | "enter"
            | "return"
            | "backspace"
            | "delete"
            | "del"
            | "home"
            | "end"
            | "ctrl+l"
            | "ctrl+r"
            | "ctrl+f"
            | "alt+left"
            | "alt+right"
            | "alt+tab"
            | "escape"
            | "esc"
            | "f5"
            | "f6"
            | "pageup"
            | "pagedown"
            | "left"
            | "up"
            | "down"
            | "right"
            | "media_play_pause"
            | "mediaplaypause"
            | "volume_mute"
            | "volume_down"
            | "volume_up"
            | "alt"
    )
}

/// Explicit OS-global chords can be sent on the empty shell. Never give
/// ordinary typing or arbitrary chords an unbound destination.
pub(super) fn shell_shortcut(
    sequence: &str,
    panel: Option<&WindowSnapshot>,
    epoch: crate::tools::computer_input::InputEpoch,
    can_send: impl Fn() -> bool,
    attempted: &mut bool,
) -> Result<(), CoreError> {
    if !matches!(
        sequence,
        "win"
            | "win+s"
            | "win+t"
            | "win+n"
            | "alt+tab"
            | "media_play_pause"
            | "volume_mute"
            | "volume_up"
            | "volume_down"
    ) {
        return Err(invalid("A focused target is required."));
    }
    let front = unsafe { GetForegroundWindow() };
    if front.0.is_null() && start::chord(sequence).is_some() {
        return Err(invalid("No visible desktop owns the Windows shortcut."));
    }
    if let Some(panel) = panel {
        if front != hwnd(panel.id) {
            return Err(invalid(
                "The active Nexa window changed before Start. No key was sent.",
            ));
        }
        start::verify_panel(sequence, panel)?;
    } else if !front.0.is_null() {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
        let (_, _, exe, _) = process_identity(pid)?;
        if !exe.eq_ignore_ascii_case("explorer.exe")
            || !matches!(
                window_class(front)?.as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            )
        {
            return Err(invalid("Foreground changed before global input."));
        }
    }
    let keys = shortcut_keys(sequence, unsafe { GetKeyboardLayout(0) })?;
    check_shortcut_conflicts(&keys)?;
    let pairs = keys
        .into_iter()
        .map(|k| (virtual_key_input(k, false), virtual_key_input(k, true)))
        .collect::<Vec<_>>();
    if unsafe { GetForegroundWindow() } != front
        || !epoch.is_monitored()
        || crate::tools::computer_input::physical_epoch() != epoch
    {
        return Err(invalid("The foreground changed before global input."));
    }
    if !can_send()
        || unsafe { GetForegroundWindow() } != front
        || crate::tools::computer_input::physical_epoch() != epoch
    {
        return Err(invalid("Shortcut cancelled before dispatch."));
    }
    *attempted = true;
    dispatch_balanced_inputs(None, &pairs, |batch| unsafe {
        SendInput(batch, std::mem::size_of::<INPUT>() as i32) as usize
    })
}

fn send_key_steps(
    window: &WindowSnapshot,
    args: &ControlArgs,
    form_field: Option<editor::FormField>,
    tracker: &ControlCommitTracker,
) -> Result<(), CoreError> {
    let thread_id = unsafe { GetWindowThreadProcessId(hwnd(window.id), None) };
    if thread_id == 0 {
        return Err(invalid(
            "The target window disappeared before shortcut input.",
        ));
    }
    let layout = unsafe { GetKeyboardLayout(thread_id) };
    let steps: Vec<_> = args
        .key_sequence
        .iter()
        .chain(args.key_steps.iter().flatten())
        .map(|step| {
            Ok((
                shortcut_keys(step, layout)?,
                super::is_key_tip(step)
                    .then(|| u16::from(step.trim().as_bytes()[0].to_ascii_uppercase())),
            ))
        })
        .collect::<Result<_, CoreError>>()?;
    if capture::desktop_mapping().is_some()
        && steps.iter().any(|(keys, _)| {
            !start::allowed_keys(
                &window.app_name,
                keys,
                steps.len() == 1 && args.key_sequence.is_some(),
            )
        })
    {
        return Err(invalid(
            "Use Win, observe Start, then click a verified visible app result. No keys were sent.",
        ));
    }
    for (index, (keys, key_tip)) in steps.iter().enumerate() {
        if index > 0 {
            thread::sleep(INPUT_SETTLE);
        }
        tracker.ensure_running()?;
        ensure_target_foreground(window)?;
        let navigation = capture::desktop_mapping().is_some()
            && args.key_sequence.as_deref().is_some_and(navigation_chord);
        if !navigation {
            ensure_safe_keyboard_focus(window, key_tip.is_some(), false)?;
        }
        if unsafe { GetKeyboardLayout(thread_id) } != layout {
            return Err(invalid(
                "The target keyboard layout changed between shortcut steps.",
            ));
        }
        if navigation {
            let start = Instant::now();
            while check_shortcut_conflicts(keys).is_err()
                && start.elapsed() < Duration::from_millis(100)
            {
                tracker.ensure_running()?;
                thread::sleep(Duration::from_millis(5));
            }
        }
        check_shortcut_conflicts(keys)?;
        ensure_target_foreground(window)?;
        if let Some(field) = form_field {
            if steps.len() != 1 || keys.as_slice() != [VK_RETURN] || !field.search_matches(true) {
                return Err(invalid(
                    "The verified search field changed. Enter was withheld.",
                ));
            }
            // The UIA check can outlast a focus change or physical keypress.
            ensure_target_foreground(window)?;
            check_shortcut_conflicts(keys)?;
            tracker.check_input_target()?;
            tracker.ensure_running()?;
        }
        // KeyTips are access characters. A composing IME can consume an
        // ordinary virtual H/B before a WPF Ribbon receives its text event.
        let pairs = if let Some(unit) = key_tip {
            vec![(
                unicode_key_input(*unit, false),
                unicode_key_input(*unit, true),
            )]
        } else {
            keys.iter()
                .map(|key| {
                    (
                        virtual_key_input(*key, false),
                        virtual_key_input(*key, true),
                    )
                })
                .collect()
        };
        send_balanced_inputs(None, &pairs, tracker)?;
    }
    Ok(())
}

enum TextInputOperation {
    Text(String),
    Key(VIRTUAL_KEY),
}

fn text_input_operations(text: &str) -> Vec<TextInputOperation> {
    let mut operations = Vec::new();
    let mut run = String::new();
    let mut characters = text.chars().peekable();
    let flush = |run: &mut String, operations: &mut Vec<TextInputOperation>| {
        if !run.is_empty() {
            operations.push(TextInputOperation::Text(std::mem::take(run)));
        }
    };
    while let Some(character) = characters.next() {
        match character {
            '\r' => {
                flush(&mut run, &mut operations);
                if characters.peek() == Some(&'\n') {
                    characters.next();
                }
                operations.push(TextInputOperation::Key(VK_RETURN));
            }
            '\n' => {
                flush(&mut run, &mut operations);
                operations.push(TextInputOperation::Key(VK_RETURN));
            }
            '\t' => {
                flush(&mut run, &mut operations);
                operations.push(TextInputOperation::Key(VK_TAB));
            }
            character => {
                run.push(character);
            }
        }
    }
    flush(&mut run, &mut operations);
    operations
}

fn unicode_key_input(unit: u16, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: if key_up {
                    KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
                } else {
                    KEYEVENTF_UNICODE
                },
                time: 0,
                dwExtraInfo: 0x4E58_4132,
            },
        },
    }
}

fn append_unicode_text_inputs(text: &str, inputs: &mut Vec<INPUT>) {
    for unit in text.encode_utf16() {
        inputs.extend([
            unicode_key_input(unit, false),
            unicode_key_input(unit, true),
        ]);
    }
}

fn text_batch(text: &str, desktop: bool) -> Vec<INPUT> {
    let mut inputs = Vec::with_capacity(text.encode_utf16().count().saturating_mul(2));
    for operation in text_input_operations(text) {
        match operation {
            TextInputOperation::Text(chunk) => append_unicode_text_inputs(&chunk, &mut inputs),
            TextInputOperation::Key(key) => {
                let line_break = key == VK_RETURN && desktop;
                if line_break {
                    inputs.push(virtual_key_input(VK_SHIFT, false));
                }
                inputs.push(virtual_key_input(key, false));
                inputs.push(virtual_key_input(key, true));
                if line_break {
                    inputs.push(virtual_key_input(VK_SHIFT, true));
                }
            }
        }
    }
    inputs
}

/// Every text batch consists of balanced nested pairs. SendInput can accept
/// a prefix, leaving only the unmatched down events in that prefix to release.
/// Preserve the scan unit and flags for a partial Unicode pair.
fn dispatch_text_batch(
    inputs: &[INPUT],
    check: impl FnOnce() -> Result<(), CoreError>,
    mut dispatch: impl FnMut(&[INPUT]) -> usize,
) -> Result<(), CoreError> {
    if inputs.is_empty() {
        return Ok(());
    }
    check()?;
    let sent = dispatch(inputs);
    if sent == inputs.len() {
        return Ok(());
    }
    let mut releases = Vec::with_capacity(2);
    for input in inputs.iter().take(sent) {
        // Only keyboard records from text_batch enter this helper.
        debug_assert!(input.r#type == INPUT_KEYBOARD);
        let mut key = unsafe { input.Anonymous.ki };
        if key.dwFlags.contains(KEYEVENTF_KEYUP) {
            releases.pop();
        } else {
            key.dwFlags |= KEYEVENTF_KEYUP;
            releases.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 { ki: key },
            });
        }
    }
    releases.reverse();
    let mut released = 0;
    // Cleanup may outlive cancellation. Never repeat an accepted release,
    // a character, or a key-down event.
    for _ in 0..2 {
        if released == releases.len() {
            break;
        }
        released += dispatch(&releases[released..]);
    }
    Err(CoreError::Internal(format!(
        "Windows accepted {sent} of {} text input events; emergency release accepted {released} of {}. Action effect is uncertain.",
        inputs.len(), releases.len()
    )))
}

#[cfg(test)]
mod text_dispatch_tests {
    use super::*;

    #[test]
    fn text_cancelled_after_encoding_cannot_dispatch_even_a_release() {
        let inputs = text_batch("A\r\nB", true);
        let result = dispatch_text_batch(
            &inputs,
            || {
                Err(CoreError::Cancelled(
                    "stopped during focus verification".into(),
                ))
            },
            |_| panic!("no events are owned before dispatch"),
        );
        assert!(matches!(result, Err(CoreError::Cancelled(_))));
    }

    #[test]
    fn text_short_write_releases_only_the_accepted_prefix() {
        let inputs = text_batch("A\r\n\t🚀", true);
        assert_eq!(inputs.len(), 12);
        // Include each half of the surrogate pair, the nested desktop
        // Shift+Return and a complete Tab with no outstanding key.
        for sent in 0..=inputs.len() {
            let expected: Vec<(u16, u16)> = match sent {
                1 => vec![(0, 65)],
                3 | 5 => vec![(VK_SHIFT.0, 0)],
                4 => vec![(VK_RETURN.0, 0), (VK_SHIFT.0, 0)],
                7 => vec![(VK_TAB.0, 0)],
                9 => vec![(0, 0xd83d)],
                11 => vec![(0, 0xde80)],
                _ => vec![],
            };
            let mut first = true;
            let mut released = vec![];
            let result = dispatch_text_batch(
                &inputs,
                || Ok(()),
                |batch| {
                    if std::mem::take(&mut first) {
                        return sent;
                    }
                    // Accept one release per call to exercise a partial
                    // recovery without duplicating the first key-up.
                    let key = unsafe { batch[0].Anonymous.ki };
                    assert!(key.dwFlags.contains(KEYEVENTF_KEYUP));
                    assert_eq!(key.dwFlags.contains(KEYEVENTF_UNICODE), key.wVk.0 == 0);
                    released.push((key.wVk.0, key.wScan));
                    1
                },
            );
            assert_eq!(result.is_ok(), sent == inputs.len());
            assert_eq!(released, expected, "accepted {sent}");
        }
    }
}

fn type_text_checked(
    text: &str,
    window: &WindowSnapshot,
    target: Option<&LiveElement>,
    search_box: Option<start::SearchBox>,
    form_field: Option<editor::FormField>,
    tracker: &ControlCommitTracker,
) -> Result<(), CoreError> {
    let desktop = capture::desktop_mapping().is_some();
    let focus = || {
        input_state::queue()
            .filter(|gui| gui.hwndActive == hwnd(window.id) && !gui.hwndFocus.0.is_null())
            .map(|gui| (gui.hwndFocus, gui.hwndMenuOwner, gui.hwndCapture))
            .ok_or_else(|| invalid("The keyboard receiver is unavailable. No text sent."))
    };
    let before = focus()?;
    let inputs = text_batch(text, desktop);
    tracker.ensure_running()?;
    if let Some(target) = target {
        let focused = unsafe { target.element.CurrentHasKeyboardFocus() }
            .map_err(|error| {
                invalid(format!(
                    "Cannot revalidate the semantic text target focus: {error}"
                ))
            })?
            .as_bool();
        let password = unsafe { target.element.CurrentIsPassword() }
            .map_err(|error| {
                invalid(format!(
                    "Cannot revalidate the semantic text target password state: {error}"
                ))
            })?
            .as_bool();
        if !focused {
            return Err(invalid(
                "The exact semantic text target lost keyboard focus.",
            ));
        }
        if password {
            return Err(invalid("The semantic text target became a password field."));
        }
    } else {
        ensure_safe_keyboard_focus(window, false, desktop)?;
    }
    if desktop
        && start::host_name(&window.app_name)
        && (text.chars().any(char::is_control)
            || !search_box.map_or_else(
                || start::search_editor(window),
                |field| field.matches(window),
            ))
    {
        return Err(invalid(
            "Windows Search has no verified editable field. No text was sent.",
        ));
    }
    // UIA may have blocked since the outer commit marker. Revalidate the
    // owner, focus, physical input epoch and cancellation immediately before
    // the single OS dispatch, including ordinary desktop and semantic text.
    dispatch_text_batch(
        &inputs,
        || {
            if form_field.is_some_and(|field| !field.matches(field.center(), true, "")) {
                return Err(invalid("The verified blank editor changed. No text sent."));
            }
            ensure_target_foreground(window)?;
            check_shortcut_conflicts(&[VK_RETURN, VK_TAB])?;
            tracker.check_input_target()?;
            if focus()? != before {
                return Err(invalid(
                    "Keyboard focus changed during text preparation. No text sent.",
                ));
            }
            tracker.ensure_running()
        },
        |batch| send_input_tracked(batch, tracker) as usize,
    )
}

/// Keep modifier lifetime inside one verified drag. Even cancellation,
/// mid-drag takeover or partial delivery must release our own keys.
struct DragModifiers<'a> {
    held: Vec<VIRTUAL_KEY>,
    tracker: &'a ControlCommitTracker,
}

impl<'a> DragModifiers<'a> {
    fn press(
        modifiers: &[super::ClickModifier],
        tracker: &'a ControlCommitTracker,
    ) -> Result<Self, CoreError> {
        let keys = modifier_keys(modifiers);
        check_shortcut_conflicts(&keys)?;
        let mut guard = Self {
            held: Vec::new(),
            tracker,
        };
        if !keys.is_empty() {
            tracker.check_input_target()?;
            let inputs: Vec<_> = keys
                .iter()
                .map(|key| virtual_key_input(*key, false))
                .collect();
            let sent = send_input_tracked(&inputs, tracker) as usize;
            guard.held.extend(keys.into_iter().take(sent));
            if sent != inputs.len() {
                return Err(invalid("Could not press every drag modifier."));
            }
        }
        Ok(guard)
    }

    fn release(&mut self) -> Result<(), CoreError> {
        for _ in 0..2 {
            if self.held.is_empty() {
                break;
            }
            let inputs: Vec<_> = self
                .held
                .iter()
                .rev()
                .map(|key| virtual_key_input(*key, true))
                .collect();
            let released = send_input_tracked(&inputs, self.tracker) as usize;
            self.held.truncate(self.held.len().saturating_sub(released));
        }
        if self.held.is_empty() {
            Ok(())
        } else {
            Err(invalid(
                "Windows did not confirm release of drag modifiers. Stop and inspect the desktop.",
            ))
        }
    }
}
impl Drop for DragModifiers<'_> {
    fn drop(&mut self) {
        let _ = self.release();
    }
}

fn drag_mouse(
    [from, to]: [(i32, i32); 2],
    path: Option<&super::ScreenshotGuard>,
    window: &WindowSnapshot,
    [from_live, to_live]: [Option<&LiveElement>; 2],
    modifiers: &[super::ClickModifier],
    duration_ms: u64,
    tracker: &ControlCommitTracker,
) -> Result<(), CoreError> {
    tracker.ensure_running()?;
    ensure_pointer_receiver(window, from)?;
    ensure_cursor_at(from, "drag preparation")?;
    ensure_point_targets_window(from, window)?;
    if let Some(live) = from_live {
        ensure_point_matches_live_element(live, from)?;
    }
    ensure_mouse_button_not_physically_pressed(MouseButton::Left)?;
    if capture::desktop_mapping().is_some() {
        check_input_queue(window, true)?;
    }
    let mut held = DragModifiers::press(modifiers, tracker)?;
    send_mouse_button(MouseButton::Left, true, tracker)?;
    let mut movement_error = None;
    let mut previous = from;
    let mut hold = path.map_or(0, |p| p.hold_ms.min(600));
    while hold > 0 {
        if let Err(error) = tracker
            .ensure_running()
            .and_then(|_| ensure_cursor_at(from, "drag hold"))
            .and_then(|_| ensure_point_targets_window(from, window))
        {
            movement_error = Some(error);
            break;
        }
        let step = hold.min(12);
        thread::sleep(Duration::from_millis(step));
        hold -= step;
    }
    let route = path.map_or(&[][..], |p| p.route.as_slice());
    let segments = route.len() as u64 + 1;
    let per_segment = duration_ms.div_ceil(16 * segments).clamp(4, 188);
    let frames = per_segment * segments;
    for frame in 1..=frames {
        if movement_error.is_some() {
            break;
        }
        if let Err(error) = tracker.ensure_running() {
            movement_error = Some(error);
            break;
        }
        if capture::desktop_mapping().is_none()
            && unsafe { GetForegroundWindow() } != hwnd(window.id)
        {
            movement_error = Some(CoreError::Internal(
                "Foreground focus changed during drag; released the mouse button and stopped. Action effect is uncertain."
                    .to_string(),
            ));
            break;
        }
        if let Err(error) = ensure_cursor_at(previous, "drag") {
            movement_error = Some(CoreError::Internal(format!(
                "User takeover occurred after drag button press; action effect is uncertain: {error}"
            )));
            break;
        }
        let segment = ((frame - 1) / per_segment) as usize;
        let a = if segment == 0 {
            from
        } else {
            route[segment - 1]
        };
        let b = route.get(segment).copied().unwrap_or(to);
        let progress = ((frame - 1) % per_segment + 1) as f64 / per_segment as f64;
        let eased = progress * progress * (3.0 - 2.0 * progress);
        let x = a.0 as f64 + (b.0 as f64 - a.0 as f64) * eased;
        let y = a.1 as f64 + (b.1 as f64 - a.1 as f64) * eased;
        let next = (x.round() as i32, y.round() as i32);
        if let Err(error) = ensure_point_targets_window(next, window) {
            movement_error = Some(CoreError::Internal(format!(
                "Another surface owns the next drag point; released before moving there. Action effect is uncertain: {error}"
            )));
            break;
        }
        if let Err(error) = move_cursor_frame(next, "drag mouse", tracker) {
            movement_error = Some(CoreError::Internal(format!(
                "Drag cursor movement failed after button press; action effect is uncertain: {error}"
            )));
            break;
        }
        if let Err(error) = ensure_point_targets_window(next, window) {
            movement_error = Some(CoreError::Internal(format!(
                "Another surface intercepted the drag path after button press; action effect is uncertain: {error}"
            )));
            break;
        }
        previous = next;
        thread::sleep(Duration::from_millis((duration_ms / frames).max(1)));
    }
    if movement_error.is_none() {
        if let Some(live) = to_live {
            if let Err(error) = ensure_point_matches_live_element(live, to) {
                movement_error = Some(CoreError::Internal(format!(
                    "The semantic drag destination changed after button press; action effect is uncertain: {error}"
                )));
            }
        }
    }
    let mut release = send_mouse_button(MouseButton::Left, false, tracker);
    if release.is_err() {
        thread::sleep(Duration::from_millis(5));
        release = send_mouse_button(MouseButton::Left, false, tracker).map_err(|error| {
            CoreError::Internal(format!(
                "Failed twice to release the injected drag button. The mouse button may remain pressed; action effect is uncertain: {error}"
            ))
        });
    }
    held.release()?;
    if let Some(error) = movement_error {
        if let Err(release_error) = release {
            return Err(CoreError::Internal(format!(
                "{error} Emergency input cleanup also failed: {release_error}"
            )));
        }
        return Err(error);
    }
    release
}

pub(super) fn cursor_position() -> Result<(i32, i32), CoreError> {
    let _physical_pixels = PhysicalPixels::enter()?;
    let mut point = windows::Win32::Foundation::POINT::default();
    unsafe { GetCursorPos(&mut point) }
        .map_err(|error| platform_error("read cursor position", error))?;
    Ok((point.x, point.y))
}

fn matching_png_hash(image: &RgbaImage, observed: &ObservedWindow) -> Option<blake3::Hash> {
    let (raw, png) = observed.screenshot_guard.as_ref()?.frame_hashes?;
    (observed.image_width.zip(observed.image_height) == Some(image.dimensions())
        && blake3::hash(image.as_raw()) == raw)
        .then_some(png)
}

/// Preflight needs the signature and the before-image digest, not another
/// encoded image or target tree. Reuse derived values only after comparing
/// fresh, same-size RGBA pixels. Input still has its own live target checks.
fn pre_action_evidence(
    image: &RgbaImage,
    observed: &ObservedWindow,
) -> Result<(blake3::Hash, Vec<u8>), CoreError> {
    // The desktop sampler owns the next image. No PNG is emitted or
    // compared on this path, so hash these exact verified RGBA bytes.
    if observed
        .screenshot_guard
        .as_ref()
        .is_some_and(|g| g.desktop.is_some())
    {
        return Ok((blake3::hash(image.as_raw()), super::frame_signature(image)));
    }
    if let (Some(png), Some(signature)) = (
        matching_png_hash(image, observed),
        observed.screenshot_signature.as_ref(),
    ) {
        return Ok((png, signature.clone()));
    }
    Ok((
        blake3::hash(&encode_png(image)?),
        super::frame_signature(image),
    ))
}

/// Read back through the same authorized window in both modes. A playing
/// video may never settle. Fast can hand the model the latest actual frame
/// while the next input still needs a fresh, live target check.
#[derive(Default)]
struct PostActionSamples {
    latest: Option<Vec<u8>>,
    stable: u8,
    moving: u8,
    captured: u16,
}

impl PostActionSamples {
    fn invalidate(&mut self) {
        self.latest = None;
        self.stable = 0;
        self.moving = 0;
    }

    fn interval(&self, mode: ComputerUseMode) -> Duration {
        if mode.is_fast() && (1..=3).contains(&self.captured) && self.latest.is_some() {
            Duration::from_millis(8)
        } else {
            POST_ACTION_SAMPLE_INTERVAL
        }
    }

    fn settled(
        &mut self,
        signature: Vec<u8>,
        before: Option<&[u8]>,
        elapsed: Duration,
        title_matches: Option<bool>,
        mode: ComputerUseMode,
    ) -> bool {
        self.captured = self.captured.saturating_add(1);
        // Accelerate only on identical samples during the first few frames.
        // Later, tolerate ordinary compositor noise as in Standard.
        let early = mode.is_fast() && elapsed < Duration::from_millis(200);
        let consistent = self.latest.as_deref().is_some_and(|last| {
            if early {
                last == signature
            } else {
                screenshot_signatures_match(last, &signature)
            }
        });
        self.stable = if consistent {
            self.stable.saturating_add(1)
        } else {
            0
        };
        let changed = before.is_some_and(|prior| !screenshot_signatures_match(prior, &signature));
        self.moving = if mode.is_fast()
            && title_matches.is_none()
            && changed
            && self
                .latest
                .as_deref()
                .is_some_and(|last| !screenshot_signatures_match(last, &signature))
        {
            self.moving.saturating_add(1)
        } else {
            0
        };
        self.latest = Some(signature);
        if self.moving >= 2 && elapsed >= Duration::from_millis(160) {
            // Use this fresh image instead of exhausting the whole readback
            // deadline. Motion alone does not satisfy a requested condition.
            return true;
        }
        if self.stable < 2 {
            return false;
        }
        // A quiet frame cannot fulfill an explicit postcondition. Give a
        // delayed title the existing bounded budget without repeating input.
        title_matches.unwrap_or_else(|| {
            changed || elapsed >= Duration::from_millis(if early { 120 } else { 200 })
        })
    }
}

pub(super) fn control_window(
    action: ControlAction,
    args: &ControlArgs,
    observed: &ObservedWindow,
    final_capture_options: CaptureOptions,
    commit_tracker: &ControlCommitTracker,
) -> Result<ControlOutcome, ControlFailure> {
    if args.element_id.is_none() {
        *commit_tracker
            .pointer
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = pointer::Dispatch::new(action, args);
    }
    let desktop = observed
        .screenshot_guard
        .as_ref()
        .and_then(|guard| guard.desktop);
    let _capture_scope = capture::ActionScope::for_action(
        &observed.snapshot,
        commit_tracker.mode.is_fast(),
        desktop,
    );
    let window_epoch = super::super::computer_input::window_epoch(observed.snapshot.id);
    if window_epoch != observed.snapshot.input_epoch {
        return Err(ControlFailure::pre_commit_as(
            if window_epoch.same_monitor(observed.snapshot.input_epoch) {
                PreCommitFailureKind::UserTakeover
            } else {
                PreCommitFailureKind::RuntimeUnavailable
            },
            invalid("The user interacted after observation."),
        ));
    }
    let _physical_pixels = before_control_commit_as(
        PreCommitFailureKind::CoordinateTransform,
        PhysicalPixels::enter(),
    )?;
    let (_, mut current) = before_control_commit_as(
        PreCommitFailureKind::TargetUnavailable,
        current_window(&observed.snapshot),
    )?;
    // A changing suggestion list or a masked overlay is not evidence of
    // focus loss. Use the single-use editor proof only for plain Search
    // typing. All other keyboard and pointer actions retain their guards.
    let search_box = observed
        .screenshot_guard
        .as_ref()
        .filter(|_| {
            desktop.is_some()
                && action == ControlAction::TypeText
                && args.element_id.is_none()
                && start::host_name(&current.app_name)
        })
        .and_then(|guard| guard.search_box);
    let form_field = observed
        .screenshot_guard
        .as_ref()
        .and_then(|g| g.form_field);
    let streaming_navigation = desktop.is_some()
        && action == ControlAction::Key
        && args
            .key_sequence
            .as_deref()
            .is_some_and(|k| navigation_chord(k) || k.eq_ignore_ascii_case("ctrl+v"));
    if !streaming_navigation && current.title != observed.snapshot.title {
        return Err(ControlFailure::pre_commit_as(
            PreCommitFailureKind::ObservationStale,
            invalid(
            "Desktop observation is stale because the target window title changed. Observe it again before acting.",
            ),
        ));
    }

    let requires_captured_state = action != ControlAction::FocusWindow;
    if requires_captured_state && observed.screenshot_signature.is_none() {
        return Err(ControlFailure::pre_commit_as(
            PreCommitFailureKind::ObservationStale,
            invalid(
            "This action requires capture_window first. list_windows observations can only be used with focus_window.",
            ),
        ));
    }
    if requires_captured_state
        && (current.width != observed.snapshot.width
            || current.dpi == 0
            || current.dpi != observed.snapshot.dpi
            || current.height != observed.snapshot.height
            || current.x != observed.snapshot.x
            || current.y != observed.snapshot.y)
    {
        return Err(ControlFailure::pre_commit_as(
            PreCommitFailureKind::ObservationStale,
            invalid(
            "Desktop observation is stale because the window moved, resized or changed display scale. Observe it again before acting.",
            ),
        ));
    }

    // Start the physical-input fence before the first slow capture or UIA
    // lookup. A user moving the mouse during preflight must win too. Explicit
    // background clicks never fall back to foreground delivery.
    let foreground = args.delivery != Some(ControlDelivery::Background)
        && !matches!(
            action,
            ControlAction::Highlight
                | ControlAction::Expand
                | ControlAction::Collapse
                | ControlAction::Invoke
                | ControlAction::SetValue
        );
    commit_tracker.result(commit_tracker.begin_input_watch(
        observed.snapshot.id,
        window_epoch,
        foreground,
    ))?;
    let mut first_patch = None;
    let (pre_action_hash, pre_action_signature) = if streaming_navigation {
        // Video can change every pixel between samples. Chords do not
        // depend on a pixel hit. Bind to the verified foreground identity.
        ("verified_foreground".into(), None)
    } else if current.minimized {
        if requires_captured_state {
            return Err(ControlFailure::pre_commit_as(
                PreCommitFailureKind::ObservationStale,
                invalid(
                "Target window is minimized. Use focus_window with a fresh list_windows observation to restore it, then capture it before acting.",
                ),
            ));
        }
        ("unavailable_before_restore".to_string(), None)
    } else {
        let pixels = before_control_commit_as(
            PreCommitFailureKind::CaptureFailed,
            capture_model_pixels(&current, None),
        )?;
        if !same_capture_surface(&current, &pixels.snapshot)
            || !modal_owner_matches(
                observed.snapshot.modal_owner.as_deref(),
                pixels.snapshot.modal_owner.as_deref(),
            )
        {
            return Err(ControlFailure::pre_commit_as(
                PreCommitFailureKind::ObservationStale,
                invalid("The window changed during preflight. Observe again before acting."),
            ));
        }
        let (hash, signature) = before_control_commit_as(
            PreCommitFailureKind::CaptureFailed,
            pre_action_evidence(&pixels.image, observed),
        )?;
        if desktop.is_some()
            && args.element_id.is_none()
            && matches!(
                action,
                ControlAction::Click | ControlAction::Drag | ControlAction::Scroll
            )
        {
            first_patch = Some(pixels);
        }
        (hash.to_hex().to_string(), Some(signature))
    };
    if let (Some(expected), Some(signature)) = (
        observed.screenshot_signature.as_ref(),
        pre_action_signature.as_ref(),
    ) {
        let screenshot_changed = !screenshot_signatures_match(expected, signature);
        if screenshot_changed
            && search_box.is_none()
            && observed_keyboard_focus(observed).is_none()
            && (action == ControlAction::Key
                || (action == ControlAction::TypeText && args.element_id.is_none()))
        {
            return Err(ControlFailure::pre_commit_as(
                PreCommitFailureKind::ObservationStale,
                invalid(
                "Desktop observation is stale because the target window changed materially. Observe it again before acting.",
                ),
            ));
        }
    }

    let coordinate_space =
        before_control_commit(CoordinateSpace::parse(args.coordinate_space.as_deref()))?;
    let mut point_control = None;
    if desktop.is_some() {
        // Recheck the desktop hit after approval, without activating it.
        let mut points = Vec::new();
        for (x, y) in [(args.x, args.y), (args.to_x, args.to_y)] {
            if x.is_some() || y.is_some() {
                points.push(before_control_commit(image_point(
                    x,
                    y,
                    coordinate_space,
                    observed,
                    &current,
                    "desktop",
                ))?);
            }
        }
        before_control_commit(check_fast_surface(
            &observed.snapshot,
            &points,
            streaming_navigation,
        ))?;
        // Fast proposals describe a visible control, not a required input
        // device. A foreground-only gesture or explicit background request
        // cannot opt into this fallback. The flag is internal to the camera.
        if let [point] = points.as_slice() {
            if action == ControlAction::Click
                && commit_tracker.mode.is_fast()
                && args.element_id.is_none()
                && args.button.as_deref().unwrap_or("left") == "left"
                && args.click_count.unwrap_or(1) == 1
                && args.modifiers.as_ref().is_none_or(Vec::is_empty)
                && observed
                    .screenshot_guard
                    .as_ref()
                    .is_some_and(|g| g.prefer_semantic)
            {
                before_control_commit_as(
                    PreCommitFailureKind::ObservationStale,
                    check_target_patches(observed, &current, [*point], first_patch.as_ref()),
                )?;
                point_control = probe::PointControl::at(&current, *point);
            }
        }
    }
    let mut route = "global_input";
    let mut delivery = "foreground";

    // Standard mode requires an explicit background element action.
    let mut effective_action = action;
    let menu_item = args.element_id.as_deref().and_then(|id| {
        observed
            .elements
            .iter()
            .find(|e| e.id == id && e.menu_target.is_some())
    });
    if action == ControlAction::Click && menu_item.is_none() && permits_semantic_click(args) {
        let element_id = args.element_id.as_deref().expect("semantic click target");
        let expected =
            before_control_commit(super::semantic_element(observed, element_id, "click"))?;
        let live = before_control_commit_as(
            PreCommitFailureKind::ObservationStale,
            resolve_live_element(&current, observed, expected),
        )?;
        if supports_semantic_invoke(&live.element) {
            effective_action = ControlAction::Invoke;
        }
    }
    if args.delivery == Some(ControlDelivery::Background)
        && effective_action == ControlAction::Click
    {
        return Err(ControlFailure::pre_commit_as(PreCommitFailureKind::Refused,
            invalid("The target has no usable background invocation pattern. No foreground input was sent.")));
    }

    if !modal_owner_matches(
        observed.snapshot.modal_owner.as_deref(),
        observed_modal_owner(&current).as_deref(),
    ) {
        return Err(ControlFailure::pre_commit_as(
            PreCommitFailureKind::ObservationStale,
            invalid("The observed modal owner relationship changed before input. Capture again."),
        ));
    }

    if observed.snapshot.modal_owner.is_some() {
        let _ = commit_tracker.modal_target.set(observed.snapshot.clone());
    }
    let owner_was_enabled = unsafe { IsWindowEnabled(hwnd(current.id)) }.as_bool();
    let was_focused = current.focused;
    let mut status = StatusGuard::begin(current.id, commit_tracker.session_stopped.clone());
    commit_tracker.result(commit_tracker.ensure_running())?;
    use crate::observed_interaction::RequestedCondition;
    let mut condition = RequestedCondition::NotRequested;
    let mut guide_dismissed = false;
    // An element click may have become a semantic Invoke. Only the actual
    // native pointer path should require a mouse batch.
    if args.element_id.is_some() {
        *commit_tracker
            .pointer
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = pointer::Dispatch::new(effective_action, args);
    }
    let summary = match effective_action {
        ControlAction::Highlight => {
            guide_dismissed = highlight_window(
                args,
                observed,
                &current,
                coordinate_space,
                &status,
                commit_tracker,
            )?;
            route = "window_highlight";
            delivery = "overlay";
            condition = RequestedCondition::Matched;
            let style = args.highlight_style.unwrap_or_default().label();
            if guide_dismissed {
                format!("The user cleared the {style}. No input was sent. Do not show it again unless the user asks.")
            } else {
                format!(
                    "Displayed a temporary {style} in window {}. No input was sent.",
                    current.id
                )
            }
        }
        ControlAction::FocusWindow => {
            route = "window_focus";
            commit_tracker.result_as(
                PreCommitFailureKind::FocusUnavailable,
                focus_window(&current, commit_tracker, true),
            )?;
            current = commit_tracker.result(current_window(&current))?.1;
            format!("Requested focus for window {}.", current.id)
        }
        ControlAction::Invoke => {
            delivery = "background";
            let element_id = args.element_id.as_deref().expect("validated element_id");
            let expected =
                before_control_commit(super::semantic_element(observed, element_id, "invoke"))?;
            let live = before_control_commit_as(
                PreCommitFailureKind::ObservationStale,
                resolve_live_element(&current, observed, expected),
            )?;
            commit_tracker.result(commit_tracker.ensure_running())?;
            show_element_feedback(
                &mut status,
                &current,
                Some(&live.snapshot),
                PointerGlyph::Click,
            );
            route = if action == ControlAction::Click {
                // A background click retains single-click semantics even
                // when the provider also advertises a different default verb.
                let pattern =
                    click::Pattern::bind(&live.automation, &live.element, &live.snapshot, &current)
                        .ok_or_else(|| {
                            ControlFailure::pre_commit_as(PreCommitFailureKind::Refused,
                        invalid("No unambiguous background click is available. No input was sent."))
                        })?;
                pattern.invoke(
                    &live.automation,
                    &live.element,
                    &current,
                    commit_tracker,
                    || {
                        let (_, now) = current_window(&current)?;
                        check_input_receiver(&now, false)?;
                        if !same_capture_surface(&current, &now)
                            || now.input_epoch != current.input_epoch
                        {
                            return Err(invalid("The background window changed. Observe again."));
                        }
                        let request = semantic_cache_request(&live.automation)?;
                        let refreshed = unsafe { live.element.BuildUpdatedCache(&request) }
                            .map_err(|e| platform_error("refresh background control", e))?;
                        let snapshot =
                            cached_element_snapshot(&refreshed, &now, now.width, now.height)
                                .ok_or_else(|| invalid("The background control disappeared."))?;
                        if !snapshot.enabled
                            || snapshot.password
                            || !semantic_identity_matches(&live.snapshot, &snapshot)
                            || !click::on_surface(&live.automation, &refreshed, &now)
                            || !click::Pattern::bind(&live.automation, &refreshed, &snapshot, &now)
                                .is_some_and(|next| pattern.same_receiver(&live.automation, &next))
                        {
                            return Err(invalid("The background control changed. Observe again."));
                        }
                        Ok(())
                    },
                )?
            } else {
                invoke_element(&live.element, &current, commit_tracker, || Ok(()))?
            };
            format!(
                "Invoked semantic element {element_id} in window {}.",
                current.id
            )
        }
        ControlAction::Expand | ControlAction::Collapse => {
            delivery = "background";
            let id = args.element_id.as_deref().expect("validated element id");
            let expected =
                before_control_commit(super::semantic_element(observed, id, action.label()))?;
            let live = commit_tracker.result_as(
                PreCommitFailureKind::ObservationStale,
                resolve_live_element(&current, observed, expected),
            )?;
            let pattern = commit_tracker.result(
                unsafe {
                    live.element
                        .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                            UIA_ExpandCollapsePatternId,
                        )
                }
                .map_err(|e| platform_error("resolve expand/collapse pattern", e)),
            )?;
            let expand = action == ControlAction::Expand;
            let desired = if expand {
                ExpandCollapseState_Expanded
            } else {
                ExpandCollapseState_Collapsed
            };
            let state = || {
                unsafe { pattern.CurrentExpandCollapseState() }
                    .map_err(|e| platform_error("read expansion state", e))
            };
            let before = commit_tracker.result(state())?;
            if before == ExpandCollapseState_LeafNode {
                return Err(
                    commit_tracker.failure(invalid("The control has no expandable children."))
                );
            }
            route = if expand {
                "expand_pattern"
            } else {
                "collapse_pattern"
            };
            if before != desired {
                show_element_feedback(
                    &mut status,
                    &current,
                    Some(&live.snapshot),
                    PointerGlyph::Click,
                );
                commit_tracker.result(commit_tracker.mark())?;
                commit_tracker.delivered(
                    unsafe {
                        if expand {
                            pattern.Expand()
                        } else {
                            pattern.Collapse()
                        }
                    }
                    .map_err(|e| platform_error("set expansion state", e)),
                )?;
            }
            let deadline = Instant::now() + Duration::from_millis(800);
            condition = loop {
                commit_tracker.result(commit_tracker.ensure_running())?;
                if state().ok() == Some(desired) {
                    break RequestedCondition::Matched;
                }
                if Instant::now() >= deadline {
                    break RequestedCondition::Pending;
                }
                thread::sleep(Duration::from_millis(25));
            };
            format!(
                "Requested {} on element {id} in window {}.",
                action.label(),
                current.id
            )
        }
        ControlAction::SetValue => {
            delivery = "background";
            let element_id = args.element_id.as_deref().expect("validated element_id");
            let expected =
                before_control_commit(super::semantic_element(observed, element_id, "set_value"))?;
            let live = before_control_commit_as(
                PreCommitFailureKind::ObservationStale,
                resolve_live_element(&current, observed, expected),
            )?;
            let text = args.text.as_deref().expect("validated text");
            show_element_feedback(
                &mut status,
                &current,
                Some(&live.snapshot),
                PointerGlyph::Text,
            );
            route = set_element_value(
                &live.element,
                &live.snapshot,
                &current,
                text,
                commit_tracker,
            )?;
            format!(
                "Set {} character(s) on semantic element {element_id} in window {}.",
                text.chars().count(),
                current.id
            )
        }
        ControlAction::MoveMouse => {
            commit_tracker.result_as(
                PreCommitFailureKind::FocusUnavailable,
                prepare_input(&current, commit_tracker),
            )?;
            let target = commit_tracker.result_as(
                PreCommitFailureKind::CoordinateTransform,
                resolve_pointer_target(
                    args.element_id.as_deref(),
                    args.x,
                    args.y,
                    coordinate_space,
                    observed,
                    &current,
                    "move_mouse",
                ),
            )?;
            commit_tracker.result_as(
                PreCommitFailureKind::ObservationStale,
                ensure_target_patches_fresh(observed, &current, [target.point]),
            )?;
            commit_tracker.result_as(
                PreCommitFailureKind::UserTakeover,
                ensure_pointer_receiver(&current, target.point),
            )?;
            commit_tracker.result_as(
                PreCommitFailureKind::TargetOccluded,
                ensure_point_targets_window(target.point, &current),
            )?;
            commit_tracker.result(commit_tracker.mark())?;
            commit_tracker.result(approach_pointer(
                target.point,
                &current,
                commit_tracker,
                "move mouse",
                None,
            ))?;
            commit_tracker.result_as(
                PreCommitFailureKind::TargetOccluded,
                ensure_point_targets_window(target.point, &current),
            )?;
            if let Some(live) = target.live.as_ref() {
                commit_tracker.result(ensure_point_matches_live_element(live, target.point))?;
            }
            status.show_target(target.point, false, PointerGlyph::Idle);
            format!("Moved the cursor inside window {}.", current.id)
        }
        ControlAction::Click if point_control.is_some() => {
            let hit = point_control.expect("verified UIA point");
            *commit_tracker
                .pointer
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = None;
            delivery = "background";
            // Once a provider is selected, a changed control, timeout or
            // ambiguous acknowledgment never triggers a second, physical click.
            route = hit.invoke(&current, observed, commit_tracker)?;
            format!("Invoked the visible control in window {}.", current.id)
        }
        ControlAction::Click if menu_item.is_some() => {
            let item = menu_item.expect("observed menu item");
            menus::click(
                &current,
                item,
                args.modifiers.as_deref().unwrap_or_default(),
                commit_tracker,
            )?;
            route = "menu_item_click";
            format!(
                "Clicked menu item {} belonging to window {}.",
                item.id, current.id
            )
        }
        ControlAction::Click => {
            commit_tracker.result_as(
                PreCommitFailureKind::FocusUnavailable,
                prepare_input(&current, commit_tracker),
            )?;
            let target = commit_tracker.result_as(
                PreCommitFailureKind::CoordinateTransform,
                resolve_pointer_target(
                    args.element_id.as_deref(),
                    args.x,
                    args.y,
                    coordinate_space,
                    observed,
                    &current,
                    "click",
                ),
            )?;
            let button = commit_tracker.result(mouse_button(args.button.as_deref()))?;
            let count = args.click_count.unwrap_or(1);
            commit_tracker.result_as(
                PreCommitFailureKind::ObservationStale,
                check_target_patches(observed, &current, [target.point], first_patch.as_ref()),
            )?;
            commit_tracker.result_as(
                PreCommitFailureKind::UserTakeover,
                ensure_pointer_receiver(&current, target.point),
            )?;
            commit_tracker.result_as(
                PreCommitFailureKind::UserTakeover,
                ensure_mouse_button_not_physically_pressed(button),
            )?;
            commit_tracker.result_as(
                PreCommitFailureKind::TargetOccluded,
                ensure_point_targets_window(target.point, &current),
            )?;
            let pixel_receiver = target.live.is_none().then(|| window_at(target.point));
            let direct = pointer::direct_click(
                &current,
                desktop.is_some() && commit_tracker.mode.is_fast(),
                pixel_receiver.is_some(),
                count,
            );
            let arrival = if direct {
                // No physical move before the second strict patch check.
                // Persist the progress phase before taking those pixels.
                // The actual commit boundary remains inside send_checked_click.
                commit_tracker.progress(crate::observed_interaction::InteractionPhase::Committing);
                commit_tracker.result(pointer::stationary(commit_tracker))?
            } else {
                commit_tracker.result(commit_tracker.mark())?;
                commit_tracker.result(approach_pointer(
                    target.point,
                    &current,
                    commit_tracker,
                    "move mouse before click",
                    pixel_receiver,
                ))?
            };
            // The hotspot itself is reserved for the move/button batch.
            // Re-read the actual target after the approach before clicking.
            if !commit_tracker.mode.is_fast() {
                thread::sleep(INPUT_SETTLE);
            } else if pixel_receiver.is_none() {
                thread::sleep(Duration::from_millis(16));
            }
            if let Some(receiver) = pixel_receiver {
                commit_tracker.result_as(
                    PreCommitFailureKind::ObservationStale,
                    pointer::after_motion(
                        observed,
                        &current,
                        target.point,
                        receiver,
                        arrival,
                        first_patch.as_ref(),
                    ),
                )?;
                if window_at(target.point) != receiver {
                    return Err(commit_tracker.failure_as(PreCommitFailureKind::ObservationStale,
                        invalid("The receiving control changed during pointer movement. Observe again before clicking.")));
                }
            }
            commit_tracker.result(commit_tracker.ensure_running())?;
            commit_tracker.result_as(
                PreCommitFailureKind::UserTakeover,
                ensure_pointer_receiver(&current, target.point),
            )?;
            if target.live.is_some() {
                commit_tracker.result_as(
                    PreCommitFailureKind::UserTakeover,
                    ensure_cursor_at(target.point, "click preparation"),
                )?;
            }
            commit_tracker.result_as(
                PreCommitFailureKind::TargetOccluded,
                ensure_point_targets_window(target.point, &current),
            )?;
            if let Some(live) = target.live.as_ref() {
                commit_tracker.result(ensure_point_matches_live_element(live, target.point))?;
            }
            let limit = Duration::from_millis(u64::from(unsafe {
                windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime()
            }));
            let mut previous_press: Option<Instant> = None;
            for index in 0..count {
                commit_tracker.result(commit_tracker.ensure_running())?;
                if let Err(error) = ensure_mouse_button_not_physically_pressed(button) {
                    if index > 0 {
                        return Err(ControlFailure::effect_may_have_occurred(
                            CoreError::Internal(format!(
                            "User mouse input appeared after a partial multi-click; action effect is uncertain: {error}"
                        ))));
                    }
                    return Err(ControlFailure::effect_may_have_occurred(error));
                }
                if let Err(error) = ensure_point_targets_window(target.point, &current) {
                    if index > 0 {
                        return Err(ControlFailure::effect_may_have_occurred(
                            CoreError::Internal(format!(
                            "Another surface appeared after a partial multi-click; action effect is uncertain: {error}"
                        ))));
                    }
                    return Err(ControlFailure::effect_may_have_occurred(error));
                }
                // A move handler can acquire capture without changing pixels
                // or WindowFromPoint. Check again just before each press.
                if desktop.is_some() {
                    commit_tracker.result(check_input_queue(&current, true))?;
                }
                let sent_at = commit_tracker.result(send_checked_click(
                    button,
                    Some(target.point),
                    args.modifiers.as_deref().unwrap_or_default(),
                    commit_tracker,
                    || {
                        if form_field.is_some_and(|field| !field.matches(target.point, false, "")) {
                            return Err(invalid(
                                "The verified blank editor changed. Click withheld.",
                            ));
                        }
                        ensure_cursor_at(
                            if index == 0 { arrival.at } else { target.point },
                            "click dispatch",
                        )?;
                        ensure_pointer_receiver(&current, target.point)?;
                        if desktop.is_some() {
                            check_input_queue(&current, true)?;
                        }
                        if direct {
                            if arrival.foreground != unsafe { GetForegroundWindow() }
                                || arrival.epoch != crate::tools::computer_input::physical_epoch()
                                || !desktop.is_some_and(|mapping| mapping.current())
                            {
                                return Err(invalid(
                                    "Focus, display or input changed before click.",
                                ));
                            }
                            for button in
                                [MouseButton::Left, MouseButton::Right, MouseButton::Middle]
                            {
                                ensure_mouse_button_not_physically_pressed(button)?;
                            }
                        }
                        if pixel_receiver
                            .is_some_and(|r| r.0.is_null() || window_at(target.point) != r)
                        {
                            return Err(invalid(
                                "The native click receiver changed. Do not replay.",
                            ));
                        }
                        if previous_press.is_some_and(|last| last.elapsed() >= limit) {
                            return Err(invalid(
                                "The multi-click interval expired after a press. Do not replay.",
                            ));
                        }
                        Ok(())
                    },
                ))?;
                previous_press = Some(sent_at);
                commit_tracker.result_as(
                    PreCommitFailureKind::UserTakeover,
                    ensure_cursor_at(target.point, "click delivery"),
                )?;
                // Show the effect where Windows actually delivered the
                // gesture. A destination badge before the approach looks
                // like a second, stationary pointer.
                if index + 1 == count {
                    status.show_target(target.point, false, PointerGlyph::Click);
                }
                if index + 1 < count {
                    thread::sleep(pointer::multi_click_pause(limit));
                    commit_tracker.result_as(PreCommitFailureKind::UserTakeover, ensure_pointer_receiver(&current, target.point).map_err(|error| {
                        CoreError::Internal(format!(
                            "Focus changed after a partial multi-click; action effect is uncertain: {error}"
                        ))
                    }))?;
                    commit_tracker.result_as(PreCommitFailureKind::UserTakeover, ensure_cursor_at(target.point, "multi-click").map_err(|error| {
                        CoreError::Internal(format!(
                            "Cursor moved after a partial multi-click; action effect is uncertain: {error}"
                        ))
                    }))?;
                }
            }
            format!("Clicked {count} time(s) inside window {}.", current.id)
        }
        ControlAction::Drag => {
            commit_tracker.result_as(
                PreCommitFailureKind::FocusUnavailable,
                prepare_input(&current, commit_tracker),
            )?;
            let from = commit_tracker.result_as(
                PreCommitFailureKind::CoordinateTransform,
                resolve_pointer_target(
                    args.element_id.as_deref(),
                    args.x,
                    args.y,
                    coordinate_space,
                    observed,
                    &current,
                    "drag source",
                ),
            )?;
            let to = commit_tracker.result_as(
                PreCommitFailureKind::CoordinateTransform,
                resolve_pointer_target(
                    args.to_element_id.as_deref(),
                    args.to_x,
                    args.to_y,
                    coordinate_space,
                    observed,
                    &current,
                    "drag destination",
                ),
            )?;
            commit_tracker.result_as(
                PreCommitFailureKind::ObservationStale,
                check_target_patches(
                    observed,
                    &current,
                    [from.point, to.point].into_iter().chain(
                        observed
                            .screenshot_guard
                            .iter()
                            .flat_map(|g| g.route.iter().copied()),
                    ),
                    first_patch.as_ref(),
                ),
            )?;
            commit_tracker.result_as(
                PreCommitFailureKind::UserTakeover,
                ensure_pointer_receiver(&current, from.point),
            )?;
            commit_tracker.result(commit_tracker.mark())?;
            commit_tracker.result(approach_pointer(
                from.point,
                &current,
                commit_tracker,
                "move to drag start",
                None,
            ))?;
            thread::sleep(INPUT_SETTLE);
            let pixel_targets = [&from, &to]
                .into_iter()
                .filter(|target| target.live.is_none())
                .map(|target| target.point);
            commit_tracker.result_as(
                PreCommitFailureKind::ObservationStale,
                ensure_target_patches_fresh(observed, &current, pixel_targets),
            )?;
            if let Some(path) = observed
                .screenshot_guard
                .as_ref()
                .filter(|g| !g.route.is_empty())
            {
                for p in &path.route {
                    commit_tracker.result_as(
                        PreCommitFailureKind::TargetOccluded,
                        ensure_point_targets_window(*p, &current),
                    )?;
                }
            }
            status.show_target(from.point, false, PointerGlyph::Drag { held: true });
            commit_tracker.result(drag_mouse(
                [from.point, to.point],
                observed.screenshot_guard.as_ref(),
                &current,
                [from.live.as_ref(), to.live.as_ref()],
                args.modifiers.as_deref().unwrap_or_default(),
                args.drag_duration_ms.unwrap_or(400),
                commit_tracker,
            ))?;
            status.show_target(to.point, false, PointerGlyph::Drag { held: false });
            format!("Dragged inside window {}.", current.id)
        }
        ControlAction::Scroll => {
            commit_tracker.result_as(
                PreCommitFailureKind::FocusUnavailable,
                prepare_input(&current, commit_tracker),
            )?;
            let target = commit_tracker.result_as(
                PreCommitFailureKind::CoordinateTransform,
                resolve_pointer_target(
                    args.element_id.as_deref(),
                    args.x,
                    args.y,
                    coordinate_space,
                    observed,
                    &current,
                    "scroll",
                ),
            )?;
            let scroll_x = args.scroll_x.unwrap_or(0);
            let scroll_y = args.scroll_y.unwrap_or(0);
            commit_tracker.result_as(
                PreCommitFailureKind::ObservationStale,
                check_target_patches(observed, &current, [target.point], first_patch.as_ref()),
            )?;
            commit_tracker.result_as(
                PreCommitFailureKind::UserTakeover,
                ensure_scroll_receiver(&current, target.point),
            )?;
            let pixel_receiver = target.live.is_none().then(|| window_at(target.point));
            commit_tracker.result(commit_tracker.mark())?;
            let arrival = commit_tracker.result(approach_pointer(
                target.point,
                &current,
                commit_tracker,
                "move mouse before scroll",
                None,
            ))?;
            thread::sleep(if commit_tracker.mode.is_fast() {
                Duration::from_millis(16)
            } else {
                INPUT_SETTLE
            });
            if let Some(receiver) = pixel_receiver {
                commit_tracker.result_as(
                    PreCommitFailureKind::ObservationStale,
                    pointer::after_motion(
                        observed,
                        &current,
                        target.point,
                        receiver,
                        arrival,
                        first_patch.as_ref(),
                    ),
                )?;
            }
            commit_tracker.result(commit_tracker.ensure_running())?;
            commit_tracker.result_as(
                PreCommitFailureKind::UserTakeover,
                ensure_scroll_receiver(&current, target.point),
            )?;
            commit_tracker.result_as(
                PreCommitFailureKind::UserTakeover,
                ensure_cursor_at(target.point, "scroll preparation"),
            )?;
            commit_tracker.result_as(
                PreCommitFailureKind::TargetOccluded,
                ensure_point_targets_window(target.point, &current),
            )?;
            if let Some(live) = target.live.as_ref() {
                commit_tracker.result(ensure_point_matches_live_element(live, target.point))?;
            }
            commit_tracker.result(commit_tracker.ensure_running())?;
            let check_wheel = || -> Result<(), CoreError> {
                ensure_scroll_receiver(&current, target.point)?;
                if desktop.is_some() {
                    check_input_queue(&current, true)?;
                }
                if pixel_receiver.is_some_and(|r| r.0.is_null() || window_at(target.point) != r) {
                    return Err(invalid(
                        "The native scroll receiver changed. Do not replay.",
                    ));
                }
                ensure_cursor_at(target.point, "wheel dispatch")
            };
            if scroll_y != 0 {
                if desktop.is_some() {
                    commit_tracker.result(check_input_queue(&current, true))?;
                }
                commit_tracker.result(commit_tracker.mark())?;
                commit_tracker.result(check_wheel())?;
                commit_tracker.result(send_scroll_steps(false, scroll_y, commit_tracker))?;
            }
            if scroll_x != 0 {
                commit_tracker.result(commit_tracker.ensure_running())?;
                if scroll_y != 0 {
                    commit_tracker.result_as(PreCommitFailureKind::UserTakeover, ensure_scroll_receiver(&current, target.point).map_err(|error| {
                        CoreError::Internal(format!(
                            "Focus changed after partial scrolling; action effect is uncertain: {error}"
                        ))
                    }))?;
                    commit_tracker.result_as(PreCommitFailureKind::UserTakeover, ensure_cursor_at(target.point, "horizontal scroll").map_err(|error| {
                        CoreError::Internal(format!(
                            "Cursor moved after partial scrolling; action effect is uncertain: {error}"
                        ))
                    }))?;
                    commit_tracker.result_as(PreCommitFailureKind::TargetOccluded, ensure_point_targets_window(target.point, &current).map_err(|error| {
                        CoreError::Internal(format!(
                            "Another surface appeared after partial scrolling; action effect is uncertain: {error}"
                        ))
                    }))?;
                    if let Some(live) = target.live.as_ref() {
                        commit_tracker.result(ensure_point_matches_live_element(live, target.point).map_err(|error| {
                            CoreError::Internal(format!(
                                "The semantic scroll target changed after partial scrolling; action effect is uncertain: {error}"
                            ))
                        }))?;
                    }
                }
                if desktop.is_some() {
                    commit_tracker.result(check_input_queue(&current, true))?;
                }
                commit_tracker.result(commit_tracker.mark())?;
                commit_tracker.result(check_wheel())?;
                commit_tracker.result(send_scroll_steps(true, scroll_x, commit_tracker))?;
            }
            status.show_target(
                target.point,
                false,
                PointerGlyph::Scroll(scroll_x, scroll_y),
            );
            format!("Scrolled inside window {}.", current.id)
        }
        ControlAction::TypeText => {
            commit_tracker.result_as(
                PreCommitFailureKind::FocusUnavailable,
                prepare_input(&current, commit_tracker),
            )?;
            if let Some(field) = search_box {
                if !field.matches(&current) {
                    return Err(commit_tracker.failure_as(
                        PreCommitFailureKind::ObservationStale,
                        invalid("Windows Search focus or geometry changed. No text sent."),
                    ));
                }
            } else if args.element_id.is_none() {
                commit_tracker.result_as(
                    PreCommitFailureKind::ObservationStale,
                    ensure_observation_fresh_after_focus(observed, &current),
                )?;
            } else {
                let (_, focused) = commit_tracker.result(current_window(&current))?;
                if !same_capture_surface(&observed.snapshot, &focused) {
                    return Err(commit_tracker.failure_as(PreCommitFailureKind::ObservationStale, invalid("The approved text target window moved or changed identity after focusing.")));
                }
            }
            commit_tracker.result_as(
                PreCommitFailureKind::UserTakeover,
                ensure_target_foreground(&current),
            )?;
            let targeted_element = if let Some(element_id) = args.element_id.as_deref() {
                let expected = commit_tracker.result(super::semantic_element(
                    observed,
                    element_id,
                    "type_text",
                ))?;
                let live =
                    commit_tracker.result(resolve_live_element(&current, observed, expected))?;
                let password = unsafe { live.element.CurrentIsPassword() }.map_err(|error| {
                    platform_error("verify target password state before text input", error)
                });
                let password = commit_tracker.result(password)?;
                if live.snapshot.password || password.as_bool() {
                    return Err(commit_tracker.failure_as(
                        PreCommitFailureKind::Refused,
                        invalid("Password elements are protected from text input."),
                    ));
                }
                commit_tracker.result(commit_tracker.mark())?;
                commit_tracker.delivered(
                    unsafe { live.element.SetFocus() }
                        .map_err(|error| platform_error("focus semantic text target", error)),
                )?;
                thread::sleep(INPUT_SETTLE);
                Some(live)
            } else {
                None
            };
            commit_tracker.result_as(
                PreCommitFailureKind::Refused,
                ensure_safe_keyboard_focus(
                    &current,
                    false,
                    desktop.is_some() && args.element_id.is_none(),
                ),
            )?;
            let text = args.text.as_deref().expect("validated text");
            show_element_feedback(
                &mut status,
                &current,
                targeted_element
                    .as_ref()
                    .map(|live| &live.snapshot)
                    .or_else(|| observed.elements.iter().find(|e| e.focused && !e.password)),
                PointerGlyph::Text,
            );
            commit_tracker.result(commit_tracker.mark())?;
            commit_tracker.result(type_text_checked(
                text,
                &current,
                targeted_element.as_ref(),
                search_box,
                form_field,
                commit_tracker,
            ))?;
            drop(targeted_element);
            format!(
                "Typed {} character(s) into window {}.",
                text.chars().count(),
                current.id
            )
        }
        ControlAction::Key => {
            commit_tracker.result_as(
                PreCommitFailureKind::FocusUnavailable,
                prepare_input(&current, commit_tracker),
            )?;
            if !streaming_navigation {
                commit_tracker.result_as(
                    PreCommitFailureKind::ObservationStale,
                    ensure_observation_fresh_after_focus(observed, &current),
                )?;
            }
            commit_tracker.result_as(
                PreCommitFailureKind::UserTakeover,
                ensure_target_foreground(&current),
            )?;
            show_element_feedback(
                &mut status,
                &current,
                observed.elements.iter().find(|e| e.focused && !e.password),
                PointerGlyph::Key,
            );
            commit_tracker.result(send_key_steps(&current, args, form_field, commit_tracker))?;
            format!("Sent an approved key sequence to window {}.", current.id)
        }
    };

    if let Some(pointer) = commit_tracker
        .pointer
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
    {
        pointer.finish_path();
        if pointer.delivered() {
            commit_tracker.interaction.confirm_input_sent();
        }
    }
    let cursor_position = if delivery == "foreground" {
        cursor_position().ok()
    } else {
        None
    };
    commit_tracker.progress(crate::observed_interaction::InteractionPhase::Waiting);
    let settle_started = std::time::Instant::now();
    let deadline = settle_started + POST_ACTION_STATE_BUDGET;
    let mut last_snapshot = current.clone();
    let mut settled_pixels = None;
    let mut samples = PostActionSamples::default();
    let owner_became_disabled =
        || owner_was_enabled && !unsafe { IsWindowEnabled(hwnd(current.id)) }.as_bool();
    // A guide has no input effects. Fast overlays are capture-excluded, so
    // take a single fresh observation without waiting for an app response.
    while desktop.is_none()
        && action != ControlAction::Highlight
        && std::time::Instant::now() < deadline
    {
        commit_tracker.result(commit_tracker.ensure_running())?;
        if !unsafe { IsWindow(Some(hwnd(current.id))) }.as_bool() {
            break;
        }
        if owner_became_disabled() {
            if enabled_modal_child(&current).is_some() {
                break;
            }
            samples.invalidate();
        } else if let Ok(pixels) = capture_model_pixels(&last_snapshot, None) {
            if !same_capture_surface(&last_snapshot, &pixels.snapshot) {
                samples.invalidate();
            }
            last_snapshot = pixels.snapshot.clone();
            if samples.settled(
                super::frame_signature(&pixels.image),
                pre_action_signature.as_deref(),
                settle_started.elapsed(),
                args.expected_window_title
                    .as_ref()
                    .map(|title| *title == last_snapshot.title),
                commit_tracker.mode,
            ) {
                settled_pixels = Some(pixels);
                break;
            }
        } else {
            samples.invalidate();
        }
        thread::sleep(
            samples
                .interval(commit_tracker.mode)
                .min(deadline.saturating_duration_since(Instant::now())),
        );
    }

    commit_tracker.result(commit_tracker.ensure_running())?;
    // Live has exactly one compositor sampler. Readback comes from that
    // stream after delivery instead of another synchronous capture loop.
    let final_capture = if desktop.is_some() || owner_became_disabled() {
        None
    } else if let Some(pixels) =
        settled_pixels.filter(|_| final_capture_options.detail_region.is_none())
    {
        Some(observe_window_pixels(pixels, final_capture_options))
    } else {
        Some(capture_window(&last_snapshot, final_capture_options))
    };
    let (capture, observation_error, modal_child) = if owner_became_disabled() {
        let child = enabled_modal_child(&current).map(|target| ModalHandoff {
            target,
            observation_not_before_ms: observation_time_ms(),
        });
        let error = (child.is_none() && unsafe { IsWindow(Some(hwnd(current.id))) }.as_bool())
            .then(|| {
                "The source window was disabled. List windows to locate the active dialog.".into()
            });
        (None, error, child)
    } else {
        match final_capture {
            Some(Ok(capture)) => (Some(capture), None, None),
            Some(Err(error)) => (None, Some(error.to_string()), None),
            None => (
                None,
                Some("The active window changed during observation. Observe again.".into()),
                None,
            ),
        }
    };
    let window_condition = if action == ControlAction::FocusWindow {
        Some(capture.as_ref().is_some_and(|frame| frame.snapshot.focused))
    } else {
        args.expected_window_title.as_ref().map(|title| {
            capture
                .as_ref()
                .is_some_and(|frame| frame.snapshot.title == *title)
        })
    };
    if let Some(matched) = window_condition {
        condition = if matched {
            RequestedCondition::Matched
        } else {
            RequestedCondition::Pending
        };
    }
    let window_closed = capture.is_none() && !unsafe { IsWindow(Some(hwnd(current.id))).as_bool() };
    let (modal_owner_handoff, closed_modal_owner) = if window_closed {
        modal_destination_after_close(&observed.snapshot, deadline, commit_tracker)
    } else {
        (None, None)
    };
    commit_tracker.result(commit_tracker.ensure_running())?;
    let after_signature = capture
        .as_ref()
        .map(|capture| capture.signature.clone())
        .or(samples.latest);
    let difference = pre_action_signature
        .as_deref()
        .zip(after_signature.as_deref())
        .and_then(|(before, after)| screenshot_difference(before, after));
    // Keep transient probe differences for diagnostics. Only a final
    // observation, verified closure or modal handoff establishes evidence.
    let state_changed = window_closed
        || modal_child.is_some()
        || capture.as_ref().is_some_and(|frame| {
            frame.snapshot.title != observed.snapshot.title
                || frame.snapshot.focused != was_focused
                || difference.is_some_and(|difference| difference.materially_changed)
                || (frame.semantic_enabled
                    && frame.semantic_error.is_none()
                    && !observed.elements.is_empty()
                    && observed.elements != frame.elements)
        });
    let after_hash = capture
        .as_ref()
        .map(|capture| capture.screenshot_hash().to_hex().to_string());
    let effect = if guide_dismissed {
        "highlight_dismissed"
    } else if action == ControlAction::Highlight {
        "highlighted"
    } else if desktop.is_some() && !window_closed {
        "delivered_pending_visual_check"
    } else if modal_child.is_some() {
        "modal_child_handoff"
    } else if modal_owner_handoff.is_some() {
        "modal_owner_handoff"
    } else if window_closed {
        "window_closed"
    } else if state_changed {
        "observed_change"
    } else if capture.is_some()
        && commit_tracker.interaction.failure().delivery
            == crate::observed_interaction::InputDelivery::InputSent
    {
        "delivered_unverified"
    } else if capture.is_some() && difference.is_some() {
        "observed_unchanged"
    } else {
        "unverifiable"
    };
    Ok(ControlOutcome {
        summary,
        capture,
        observation_error,
        cursor_position,
        target_verified: true,
        state_changed,
        verification: VisualVerification {
            before_hash: pre_action_hash,
            after_hash,
            difference,
            stable_samples: samples.stable,
            sampled_frames: samples.captured,
            elapsed_ms: settle_started
                .elapsed()
                .as_millis()
                .min(u128::from(u64::MAX)) as u64,
        },
        route,
        delivery,
        effect,
        condition,
        window_closed,
        modal_owner_handoff,
        closed_modal_owner,
        modal_child,
    })
}

#[cfg(test)]
mod native_input_tests {
    #[test]
    fn fast_desktop_click_reserves_the_final_scaled_hover_region() {
        let target = (-1110, 530);
        assert_eq!(fast_click_approach(target, target, 1.0), target);
        assert_eq!(fast_click_approach((-1160, 530), target, 1.0), (-1134, 530));
        assert_eq!(fast_click_approach((-1160, 530), target, 1.5), (-1146, 530));
        assert_eq!(fast_click_approach((-1120, 530), target, 1.5), (-1120, 530));
        let before = fast_click_approach((800, -247), target, 1.25);
        let gap = f64::from(before.0 - target.0).hypot(f64::from(before.1 - target.1));
        assert!((29.0..=31.0).contains(&gap));
    }

    #[test]
    fn fast_desktop_preflight_reuses_one_surface_but_rejects_changed_patches() {
        use super::super::{monitors::DesktopMapping, ScreenMapping};
        let window: WindowSnapshot = serde_json::from_value(serde_json::json!({
            "id":44, "pid":7, "processStartedAt100ns":123, "executablePathHash":"fixture",
            "windowClass":"Editor", "sessionId":1, "appName":"Editor", "title":"Test",
            "x":-640, "y":0, "width":640, "height":360,
            "minimized":false, "maximized":false, "focused":true
        }))
        .unwrap();
        let view = ScreenMapping {
            x: -640,
            y: 0,
            width: 640,
            height: 360,
            image_width: 640,
            image_height: 360,
        };
        let image = RgbaImage::from_fn(640, 360, |x, y| {
            image::Rgba([x as u8, y as u8, (x ^ y) as u8, 255])
        });
        let mut observed = ObservedWindow::from_inventory(window.clone());
        let mut guard = super::super::frame_guard(&image);
        guard.desktop = Some(DesktopMapping {
            full: view,
            view,
            layered: false,
            topology: 0,
        });
        observed.screenshot_guard = Some(guard);
        let start = Instant::now();
        let (hash, signature) = pre_action_evidence(&image, &observed).unwrap();
        let elapsed = start.elapsed();
        let start = Instant::now();
        let encoded = encode_png(&image).unwrap();
        let reference = (
            blake3::hash(&encoded),
            super::super::frame_signature(&image),
        );
        eprintln!(
            "640x360 desktop evidence {:?}, encoded reference {:?}",
            elapsed,
            start.elapsed()
        );
        assert_eq!(hash, blake3::hash(image.as_raw()));
        assert_ne!(hash, reference.0);
        assert_eq!(signature, reference.1);
        let sample = |image| WindowPixels {
            started_at: Instant::now(),
            captured_at_ms: 0,
            snapshot: window.clone(),
            image,
            detail: None,
            native_dimensions: (640, 360),
            backend: "desktop_gdi",
        };
        let points = [(-550, 95), (-320, 180)];
        assert!(
            check_target_patches(&observed, &window, points, Some(&sample(image.clone()))).is_ok()
        );
        let mut changed = image;
        for y in 140..220 {
            for x in 280..360 {
                changed.put_pixel(x, y, image::Rgba([220, 0, 0, 255]));
            }
        }
        assert!(check_target_patches(&observed, &window, points, Some(&sample(changed))).is_err());
    }

    #[test]
    fn visual_navigation_has_media_and_tab_keys_but_never_bypasses_text_protection() {
        for chord in [
            "ctrl+t",
            "enter",
            "delete",
            "tab",
            "shift+tab",
            "backspace",
            "ctrl+w",
            "ctrl+shift+t",
            "ctrl+tab",
            "ctrl+l",
            "alt+left",
            "alt+tab",
            "media_play_pause",
        ] {
            assert!(super::navigation_chord(chord));
        }
        for chord in ["ctrl+v", "ctrl+x", "ctrl+c", "ctrl+enter", "win+r"] {
            assert!(!super::navigation_chord(chord));
        }
        let key = super::named_key("media_play_pause", Default::default(), &[]).unwrap();
        assert_eq!(key.0, 0xb3);
    }

    use super::*;

    #[test]
    fn fast_readback_requires_stable_fresh_frames_and_waits_for_the_requested_title() {
        use ComputerUseMode::{Fast, Standard};
        let mut samples = PostActionSamples::default();
        let sample = |samples: &mut PostActionSamples, level: u8, ms, title, mode| {
            samples.settled(
                vec![level; 12],
                Some(&[0; 12]),
                Duration::from_millis(ms),
                title,
                mode,
            )
        };
        assert!(!sample(&mut samples, 200, 1, None, Fast));
        assert!(samples.interval(Fast) < samples.interval(Standard));
        assert!(!sample(&mut samples, 201, 23, None, Fast));
        assert!(!sample(&mut samples, 201, 45, None, Fast));
        assert!(sample(&mut samples, 201, 67, None, Fast));
        assert_eq!(samples.interval(Fast), POST_ACTION_SAMPLE_INTERVAL);
        for mode in [Fast, Standard] {
            samples.invalidate();
            assert!(!sample(&mut samples, 0, 2, None, mode));
            assert!(!sample(&mut samples, 0, 62, None, mode));
            assert_eq!(sample(&mut samples, 0, 124, None, mode), mode.is_fast());
            assert!(sample(&mut samples, 0, 201, None, mode));
            assert!(!sample(&mut samples, 0, 250, Some(false), mode));
            samples.invalidate(); // dropped frame or title/geometry transition
            assert!(!sample(&mut samples, 0, 300, Some(true), mode));
            assert!(!sample(&mut samples, 0, 350, Some(true), mode));
            assert!(sample(&mut samples, 0, 400, Some(true), mode));
        }
    }

    #[test]
    fn fast_computer_use_reads_moving_video_without_waiting_out_the_deadline() {
        for mode in [ComputerUseMode::Standard, ComputerUseMode::Fast] {
            let mut samples = PostActionSamples::default();
            for (ms, level) in [(10, 60u8), (50, 130), (100, 210), (170, 60)] {
                let done = samples.settled(
                    vec![level; 12],
                    Some(&[0; 12]),
                    Duration::from_millis(ms),
                    None,
                    mode,
                );
                assert_eq!(done, mode.is_fast() && ms >= 160);
            }
            assert!(!samples.settled(
                vec![190; 12],
                Some(&[0; 12]),
                Duration::from_millis(200),
                Some(false),
                mode
            ));
            samples.invalidate();
            assert!(!samples.settled(
                vec![80; 12],
                Some(&[0; 12]),
                Duration::from_millis(250),
                None,
                mode
            ));
        }
    }

    #[test]
    fn text_context_requires_a_focused_editor_or_one_unambiguous_document() {
        let toolbar = (true, false, "button");
        let document = (false, false, "document");
        let editor = (true, false, "edit");
        let protected = (true, true, "edit");
        assert_eq!(
            text_context_target([toolbar, document].into_iter(), false),
            Some(1)
        );
        assert_eq!(
            text_context_target([toolbar, document].into_iter(), true),
            None
        );
        assert_eq!(
            text_context_target([document, toolbar, document].into_iter(), false),
            None
        );
        assert_eq!(
            text_context_target([document, protected].into_iter(), false),
            None
        );
        assert_eq!(
            text_context_target([document, editor, document].into_iter(), true),
            Some(1)
        );
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop; launches a disposable hover target and clicks it"]
    fn windows_coordinate_click_survives_its_own_hover_feedback() {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        struct Fixture(std::process::Child);
        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let script = r#"
$ErrorActionPreference = 'Stop'
$fixtureOwner = [System.Diagnostics.Process]::GetProcessById([int]$env:NEXA_POINTER_FIXTURE_OWNER)
if ($fixtureOwner.StartTime.ToFileTimeUtc() -ne [long]$env:NEXA_POINTER_FIXTURE_STARTED) { exit 2 }
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type 'using System.Runtime.InteropServices; public static class NativeDpi { [DllImport("user32.dll")] public static extern bool SetProcessDPIAware(); }'
[NativeDpi]::SetProcessDPIAware() | Out-Null
[System.Windows.Forms.Application]::EnableVisualStyles()
$form = [System.Windows.Forms.Form]::new()
$form.Text = 'Nexa hover-click fixture starting'
$form.ClientSize = [System.Drawing.Size]::new(420,240)
$form.StartPosition = 'CenterScreen'
$panel = [System.Windows.Forms.Panel]::new()
$panel.AccessibleName = 'Hover target'
$panel.Location = [System.Drawing.Point]::new(50,50)
$panel.Size = [System.Drawing.Size]::new(220,80)
$panel.BackColor = [System.Drawing.Color]::RoyalBlue
$panel.Add_MouseEnter({ $panel.BackColor = [System.Drawing.Color]::Gold })
$panel.Add_MouseLeave({ $panel.BackColor = [System.Drawing.Color]::RoyalBlue })
$panel.Add_MouseDown({ param($sender, $event)
    $screen = $sender.PointToScreen($event.Location)
    [IO.File]::WriteAllText($env:NEXA_POINTER_FIXTURE_POINT, "$($screen.X),$($screen.Y)")
})
$panel.Add_Click({ $form.Text = 'Nexa hover-click fixture CLICKED'; $panel.BackColor = [System.Drawing.Color]::LimeGreen })
$form.Controls.Add($panel)
$button = [System.Windows.Forms.Button]::new()
$button.Text = 'Element target'
$button.Location = [System.Drawing.Point]::new(275,150)
$button.Size = [System.Drawing.Size]::new(125,55)
$button.Add_Click({ $form.Text = 'Nexa element fixture CLICKED' })
$form.Controls.Add($button)
$form.Add_Shown({
    $form.TopMost = $true
    $form.Activate()
    $form.Text = 'Nexa hover-click fixture'
})
# A native crash cannot run the test's Drop impl. Close only this form
# when the exact process which created it has exited, even on PID reuse.
$ownerCheck = [System.Windows.Forms.Timer]::new()
$ownerCheck.Interval = 500
$ownerCheck.Add_Tick({ if ($fixtureOwner.HasExited) { $ownerCheck.Stop(); $form.Close() } })
$ownerCheck.Start()
[System.Windows.Forms.Application]::Run($form)
$ownerCheck.Dispose()
$fixtureOwner.Dispose()
"#;
        let evidence = tempfile::tempdir().unwrap();
        let received = evidence.path().join("button-down.txt");
        let owner = std::process::id();
        let (started, ..) = process_identity(owner).unwrap();
        let fixture = Fixture(
            Command::new("powershell.exe")
                // CREATE_NO_WINDOW hides the shell; the disposable test form must
                // remain visible for real Windows capture/input acceptance.
                .args(["-NoProfile", "-STA", "-Command", script])
                .env("NEXA_POINTER_FIXTURE_POINT", &received)
                .env("NEXA_POINTER_FIXTURE_OWNER", owner.to_string())
                .env("NEXA_POINTER_FIXTURE_STARTED", started.to_string())
                .creation_flags(0x08000000)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("launch disposable native target"),
        );
        let deadline = Instant::now() + Duration::from_secs(15);
        let target = loop {
            if let Some(target) = list_windows().unwrap().into_iter().find(|window| {
                window.pid == fixture.0.id() && window.title == "Nexa hover-click fixture"
            }) {
                break target;
            }
            assert!(
                Instant::now() < deadline,
                "native hover fixture did not become visible"
            );
            thread::sleep(Duration::from_millis(50));
        };
        let setup = ControlCommitTracker::default();
        let _pixels = PhysicalPixels::enter().unwrap();
        if unsafe { GetForegroundWindow() } != hwnd(target.id) {
            // A background test runner cannot necessarily activate its child
            // on Windows. Click only the verified blank surface of our own
            // disposable form before exercising the production focus guard.
            let mut blank = windows::Win32::Foundation::POINT { x: 12, y: 220 };
            assert!(unsafe {
                windows::Win32::Graphics::Gdi::ClientToScreen(hwnd(target.id), &mut blank)
            }
            .as_bool());
            let blank = (blank.x, blank.y);
            activate_visible_fixture(&target, fixture.0.id(), blank).unwrap();
            thread::sleep(INPUT_SETTLE);
        }
        focus_window(&target, &setup, true).unwrap();
        let (_, target) = current_window(&target).unwrap();
        let mut point = windows::Win32::Foundation::POINT { x: 160, y: 90 };
        assert!(unsafe {
            windows::Win32::Graphics::Gdi::ClientToScreen(hwnd(target.id), &mut point)
        }
        .as_bool());
        move_cursor_frame(
            (target.x + 20, target.y + target.height as i32 - 20),
            "fixture setup",
            &setup,
        )
        .unwrap();
        thread::sleep(Duration::from_millis(100));
        let capture = capture_window(&target, CaptureOptions::pixels_only()).unwrap();
        let observed = ObservedWindow::from_capture(&capture);
        let mut pixels = image::load_from_memory(&capture.png).unwrap().to_rgba8();
        let hash = blake3::hash(&capture.png);
        assert_eq!(
            pre_action_evidence(&pixels, &observed).unwrap(),
            (hash, capture.signature.clone())
        );
        pixels.get_pixel_mut(0, 0).0[0] ^= 1;
        assert_ne!(pre_action_evidence(&pixels, &observed).unwrap().0, hash);
        let args: ControlArgs = serde_json::from_value(serde_json::json!({
            "action":"click", "observation_id":"native-fixture", "window_id":target.id,
            "point": {
                "x": f64::from(point.x-target.x) * f64::from(capture.image_width-1) / f64::from(target.width-1),
                "y": f64::from(point.y-target.y) * f64::from(capture.image_height-1) / f64::from(target.height-1),
            }
        })).unwrap();
        // Exercise the real single-use, journaled API before taking the same
        // path with a click. A highlight must leave the pointer and app alone.
        let mut token = super::super::remember_capture(None, &capture).unwrap();
        let db = crate::db::Database::open_memory().unwrap();
        let activities = crate::activity::ActivityRuntime::with_database(db.clone()).unwrap();
        let registry =
            crate::tools::ToolRegistry::new().with_computer_use_mode(ComputerUseMode::Fast);
        let original = cursor_position().unwrap();
        let focused = unsafe { GetForegroundWindow() };
        use crate::tools::Tool;
        let runtime = tokio::runtime::Runtime::new().unwrap();
        assert!(!super::super::dismiss_highlight());
        for style in ["ring", "box", "arrow"] {
            let mut request = serde_json::json!({
                "action":"highlight", "observation_id":token, "window_id":target.id,
                "include_elements":style=="ring"
            });
            if style != "ring" {
                request["highlight_style"] = style.into();
            }
            if style == "box" {
                request["guide_label"] = "Next step · 下一步".into();
                let previous = super::super::observed_window(None, &token, target.id).unwrap();
                let element = previous
                    .elements
                    .iter()
                    .find(|e| e.role == "button" && e.name == "Element target")
                    .unwrap();
                request["element_id"] = element.id.clone().into();
            } else {
                request["x"] = args.x.into();
                request["y"] = args.y.into();
            }
            let highlight = request.to_string();
            let mut call = crate::tools::ToolExecutionContext::new(style, &highlight, &db, &[])
                .with_activity_runtime(&activities);
            call.tool_registry = Some(&registry);
            // Clear the middle guide through the same user command. An
            // expired dismissal must never affect the next request.
            let clear = (style == "box").then(|| {
                thread::spawn(|| {
                    let deadline = Instant::now() + Duration::from_secs(16);
                    while Instant::now() < deadline {
                        if super::super::dismiss_highlight() {
                            return true;
                        }
                        thread::sleep(Duration::from_millis(100));
                    }
                    false
                })
            });
            let guided = runtime
                .block_on(super::super::ComputerControlTool.execute(call))
                .unwrap();
            if let Some(worker) = clear {
                assert!(worker.join().unwrap());
            }
            assert!(!guided.is_error, "{style} guide: {}", guided.content);
            let receipt = guided.output_channels().data.unwrap();
            assert_eq!(
                receipt["effect"],
                if style == "box" {
                    "highlight_dismissed"
                } else {
                    "highlighted"
                }
            );
            assert_eq!(receipt["interaction"]["condition"], "matched");
            assert_eq!(receipt["inputDelivered"], false);
            assert_eq!(receipt["interaction"]["observationConsumed"], true);
            assert!(!super::super::dismiss_highlight());
            assert_eq!(cursor_position().unwrap(), original);
            assert_eq!(unsafe { GetForegroundWindow() }, focused);
            assert!(!received.exists());
            assert!(super::super::claim_observed_window(None, &token, target.id).is_err());
            token = receipt["observationId"].as_str().unwrap().to_owned();
        }
        let observed = super::super::claim_observed_window(None, &token, target.id).unwrap();
        let tracker = ControlCommitTracker {
            mode: ComputerUseMode::Fast,
            ..Default::default()
        };
        let outcome = control_window(
            ControlAction::Click,
            &args,
            &observed,
            CaptureOptions::pixels_only(),
            &tracker,
        );
        let (_, after) = current_window(&target).unwrap();
        if let Ok(directory) = std::env::var("NEXA_NATIVE_EVIDENCE_DIR") {
            let directory = std::path::PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::write(directory.join("hover-click-before.png"), &capture.png).unwrap();
            let after_capture = capture_window(&after, CaptureOptions::pixels_only()).unwrap();
            std::fs::write(directory.join("hover-click-after.png"), &after_capture.png).unwrap();
            std::fs::write(
                directory.join("hover-click-result.json"),
                serde_json::to_vec_pretty(&serde_json::json!({
                    "clicked": after.title.ends_with("CLICKED"), "outcomeOk":outcome.is_ok(),
                    "failure": outcome.as_ref().err().map(|failure| format!("{failure:?}")),
                    "rawDispatchTracker":tracker.interaction.failure(), "windowId":target.id,
                    "observedEffect":outcome.as_ref().ok().map(|outcome| outcome.effect),
                    "postActionCapturePresent":outcome.as_ref().ok().is_some_and(|outcome| outcome.capture.is_some()),
                    "targetVerified":outcome.as_ref().ok().is_some_and(|outcome| outcome.target_verified),
                    "scope":"Native control_window fixture; raw dispatch tracker is not the finalized public Tool API receipt. Click handler title/color provides independent effect evidence; no business-goal acceptance is claimed.",
                }))
                .unwrap(),
            )
            .unwrap();
        }
        assert!(
            outcome.is_ok(),
            "native coordinate click failed: {:?}",
            outcome.err()
        );
        assert!(
            after.title.ends_with("CLICKED"),
            "the real window did not receive its click"
        );
        let (x, y) = cursor_position().unwrap();
        assert!((x - point.x).abs() <= 1 && (y - point.y).abs() <= 1);
        let event = std::fs::read_to_string(&received).unwrap();
        let (event_x, event_y) = event.split_once(',').unwrap();
        let (event_x, event_y) = (
            event_x.parse::<i32>().unwrap(),
            event_y.parse::<i32>().unwrap(),
        );
        assert!(event_x.abs_diff(point.x) <= 1 && event_y.abs_diff(point.y) <= 1);
        eprintln!("Win32 physical pixels: target=({}, {}), OS pointer=({x}, {y}), MouseDown=({event_x}, {event_y})", point.x, point.y);

        // Repeat on the same physical target with an actual non-activating
        // Stop surface initially covering the hotspot. Feed the desktop
        // transform, not the window image, through the full input worker.
        {
            // The first press changes the hover color. Start both trials
            // outside the panel and sample only once MouseLeave has settled.
            move_cursor_frame(
                (target.x + 20, target.y + target.height as i32 - 20),
                "overlay fixture setup",
                &ControlCommitTracker::default(),
            )
            .unwrap();
            thread::sleep(Duration::from_millis(100));
            let _overlay =
                crate::tools::computer_pointer_feedback::test_stop_overlay((point.x, point.y));
            let frame = super::super::monitors::capture_desktop().unwrap();
            let view = frame.mapping();
            let screen_x = ((point.x - view.x) as f64 * f64::from(view.image_width)
                / f64::from(view.width))
            .floor();
            let screen_y = ((point.y - view.y) as f64 * f64::from(view.image_height)
                / f64::from(view.height))
            .floor();
            let expected = view.project(screen_x, screen_y, &after).unwrap();
            let mut fresh = capture_window(&after, CaptureOptions::pixels_only()).unwrap();
            fresh.screen = Some(super::super::ScreenContext {
                mapping: view,
                jpeg: frame.jpeg,
            });
            let observed = ObservedWindow::from_capture(&fresh);
            let args: ControlArgs = serde_json::from_value(serde_json::json!({
                "action":"click","observation_id":"native-screen-fixture","window_id":target.id,
                "approval_scope":"window_screen_session","coordinate_space":"desktop_pixels",
                "x":screen_x,"y":screen_y,
            }))
            .unwrap();
            std::fs::write(&received, "").unwrap();
            control_window(
                ControlAction::Click,
                &args,
                &observed,
                CaptureOptions::pixels_only(),
                &ControlCommitTracker::default(),
            )
            .expect("desktop click under Stop surface");
            let tapped = std::fs::read_to_string(&received).unwrap();
            let cursor = cursor_position().unwrap();
            eprintln!("Overlay on: expected={expected:?}, OS cursor={cursor:?}, actual MouseDown={tapped}");
            assert_eq!(cursor, expected);
            assert_eq!(tapped, format!("{},{}", expected.0, expected.1));
        }

        let tree = capture_window(&after, CaptureOptions::from_control(&args).unwrap()).unwrap();
        let button = tree
            .elements
            .iter()
            .find(|e| e.role == "button" && e.name == "Element target")
            .expect("fixture button is in the accessibility tree");
        let element_args: ControlArgs = serde_json::from_value(serde_json::json!({
            "action":"click", "delivery":"auto", "observation_id":"native-element-fixture",
            "window_id":target.id, "element_id":button.id,
        }))
        .unwrap();
        let observed = ObservedWindow::from_capture(&tree);
        // The Stop surface can cover an element just as it can a raw pixel.
        // Its owner must move it before UIA's first ElementFromPoint check.
        let bounds = button.screen_bounds;
        let _overlay = crate::tools::computer_pointer_feedback::test_stop_overlay((
            bounds.x + (bounds.width / 2) as i32,
            bounds.y + (bounds.height / 2) as i32,
        ));
        let outcome = control_window(
            ControlAction::Click,
            &element_args,
            &observed,
            CaptureOptions::pixels_only(),
            &ControlCommitTracker {
                mode: ComputerUseMode::Fast,
                ..Default::default()
            },
        )
        .expect("element click with the system cursor");
        assert_ne!(outcome.delivery, "background");
        assert_eq!(outcome.effect, "observed_change");
        assert_eq!(
            current_window(&target).unwrap().1.title,
            "Nexa element fixture CLICKED"
        );
        let (x, y) = cursor_position().unwrap();
        let mut client = windows::Win32::Foundation::POINT { x, y };
        assert!(unsafe {
            windows::Win32::Graphics::Gdi::ScreenToClient(hwnd(target.id), &mut client)
        }
        .as_bool());
        assert!(
            (275..400).contains(&client.x) && (150..205).contains(&client.y),
            "system cursor must be inside the button, got ({}, {})",
            client.x,
            client.y
        );
    }

    /// A real host-process window with its own message pump, matching the
    /// separation between Nexa's UI thread and the blocking observation worker.
    struct HostWindowFixture {
        id: u64,
        worker: Option<std::thread::JoinHandle<()>>,
    }

    impl HostWindowFixture {
        fn new(background: u32) -> Self {
            use windows::core::{w, PCWSTR};
            use windows::Win32::Foundation::{COLORREF, HINSTANCE, LPARAM, LRESULT, WPARAM};
            use windows::Win32::Graphics::Gdi::CreateSolidBrush;
            use windows::Win32::System::LibraryLoader::GetModuleHandleW;
            use windows::Win32::UI::WindowsAndMessaging::*;

            unsafe extern "system" fn window_proc(
                window: HWND,
                message: u32,
                wparam: WPARAM,
                lparam: LPARAM,
            ) -> LRESULT {
                if message == WM_APP + 17 {
                    // Change most of the captured pixels after the real UIA
                    // projection was read, without changing target identity.
                    unsafe {
                        let _ = CreateWindowExW(
                            WINDOW_EX_STYLE::default(),
                            w!("STATIC"),
                            w!(""),
                            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(4 /* SS_BLACKRECT */),
                            0,
                            54,
                            620,
                            240,
                            Some(window),
                            None,
                            None,
                            None,
                        );
                    }
                    return LRESULT(0);
                }
                if message == WM_DESTROY {
                    unsafe { PostQuitMessage(0) };
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(window, message, wparam, lparam) }
            }

            let (ready, received) = mpsc::sync_channel(1);
            let worker = thread::spawn(move || {
                let _physical_pixels = PhysicalPixels::enter().unwrap();
                let class: Vec<u16> = format!("NexaHostObserve{}", uuid::Uuid::new_v4().simple())
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                let instance = HINSTANCE(unsafe { GetModuleHandleW(None) }.unwrap().0);
                let registration = WNDCLASSW {
                    lpfnWndProc: Some(window_proc),
                    lpszClassName: PCWSTR(class.as_ptr()),
                    hInstance: instance,
                    // System frame and background colors can both vary with
                    // the user's theme. The class owns this fixed brush.
                    hbrBackground: unsafe { CreateSolidBrush(COLORREF(background)) },
                    ..Default::default()
                };
                assert_ne!(unsafe { RegisterClassW(&registration) }, 0);
                let window = unsafe {
                    CreateWindowExW(
                        WINDOW_EX_STYLE::default(),
                        PCWSTR(class.as_ptr()),
                        w!("Nexa same-process observation fixture"),
                        WS_OVERLAPPEDWINDOW,
                        CW_USEDEFAULT,
                        CW_USEDEFAULT,
                        640,
                        330,
                        None,
                        None,
                        Some(instance),
                        None,
                    )
                }
                .unwrap();
                unsafe {
                    CreateWindowExW(
                        WINDOW_EX_STYLE::default(),
                        w!("BUTTON"),
                        w!("Host semantic evidence"),
                        WS_CHILD | WS_VISIBLE,
                        24,
                        12,
                        250,
                        30,
                        Some(window),
                        None,
                        None,
                        None,
                    )
                    .unwrap();
                    let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
                }
                ready.send(window.0 as usize as u64).unwrap();
                let mut message = MSG::default();
                while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
                    let _ = unsafe { TranslateMessage(&message) };
                    unsafe { DispatchMessageW(&message) };
                }
                let _ = unsafe { UnregisterClassW(PCWSTR(class.as_ptr()), Some(instance)) };
            });
            Self {
                id: received.recv_timeout(Duration::from_secs(5)).unwrap(),
                worker: Some(worker),
            }
        }
    }

    impl Drop for HostWindowFixture {
        fn drop(&mut self) {
            use windows::Win32::Foundation::{LPARAM, WPARAM};
            use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
            let _ = unsafe { PostMessageW(Some(hwnd(self.id)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            if let Some(worker) = self.worker.take() {
                let deadline = Instant::now() + Duration::from_secs(2);
                while !worker.is_finished() && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(10));
                }
                if worker.is_finished() {
                    let _ = worker.join();
                } else if !thread::panicking() {
                    panic!("host fixture message loop did not stop within two seconds");
                }
            }
        }
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop, captures a local fixture without input"]
    fn fast_desktop_action_rechecks_the_same_scaled_surface_without_wgc() {
        let fixture = HostWindowFixture::new(0x225588);
        let target = fast_surfaces()
            .unwrap()
            .into_iter()
            .find(|w| w.id == fixture.id)
            .unwrap();
        let layout = super::super::monitors::desktop_mapping(None, false, false).unwrap();
        let _scope = capture::ActionScope::for_action(&target, true, Some(layout));
        for _ in 0..2 {
            let frame = capture_model_pixels(&target, None).unwrap();
            assert_eq!(frame.backend, "desktop_gdi");
            assert_eq!(frame.native_dimensions, (target.width, target.height));
            assert!(frame.snapshot.observation_only);
        }
    }

    #[test]
    #[ignore = "reads two isolated Windows fixtures concurrently without sending input"]
    fn windows_concurrent_window_observations_and_live_sharing_keep_their_own_pixels() {
        use base64::{engine::general_purpose::STANDARD, Engine};
        use windows::Win32::Graphics::Dwm::DwmFlush;
        let fixtures = [
            HostWindowFixture::new(0x000000),
            HostWindowFixture::new(0xffffff),
        ];
        unsafe { DwmFlush() }.unwrap();
        let windows = list_windows().unwrap();
        let [dark, light] = fixtures.each_ref().map(|fixture| {
            windows
                .iter()
                .find(|target| target.id == fixture.id && target.pid == std::process::id())
                .unwrap()
        });
        let check_center = |pixels: &[u8], expected: &WindowSnapshot| {
            let image = image::load_from_memory(pixels).unwrap().to_luma8();
            let value = image.get_pixel(image.width() / 2, image.height() / 2).0[0];
            assert!(
                if expected.id == dark.id {
                    value < 32
                } else {
                    value > 223
                },
                "wrong surface for {}: center={value}",
                expected.id
            );
        };
        // Start ordinary observations together, then alternate live JPEG
        // shares with scoped, accessibility-enriched tool reads.
        for round in 0..8 {
            let (first, second) = if round % 2 == 0 {
                (dark, light)
            } else {
                (light, dark)
            };
            let barrier = std::sync::Barrier::new(2);
            let options = CaptureOptions {
                include_elements: round >= 2,
                max_elements: 20,
                ..CaptureOptions::pixels_only()
            };
            let (primary, other) = thread::scope(|scope| {
                let peer = scope.spawn(|| {
                    let source = STANDARD.encode(serde_json::to_vec(second).unwrap());
                    barrier.wait();
                    if round < 2 {
                        return capture_window(second, CaptureOptions::pixels_only())
                            .unwrap()
                            .png;
                    }
                    let jpeg = capture_user_share_window(&source).unwrap();
                    STANDARD.decode(jpeg).unwrap()
                });
                barrier.wait();
                (
                    capture_window(first, options).unwrap(),
                    peer.join().unwrap(),
                )
            });
            assert_eq!(primary.snapshot.id, first.id);
            assert!(primary.snapshot.observation_only);
            check_center(&primary.png, first);
            check_center(&other, second);
        }
    }

    #[test]
    #[ignore = "requires a Windows desktop; reads text from isolated test editors"]
    fn windows_editor_ranges_distinguish_selection_pixels_and_passwords() {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        let script = r#"
Add-Type -AssemblyName PresentationFramework
$window = [Windows.Window]::new()
$window.Title = 'Nexa text range fixture'
$panel = [Windows.Controls.StackPanel]::new()
$editor = [Windows.Controls.TextBox]::new()
$editor.Text = 'First selected last'
$password = [Windows.Controls.PasswordBox]::new()
$password.Password = 'fixture password'
[void]$panel.Children.Add($editor)
[void]$panel.Children.Add($password)
$window.Content = $panel
$window.Width = 420
$window.Height = 160
$window.Add_ContentRendered({ $editor.Focus() | Out-Null; $editor.Select(6,8) })
$window.ShowDialog() | Out-Null
"#;
        struct Fixture(std::process::Child);
        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let fixture = Fixture(
            Command::new("powershell.exe")
                .args(["-NoProfile", "-STA", "-Command", script])
                .creation_flags(0x08000000)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let deadline = Instant::now() + Duration::from_secs(12);
        let options = CaptureOptions {
            detail_region: None,
            text_context: Some(TextRangeKind::Selection),
            include_elements: true,
            max_elements: 20,
            mode: CaptureMode::Raw,
        };
        let (target, selected) = loop {
            let window = list_windows()
                .unwrap()
                .into_iter()
                .find(|w| w.pid == fixture.0.id() && w.title == "Nexa text range fixture");
            if let Some(window) = window {
                if let Ok(capture) = capture_window(&window, options) {
                    if capture.elements.iter().any(|e| {
                        e.state
                            .text_ranges
                            .as_ref()
                            .is_some_and(|t| t.ranges == ["selected"])
                    }) {
                        break (window, capture);
                    }
                    assert!(
                        Instant::now() < deadline,
                        "selection not returned: {:?} {:?}",
                        capture.semantic_error,
                        capture
                            .elements
                            .iter()
                            .map(|e| (&e.role, e.focused, e.password, &e.state.text_ranges))
                            .collect::<Vec<_>>()
                    );
                }
            }
            assert!(
                Instant::now() < deadline,
                "native editor did not become observable"
            );
            thread::sleep(Duration::from_millis(80));
        };
        assert!(selected
            .elements
            .iter()
            .any(|e| e.password && e.state.text_ranges.is_none()));
        let visible = capture_window(
            &target,
            CaptureOptions {
                text_context: Some(TextRangeKind::Visible),
                ..options
            },
        )
        .unwrap();
        let text = visible
            .elements
            .iter()
            .find_map(|e| e.state.text_ranges.as_ref())
            .expect("visible range");
        assert!(!text.truncated);
        assert!(text.ranges.concat().contains("First selected last"));
        assert!(!serde_json::to_string(&visible.elements)
            .unwrap()
            .contains("fixture password"));
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop; captures a real same-process UIA window"]
    fn windows_same_process_host_observation_keeps_pixels_when_semantics_change() {
        use super::super::{remember_capture, wait_for_window_change, ComputerObserveTool};
        use crate::tools::{Tool, ToolExecutionContext};
        use windows::core::{w, PCWSTR};
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::Graphics::Dwm::DwmFlush;
        use windows::Win32::UI::WindowsAndMessaging::{
            FindWindowExW, SendMessageW, ShowWindow, SW_HIDE, SW_SHOWNA, WM_APP,
        };

        let fixture = HostWindowFixture::new(0xffffff);
        let target = list_windows()
            .unwrap()
            .into_iter()
            .find(|window| window.id == fixture.id)
            .expect("host window listed");
        assert_eq!(target.pid, std::process::id());
        assert!(target.observation_only);
        let options = CaptureOptions {
            detail_region: Some(super::super::DetailRegion {
                x: 5,
                y: 5,
                width: 55,
                height: 35,
            }),
            text_context: None,
            include_elements: true,
            max_elements: 120,
            mode: CaptureMode::SetOfMarks,
        };
        let stable = capture_window(&target, options).expect("same-process UIA capture");
        let (_, detail) = stable.detail.as_ref().expect("native detail requested");
        let detail = image::load_from_memory(detail).unwrap();
        assert_eq!((detail.width(), detail.height()), (55, 35));
        assert!(
            stable.semantic_error.is_none(),
            "{:?}",
            stable.semantic_error
        );
        assert!(stable
            .elements
            .iter()
            .any(|element| element.name == "Host semantic evidence"));

        let changed =
            capture_window_with_elements(&target, options, |window, width, height, limit| {
                let elements = collect_elements(window, width, height, limit)?;
                unsafe {
                    SendMessageW(
                        hwnd(fixture.id),
                        WM_APP + 17,
                        Some(WPARAM(0)),
                        Some(LPARAM(0)),
                    );
                    DwmFlush()
                        .map_err(|error| platform_error("flush host fixture change", error))?;
                }
                Ok(elements)
            })
            .expect("changing read-only host still returns its screenshot");
        assert!(!changed.png.is_empty());
        assert!(
            changed.elements.is_empty(),
            "stale UIA elements must be discarded"
        );
        assert!(changed
            .semantic_error
            .as_deref()
            .is_some_and(|error| error.contains("pixels changed")));
        assert!(changed.snapshot.observation_only);

        // The fixture's black rectangle disappears during the first enriched
        // read, then stays visible through the next probe and its readback.
        let patch =
            unsafe { FindWindowExW(Some(hwnd(fixture.id)), None, w!("STATIC"), PCWSTR::null()) }
                .expect("fixture paint surface");
        let mut visibility = [SW_SHOWNA, SW_HIDE, SW_SHOWNA, SW_SHOWNA].into_iter();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let waited = runtime
            .block_on(wait_for_window_change(
                &ObservedWindow::from_capture(&stable),
                Duration::from_secs(10),
                Duration::from_millis(50),
                options,
                |window, options, baseline| {
                    unsafe {
                        let _ = ShowWindow(patch, visibility.next().expect("unexpected capture"));
                        DwmFlush().unwrap();
                    }
                    std::future::ready(capture_for_wait(&window, options, baseline))
                },
            ))
            .unwrap();
        assert!(waited.changed);
        assert_eq!(waited.sampled_frames, 2);
        assert!(waited.capture.annotated_png.is_some());

        let token = remember_capture(None, &waited.capture).unwrap();
        drop(fixture);
        let args = serde_json::json!({
            "action": "wait_for_change", "observation_id": token, "window_id": target.id, "timeout_ms": 60_000
        }).to_string();
        let db = crate::db::Database::open_memory().unwrap();
        let closed = runtime
            .block_on(ComputerObserveTool.execute(ToolExecutionContext::new(
                "closed-window",
                &args,
                &db,
                &[],
            )))
            .unwrap();
        let receipt = closed.artifacts.unwrap();
        assert!(closed.is_error);
        assert_eq!(receipt["code"], "computer_target_gone");
        assert_eq!(receipt["sideEffect"], "not_started");
    }

    #[test]
    fn captured_frames_fit_the_model_image_dimension_envelope() {
        let image = RgbaImage::new(2_000, 1_000);
        let (_png, image_width, image_height, native_width, native_height) =
            resized_png(image).expect("bounded capture");

        assert_eq!(MAX_CAPTURE_EDGE, crate::media::MAX_LLM_IMAGE_DIMENSION);
        assert_eq!((native_width, native_height), (2_000, 1_000));
        assert_eq!(
            (image_width, image_height),
            (
                crate::media::MAX_LLM_IMAGE_DIMENSION,
                crate::media::MAX_LLM_IMAGE_DIMENSION / 2,
            )
        );
    }

    #[test]
    fn model_image_pixel_endpoints_map_to_native_window_endpoints() {
        let model_width = crate::media::MAX_LLM_IMAGE_DIMENSION;
        let model_height = model_width / 2;
        let current = WindowSnapshot {
            dpi: 144,
            input_epoch: Default::default(),
            id: 42,
            pid: 7,
            process_started_at_100ns: 123,
            executable_path_hash: "exe-hash".to_string(),
            window_class: "EditorWindow".to_string(),
            session_id: 1,
            app_name: "Editor".to_string(),
            title: "Document".to_string(),
            x: -2200,
            y: -200,
            width: model_width * 2,
            height: model_height * 2,
            minimized: false,
            maximized: false,
            focused: true,
            observation_only: false,
            layered_tool: false,
            modal_owner: None,
        };
        let mut rescaled = current.clone();
        rescaled.dpi = 96;
        assert!(!same_capture_surface(&current, &rescaled));
        let observed = ObservedWindow {
            screen_mapping: None,
            snapshot: current.clone(),
            image_width: Some(model_width),
            image_height: Some(model_height),
            native_image_width: Some(current.width),
            native_image_height: Some(current.height),
            detail_region: None,
            screenshot_signature: None,
            screenshot_guard: None,
            elements: Vec::new(),
        };

        let point = image_point(
            Some(f64::from(model_width - 1)),
            Some(f64::from(model_height - 1)),
            CoordinateSpace::CapturedImagePixels,
            &observed,
            &current,
            "click",
        )
        .expect("coordinate mapping");

        let mapped =
            |x, y, space| image_point(Some(x), Some(y), space, &observed, &current, "click");
        assert_eq!(
            mapped(1000.0, 1000.0, CoordinateSpace::Normalized(1000)).unwrap(),
            point
        );
        assert_eq!(
            mapped(230.0, 750.0, CoordinateSpace::Normalized(1000)).unwrap(),
            mapped(0.23, 0.75, CoordinateSpace::Normalized(1)).unwrap()
        );
        assert!(mapped(1001.0, 500.0, CoordinateSpace::Normalized(1000)).is_err());
        assert_eq!(
            mapped(12., 7., CoordinateSpace::CapturedImagePixels).unwrap(),
            (current.x + 25, current.y + 15)
        );
        assert!(mapped(12., 7., CoordinateSpace::DetailPixels).is_err());
        let mut cropped = observed;
        cropped.detail_region = Some(super::super::DetailRegion {
            x: 1190,
            y: 211,
            width: 54,
            height: 31,
        });
        let detail = |x, y| {
            image_point(
                Some(x),
                Some(y),
                CoordinateSpace::DetailPixels,
                &cropped,
                &current,
                "drag",
            )
        };
        assert_eq!(
            detail(12., 7.).unwrap(),
            (current.x + 1202, current.y + 218)
        );
        assert!(detail(54., 0.).is_err() && detail(0., 31.).is_err());
        assert_eq!(
            point,
            (
                current.x + current.width as i32 - 1,
                current.y + current.height as i32 - 1,
            )
        );
    }

    #[test]
    fn text_input_normalizes_crlf_and_never_duplicates_control_characters() {
        let operations = text_input_operations("a\r\nb\n\tc");
        assert_eq!(operations.len(), 6);
        assert!(matches!(&operations[0], TextInputOperation::Text(value) if value == "a"));
        assert!(matches!(&operations[1], TextInputOperation::Key(key) if *key == VK_RETURN));
        assert!(matches!(&operations[2], TextInputOperation::Text(value) if value == "b"));
        assert!(matches!(&operations[3], TextInputOperation::Key(key) if *key == VK_RETURN));
        assert!(matches!(&operations[4], TextInputOperation::Key(key) if *key == VK_TAB));
        assert!(matches!(&operations[5], TextInputOperation::Text(value) if value == "c"));
    }

    #[test]
    fn navigation_keys_use_extended_key_flags_on_press_and_release() {
        let down = virtual_key_input(VK_DELETE, false);
        let up = virtual_key_input(VK_DELETE, true);
        let down_flags = unsafe { down.Anonymous.ki.dwFlags };
        let up_flags = unsafe { up.Anonymous.ki.dwFlags };
        assert!(down_flags.contains(KEYEVENTF_EXTENDEDKEY));
        assert!(up_flags.contains(KEYEVENTF_EXTENDEDKEY));
        assert!(up_flags.contains(KEYEVENTF_KEYUP));
    }
}
