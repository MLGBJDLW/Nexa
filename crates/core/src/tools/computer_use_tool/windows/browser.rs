//! Reuse an existing application by verified path or Windows package identity.
//! No tab titles, URLs, browser profiles or debugging endpoints are needed.
use super::{hwnd, process_identity, window_class, CoreError, WindowSnapshot};
use crate::tools::desktop_app_catalog::{AppIndex, BrowserIntent, InstalledApplication};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::BOOL;
use windows::Win32::{
    Foundation::{HWND, LPARAM},
    Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
    UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowThreadProcessId,
        IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindowAsync, GWL_EXSTYLE, GW_OWNER,
        SW_RESTORE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    },
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Identity {
    handle: u64,
    pid: u32,
    started: u64,
}

// Only remember windows seen while the user is using desktop control.
// Process creation time prevents reusing a recycled PID and window handle.
static RECENT: Mutex<Vec<Identity>> = Mutex::new(Vec::new());
static ORIGINAL: Mutex<Vec<Identity>> = Mutex::new(Vec::new());

fn remember(list: &Mutex<Vec<Identity>>, id: Identity) {
    let mut list = list.lock().unwrap_or_else(|e| e.into_inner());
    if list.first() != Some(&id) {
        list.retain(|w| *w != id);
        list.insert(0, id);
        list.truncate(16);
    }
}

pub(super) fn remember_snapshot(w: &WindowSnapshot) {
    if matches!(
        w.window_class.as_str(),
        "Chrome_WidgetWin_1" | "MozillaWindowClass"
    ) {
        remember(
            &RECENT,
            Identity {
                handle: w.id,
                pid: w.pid,
                started: w.process_started_at_100ns,
            },
        );
    }
}

pub(super) fn remember_foreground(window: HWND) {
    if !matches!(
        window_class(window).as_deref(),
        Ok("Chrome_WidgetWin_1" | "MozillaWindowClass")
    ) {
        return;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    if let Ok((started, ..)) = process_identity(pid) {
        remember(
            &RECENT,
            Identity {
                handle: window.0 as usize as u64,
                pid,
                started,
            },
        );
    }
}

fn eligible(window: HWND) -> bool {
    unsafe {
        IsWindowVisible(window).as_bool()
            && GetWindow(window, GW_OWNER).is_err()
            && GetWindowLongPtrW(window, GWL_EXSTYLE) as u32
                & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0)
                == 0
    }
}

fn package_id(pid: u32) -> Option<String> {
    use windows::Win32::{
        Foundation::CloseHandle,
        Storage::Packaging::Appx::GetApplicationUserModelId,
        System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    };
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buffer = [0u16; 257];
    let mut len = buffer.len() as u32;
    let result = unsafe {
        GetApplicationUserModelId(
            process,
            &mut len,
            Some(windows::core::PWSTR(buffer.as_mut_ptr())),
        )
    };
    let _ = unsafe { CloseHandle(process) };
    result.ok().ok()?;
    String::from_utf16(buffer.get(..(len as usize).checked_sub(1)?)?).ok()
}

fn owns_package(window: HWND, pid: u32, exe: &str, class: &str, id: &str) -> bool {
    if package_id(pid).as_deref() == Some(id) {
        return true;
    }
    // Older UWP windows belong to a system frame host. Only use a visible
    // CoreWindow child as evidence, never the frame host's title or PID.
    if class != "ApplicationFrameWindow" || !exe.eq_ignore_ascii_case("ApplicationFrameHost.exe") {
        return false;
    }
    unsafe extern "system" fn child(w: HWND, context: LPARAM) -> BOOL {
        if unsafe { IsWindowVisible(w) }.as_bool()
            && matches!(window_class(w).as_deref(), Ok("Windows.UI.Core.CoreWindow"))
        {
            let mut owner = 0;
            unsafe { GetWindowThreadProcessId(w, Some(&mut owner)) };
            unsafe { &mut *(context.0 as *mut Vec<u32>) }.push(owner);
        }
        BOOL(1)
    }
    let mut owners: Vec<u32> = Vec::new();
    let _ = unsafe {
        windows::Win32::UI::WindowsAndMessaging::EnumChildWindows(
            Some(window),
            Some(child),
            LPARAM(std::ptr::addr_of_mut!(owners) as isize),
        )
    };
    owners.sort_unstable();
    owners.dedup();
    owners.len() == 1 && package_id(owners[0]).as_deref() == Some(id)
}

fn valid_class(exe: &str, class: &str) -> bool {
    if exe.eq_ignore_ascii_case("explorer.exe") {
        return class == "CabinetWClass";
    }
    !matches!(
        class,
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    )
}

pub(in crate::tools) enum Match<'a> {
    Installed {
        class: Option<&'a str>,
        hash: String,
        package: Option<&'a str>,
    },
    Package(&'a str),
    Portable(&'a str),
}

impl<'a> Match<'a> {
    pub(in crate::tools) fn installed(app: &'a InstalledApplication) -> Self {
        Self::Installed {
            class: app.browser_class(),
            hash: app.path_hash(),
            package: app.system_package(),
        }
    }

    // A foreground change alone is not evidence that the requested app
    // opened. Reuse the package, path and class checks from activation.
    pub(in crate::tools) fn foreground(&self) -> Option<(u64, u32, u64)> {
        let window = unsafe { GetForegroundWindow() };
        let (id, _) = self.identify(window)?;
        let receiver = (id.handle, id.pid, id.started);
        (super::foreground_receiver() == Some(receiver)).then_some(receiver)
    }

    fn identify(&self, window: HWND) -> Option<(Identity, String)> {
        if !eligible(window) {
            return None;
        }
        let class = window_class(window).ok()?;
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
        if pid == std::process::id() {
            return None;
        }
        let (started, hash, exe, _) = process_identity(pid).ok()?;
        if !valid_class(&exe, &class) {
            return None;
        }
        let matched = match self {
            Self::Installed {
                class: required,
                hash: expected,
                package,
            } => {
                required.is_none_or(|c| c == class)
                    && (expected == &hash
                        || package.is_some_and(|id| owns_package(window, pid, &exe, &class, id)))
            }
            Self::Package(id) => owns_package(window, pid, &exe, &class, id),
            Self::Portable(name) => {
                exe.eq_ignore_ascii_case(name) && !super::protected_system_process(&exe)
            }
        };
        matched.then_some((
            Identity {
                handle: window.0 as usize as u64,
                pid,
                started,
            },
            hash,
        ))
    }
}

/// An Electron window can have the same class as Chrome. Supplying an
/// address requires a browser registered at this exact executable path.
pub(in crate::tools) fn foreground_browser() -> Option<InstalledApplication> {
    let w = unsafe { GetForegroundWindow() };
    if !eligible(w) || unsafe { IsIconic(w) }.as_bool() {
        return None;
    }
    let class = window_class(w).ok()?;
    if !matches!(class.as_str(), "Chrome_WidgetWin_1" | "MozillaWindowClass") {
        return None;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(w, Some(&mut pid)) };
    let (_, hash, ..) = process_identity(pid).ok()?;
    let app = AppIndex::cached().ok()?.verified_browser(&class, &hash)?;
    (unsafe { GetForegroundWindow() } == w && Match::installed(&app).identify(w).is_some())
        .then_some(app)
}

fn choose(
    windows: &[Identity],
    front: u64,
    recent: &[Identity],
    original: &[Identity],
    intent: BrowserIntent,
) -> Option<Identity> {
    let live = |id: &&Identity| windows.contains(*id);
    let prior = (intent == BrowserIntent::Original)
        .then(|| original.iter().find(live))
        .flatten();
    prior
        .or_else(|| windows.iter().find(|w| w.handle == front))
        .or_else(|| recent.iter().find(live))
        .or_else(|| windows.first())
        .copied()
}

fn failure(reason: &str) -> CoreError {
    CoreError::InvalidInput(format!(
        "{reason} No new application was opened. Do not relaunch automatically."
    ))
}

pub(in crate::tools) fn reuse_application(
    app: &InstalledApplication,
) -> Result<Option<(u64, u32)>, CoreError> {
    app.verify()?;
    activate_existing(Match::installed(app), app.browser_intent)
}

pub(in crate::tools) fn reuse_package(id: &str) -> Result<Option<(u64, u32)>, CoreError> {
    activate_existing(Match::Package(id), BrowserIntent::PreferCurrent)
}

/// A running portable application may not be registered. Bind only an
/// exact executable name and refuse multiple installations, never a title.
pub(in crate::tools) fn reuse_running(name: &str) -> Result<Option<(u64, u32)>, CoreError> {
    let lower = name.trim().to_lowercase();
    let exe = if lower.ends_with(".exe") {
        lower
    } else {
        format!("{lower}.exe")
    };
    activate_existing(Match::Portable(&exe), BrowserIntent::PreferCurrent)
}

fn activate_existing(
    matcher: Match<'_>,
    intent: BrowserIntent,
) -> Result<Option<(u64, u32)>, CoreError> {
    let mut portable_hash = None;
    // EnumWindows supplies front-to-back order, including minimized windows.
    unsafe extern "system" fn collect(w: HWND, context: LPARAM) -> BOOL {
        if eligible(w) {
            unsafe { &mut *(context.0 as *mut Vec<u64>) }.push(w.0 as usize as u64);
        }
        BOOL(1)
    }
    let mut handles: Vec<u64> = Vec::new();
    unsafe {
        EnumWindows(
            Some(collect),
            LPARAM(std::ptr::addr_of_mut!(handles) as isize),
        )
    }
    .map_err(|_| failure("Cannot inspect the current desktop."))?;
    let mut other_desktop = false;
    let mut windows = Vec::new();
    for value in handles {
        let w = hwnd(value);
        if let Some((id, hash)) = matcher.identify(w) {
            if matches!(matcher, Match::Portable(_)) {
                if portable_hash.as_ref().is_some_and(|prior| prior != &hash) {
                    return Err(failure("Ambiguous running application."));
                }
                portable_hash = Some(hash);
            }
            let mut cloaked = 0u32;
            let _ = unsafe {
                DwmGetWindowAttribute(
                    w,
                    DWMWA_CLOAKED,
                    std::ptr::addr_of_mut!(cloaked).cast(),
                    std::mem::size_of::<u32>() as u32,
                )
            };
            if cloaked != 0 {
                other_desktop = true;
            } else {
                windows.push(id);
            }
        }
    }
    let front = unsafe { GetForegroundWindow() }.0 as usize as u64;
    let target = choose(
        &windows,
        front,
        &RECENT.lock().unwrap_or_else(|e| e.into_inner()),
        &ORIGINAL.lock().unwrap_or_else(|e| e.into_inner()),
        intent,
    );
    if intent == BrowserIntent::NewWindow {
        if let Some(id) = target {
            remember(&ORIGINAL, id);
        }
        return Ok(None);
    }
    let Some(target) = target else {
        if other_desktop
            || matches!(
                intent,
                BrowserIntent::ExistingOnly | BrowserIntent::Original
            )
        {
            return Err(failure(
                "The requested existing window is unavailable on this desktop.",
            ));
        }
        return Ok(None);
    };
    let w = hwnd(target.handle);
    let current = || matcher.identify(w).map(|(id, _)| id);
    if current() != Some(target) {
        return Err(failure("The application window changed."));
    }
    let start = Instant::now();
    let epoch = crate::tools::computer_input::physical_epoch();
    if unsafe { IsIconic(w).as_bool() } {
        if !unsafe { ShowWindowAsync(w, SW_RESTORE) }.as_bool() {
            return Err(failure("Windows could not restore this window."));
        }
        while unsafe { IsIconic(w).as_bool() } && start.elapsed() < Duration::from_millis(350) {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    if unsafe { GetForegroundWindow() } != w {
        if current() != Some(target) {
            return Err(failure("The application window changed."));
        }
        let _ = unsafe { SetForegroundWindow(w) };
    }
    let mut focus_tried = false;
    while unsafe { GetForegroundWindow() } != w && start.elapsed() < Duration::from_millis(850) {
        if !focus_tried && start.elapsed() >= Duration::from_millis(120) {
            focus_tried = true;
            // A non-activating voice bar may be refused foreground ownership.
            // Request focus through the target's own UIA provider. Do not
            // synthesize Alt, attach input queues or change foreground policy.
            let unchanged = || {
                current() == Some(target)
                    && unsafe { GetForegroundWindow() }.0 as usize as u64 == front
                    && crate::tools::computer_input::physical_epoch() == epoch
            };
            if !unchanged() {
                break;
            }
            if let Ok(_apartment) = super::ComApartment::initialize() {
                if let Ok(automation) = super::create_automation() {
                    if let Ok(element) = unsafe { automation.ElementFromHandle(w) } {
                        if unsafe { element.CurrentProcessId() }.ok() == Some(target.pid as i32)
                            && unsafe { element.CurrentNativeWindowHandle() }.ok() == Some(w)
                            && unchanged()
                        {
                            let _ = unsafe { element.SetFocus() };
                        }
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    if unsafe { GetForegroundWindow() != w || IsIconic(w).as_bool() } || current() != Some(target) {
        return Err(failure(
            "Windows did not confirm activation of the existing window.",
        ));
    }
    remember(&RECENT, target);
    Ok(Some((target.handle, target.pid)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_folder_windows_can_represent_explorer() {
        for class in [
            "Progman",
            "WorkerW",
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
            "Other",
        ] {
            assert!(!valid_class("Explorer.exe", class));
        }
        assert!(valid_class("explorer.exe", "CabinetWClass"));
        assert!(valid_class("Notepad.exe", "Notepad"));
    }

    #[test]
    fn browser_selection_preserves_active_then_recent_then_previous_without_reusing_dead_handles() {
        let old = Identity {
            handle: 2,
            pid: 42,
            started: 9,
        };
        let new = Identity { handle: 3, ..old };
        let stale = Identity { started: 8, ..old };
        let both = [new, old];
        assert_eq!(
            choose(&both, 2, &[new], &[], BrowserIntent::PreferCurrent),
            Some(old)
        );
        assert_eq!(
            choose(&both, 0, &[old], &[], BrowserIntent::PreferCurrent),
            Some(old)
        );
        assert_eq!(
            choose(&both, 3, &[new], &[old], BrowserIntent::Original),
            Some(old)
        );
        assert_eq!(
            choose(&both, 3, &[new], &[old], BrowserIntent::ExistingOnly),
            Some(new)
        );
        assert_eq!(
            choose(&both, 0, &[stale], &[], BrowserIntent::PreferCurrent),
            Some(new)
        );
        assert_eq!(
            choose(&[], 0, &[old], &[], BrowserIntent::PreferCurrent),
            None
        );
    }
}
