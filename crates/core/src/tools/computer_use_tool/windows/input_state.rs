//! Bounded foreground facts. Keep HWNDs and native edit offsets local to
//! the camera. Never request text, values, titles or control descendants.
use super::*;
use windows::Win32::{
    Foundation::{LPARAM, POINT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    UI::{
        Controls::EM_GETSEL,
        WindowsAndMessaging::{
            GetGUIThreadInfo, GetWindowLongPtrW, SendMessageTimeoutW, GUITHREADINFO,
            GUI_INMENUMODE, GUI_POPUPMENUMODE, GUI_SYSTEMMENUMODE, GWL_STYLE, SMTO_ABORTIFHUNG,
            SMTO_BLOCK, SMTO_ERRORONEXIT, WS_POPUP,
        },
    },
};

type Receiver = (u64, u32, u64);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    Unknown,
    Closed,
    Open(u64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub foreground: Receiver,
    pub focus: Option<u64>,
    pub selection: Option<u32>,
    pub caret: Option<(i32, i32)>,
    pub menu: Menu,
}

pub fn queue() -> Option<GUITHREADINFO> {
    let mut gui = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetGUIThreadInfo(0, &mut gui) }.ok()?;
    let active = unsafe { GetForegroundWindow() };
    let root = foreground_surface();
    if root.0.is_null()
        || (gui.hwndActive != active && gui.hwndActive != root)
        || unsafe { GetForegroundWindow() } != active
    {
        return None;
    }
    gui.hwndActive = root;
    Some(gui)
}

fn in_menu(gui: &GUITHREADINFO) -> bool {
    gui.flags.0 & (GUI_INMENUMODE.0 | GUI_POPUPMENUMODE.0 | GUI_SYSTEMMENUMODE.0) != 0
}

pub fn shell_idle(w: &WindowSnapshot) -> bool {
    queue().is_some_and(|gui| {
        gui.hwndActive == hwnd(w.id)
            && gui.hwndMenuOwner.0.is_null()
            && gui.hwndCapture.0.is_null()
            && !in_menu(&gui)
    })
}

fn same_queue(a: &GUITHREADINFO, b: &GUITHREADINFO) -> bool {
    a.hwndActive == b.hwndActive
        && a.hwndFocus == b.hwndFocus
        && a.hwndMenuOwner == b.hwndMenuOwner
        && in_menu(a) == in_menu(b)
}

// A process can own several independent menu loops. Require the actual
// foreground owner and its exact input thread, not just a shared process.
pub(super) fn native_menu(w: &WindowSnapshot, gui: &GUITHREADINFO) -> bool {
    if w.window_class != "#32768"
        || w.observation_only
        || w.minimized
        || !in_menu(gui)
        || gui.hwndMenuOwner.0.is_null()
    {
        return false;
    }
    let menu = hwnd(w.id);
    let mut pid = 0;
    let thread = unsafe { GetWindowThreadProcessId(menu, Some(&mut pid)) };
    thread != 0
        && pid == w.pid
        && unsafe {
            IsWindowVisible(menu).as_bool()
                && GetForegroundWindow() == gui.hwndActive
                && GetAncestor(gui.hwndMenuOwner, GA_ROOT) == gui.hwndActive
                && GetWindowThreadProcessId(gui.hwndMenuOwner, None) == thread
                && GetWindowThreadProcessId(gui.hwndActive, None) == thread
        }
}

fn selection(focus: HWND) -> Option<u32> {
    let class = window_class(focus).ok()?.to_ascii_lowercase();
    // ES_PASSWORD excludes even native offset queries.
    if !(class == "edit"
        || class.starts_with("richedit")
        || class.starts_with("windowsforms") && class.contains(".edit."))
        || unsafe { GetWindowLongPtrW(focus, GWL_STYLE) } & 0x20 != 0
    {
        return None;
    }
    // No pointers cross the process boundary. A large selection that
    // cannot be packed into the return value is explicitly unknown.
    let mut range = 0usize;
    let ok = unsafe {
        SendMessageTimeoutW(
            focus,
            EM_GETSEL,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
            12,
            Some(&mut range),
        )
    };
    (ok.0 != 0 && range as u32 != u32::MAX).then_some(range as u32)
}

impl State {
    // Called only after privacy masking, with an unprotected foreground
    // in this view. A queue handoff during sampling invalidates the facts.
    pub fn observe(
        before: Option<GUITHREADINFO>,
        foreground: Option<&WindowSnapshot>,
        windows: &[WindowSnapshot],
        visible: impl Fn(&WindowSnapshot) -> bool,
    ) -> Option<Self> {
        let w = foreground?;
        let gui = queue()?;
        if w.observation_only
            || gui.hwndActive != hwnd(w.id)
            || !same_queue(&before?, &gui)
            || !visible(w)
        {
            return None;
        }
        let mut pid = 0;
        let focus = (!gui.hwndFocus.0.is_null()
            && unsafe {
                GetWindowThreadProcessId(gui.hwndFocus, Some(&mut pid)) != 0
                    && pid == w.pid
                    && GetAncestor(gui.hwndFocus, GA_ROOT) == gui.hwndActive
                    && IsWindowVisible(gui.hwndFocus).as_bool()
            })
        .then_some(gui.hwndFocus);
        let menu = if in_menu(&gui) || !gui.hwndMenuOwner.0.is_null() {
            windows
                .iter()
                .find(|m| m.pid == w.pid && native_menu(m, &gui) && visible(m))
                .map_or(Menu::Unknown, |m| Menu::Open(m.id))
        } else {
            Menu::Closed
        };
        let selection = focus.filter(|_| menu == Menu::Closed).and_then(selection);
        let caret = focus.filter(|h| *h == gui.hwndCaret).and_then(|h| {
            let _dpi = PhysicalPixels::enter().ok()?;
            let mut p = POINT {
                x: gui.rcCaret.left,
                y: gui.rcCaret.top,
            };
            unsafe { ClientToScreen(h, &mut p) }
                .as_bool()
                .then_some((p.x, p.y))
        });
        same_queue(&gui, &queue()?).then_some(Self {
            foreground: (w.id, w.pid, w.process_started_at_100ns),
            focus: focus.map(|h| h.0 as usize as u64),
            selection,
            caret,
            menu,
        })
    }

    /// A programmatic focus or selection change may leave both the top
    /// window and the physical input epoch intact.
    pub fn still_current(self, windows: &[WindowSnapshot], selection_matters: bool) -> bool {
        let Some(gui) = queue().filter(|g| g.hwndActive == hwnd(self.foreground.0)) else {
            return false;
        };
        if self.focus.is_some_and(|id| gui.hwndFocus != hwnd(id)) {
            return false;
        }
        let same_menu = match self.menu {
            Menu::Closed => !in_menu(&gui) && gui.hwndMenuOwner.0.is_null(),
            Menu::Open(id) => windows.iter().any(|w| w.id == id && native_menu(w, &gui)),
            Menu::Unknown => !selection_matters,
        };
        same_menu
            && (!selection_matters
                || self.selection.is_none()
                || selection(gui.hwndFocus) == self.selection)
            && queue().is_some_and(|latest| same_queue(&gui, &latest))
    }
}

/// Direct, visible, same-process popup owner. An unrelated window on
/// the same UI thread, a tooltip or a PID alone does not establish this.
pub fn popup_owner(w: &WindowSnapshot, windows: &[WindowSnapshot]) -> Option<Receiver> {
    if w.observation_only
        || w.minimized
        || w.window_class == "#32768"
        || w.window_class.eq_ignore_ascii_case("tooltips_class32")
        || unsafe { GetWindowLongPtrW(hwnd(w.id), GWL_STYLE) } as u32 & WS_POPUP.0 == 0
    {
        return None;
    }
    let owner = unsafe { GetWindow(hwnd(w.id), GW_OWNER) }.ok()?;
    let parent = windows.iter().find(|p| {
        hwnd(p.id) == owner && !p.observation_only && !p.minimized && same_process_instance(w, p)
    })?;
    Some((parent.id, parent.pid, parent.process_started_at_100ns))
}

/// Pure hit testing, without moving the pointer, hiding a badge or
/// activating a window. Reconfirm the frame's receiver after encoding.
pub fn click_hit(
    point: (i32, i32),
    w: &WindowSnapshot,
    foreground: Receiver,
    require_cursor: bool,
) -> bool {
    let Ok(_dpi) = PhysicalPixels::enter() else {
        return false;
    };
    let hit = window_at(point);
    !hit.0.is_null()
        && !w.observation_only
        && !w.minimized
        && (!require_cursor || cursor_position().ok() == Some(point))
        && unsafe { GetAncestor(hit, GA_ROOT) } == hwnd(w.id)
        && current_window(w).is_ok_and(|(_, current)| same_capture_geometry(w, &current))
        && foreground_receiver() == Some(foreground)
}
