//! The tray and the optional system shortcut only ask the main renderer to
//! toggle the panel. They never acquire a capture or an input permission.
use std::sync::Mutex;
use tauri::{AppHandle, Manager, Runtime, Webview};
use tauri_plugin_global_shortcut::{GlobalShortcut, Shortcut, ShortcutEvent, ShortcutState};

#[derive(Default)]
pub(crate) struct ComputerUseShortcut(Mutex<Binding>);

#[derive(Default)]
struct Binding {
    current: Option<Shortcut>,
    chord: Option<String>,
    pending_release: Option<Shortcut>,
}

impl Binding {
    // Never give up a working key before the OS accepts its replacement.
    fn replace(
        &mut self,
        next: Option<Shortcut>,
        register: impl Fn(Shortcut) -> Result<(), String>,
        unregister: impl Fn(Shortcut) -> Result<(), String>,
    ) -> Result<(), String> {
        if let Some(stale) = self.pending_release {
            unregister(stale)?;
            self.pending_release = None;
        }
        if self.current == next {
            return Ok(());
        }
        if let Some(key) = next {
            register(key)?;
        }
        if let Some(previous) = self.current {
            if let Err(error) = unregister(previous) {
                if let Some(key) = next {
                    if unregister(key).is_err() {
                        // Suppress the provisional handler and retain ownership
                        // so a later Clear can still release both registrations.
                        self.pending_release = Some(key);
                    }
                }
                return Err(error);
            }
        }
        self.current = next;
        Ok(())
    }
}

fn parse_shortcut(value: Option<&str>) -> Result<Option<Shortcut>, String> {
    let Some(value) = value.filter(|key| !key.is_empty()) else {
        return Ok(None);
    };
    let invalid = "Choose Mod+Shift+Space, Mod+Shift+letter or Mod+Alt+letter.";
    let chord = value.strip_prefix("Mod+").ok_or(invalid)?;
    match chord.split_once('+') {
        Some(("Shift", "A" | "B")) => {
            return Err("Nexa already uses this shortcut. Choose another combination.".into())
        }
        Some(("Shift", "Space")) => {}
        Some(("Alt" | "Shift", key))
            if key.len() == 1 && key.as_bytes()[0].is_ascii_uppercase() => {}
        _ => return Err(invalid.into()),
    }
    format!("CmdOrCtrl+{chord}")
        .parse()
        .map(Some)
        .map_err(|_| invalid.into())
}

pub(crate) fn toggle<R: Runtime>(app: &AppHandle<R>) {
    crate::app_events::emit_main_window_event(app, "computer-use:toggle", &());
}

fn pressed<R: Runtime>(app: &AppHandle<R>, key: &Shortcut, event: ShortcutEvent) {
    // The plugin holds its registry lock during callbacks. Never wait on a
    // concurrent update that is itself waiting for the main thread.
    if event.state == ShortcutState::Pressed
        && app.try_state::<ComputerUseShortcut>().is_some_and(|state| {
            state
                .0
                .try_lock()
                .is_ok_and(|binding| binding.current == Some(*key))
        })
    {
        toggle(app);
    }
}

fn manager<R: Runtime>(app: &AppHandle<R>) -> Result<tauri::State<'_, GlobalShortcut<R>>, String> {
    if let Some(manager) = app.try_state::<GlobalShortcut<R>>() {
        return Ok(manager);
    }
    // The plugin's Linux backend only handles X11. Its worker can otherwise
    // exit without reporting a failed registration to the caller.
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_none_or(|display| display.is_empty())
        || std::env::var("XDG_SESSION_TYPE")
            .is_ok_and(|value| value.eq_ignore_ascii_case("wayland"))
        || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
    {
        return Err(
            "Global shortcuts require an X11 session. Open Computer Use from the tray.".into(),
        );
    }
    // Only an explicit valid binding creates the OS manager. Its native event
    // target must be created on the UI thread, even for dynamic plugins.
    let unavailable = "Global shortcuts are unavailable. Open Computer Use from the tray.";
    let (ready, receive) = std::sync::mpsc::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        if handle.try_state::<GlobalShortcut<R>>().is_none() {
            if let Err(error) = handle.plugin(tauri_plugin_global_shortcut::Builder::new().build())
            {
                log::warn!("Could not initialize global shortcuts: {error}");
            }
        }
        let _ = ready.send(());
    })
    .map_err(|_| unavailable)?;
    receive
        .recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| unavailable)?;
    app.try_state::<GlobalShortcut<R>>()
        .ok_or_else(|| unavailable.into())
}

// The desktop command dispatcher runs synchronous settings mutations in
// order on the blocking pool. No OS registration waits on a WebView callback.
#[tauri::command]
pub fn set_computer_use_shortcut_cmd(
    webview: Webview,
    shortcut: Option<String>,
) -> Result<(), String> {
    configure(&webview, shortcut.as_deref())
}

fn configure<R: Runtime>(webview: &Webview<R>, value: Option<&str>) -> Result<(), String> {
    if webview.label() != "main" || webview.window().label() != "main" {
        return Err("Change the Computer Use shortcut in the main Nexa window.".into());
    }
    let next = parse_shortcut(value)?;
    let state = webview.state::<ComputerUseShortcut>();
    let mut binding = state.0.lock().unwrap_or_else(|error| error.into_inner());
    if binding.current == next && binding.pending_release.is_none() {
        return Ok(());
    }
    let manager = manager(webview.app_handle())?;
    binding.replace(
        next,
        |key| {
            if manager.is_registered(key) {
                return Err("Nexa already uses this shortcut. Choose another combination.".into());
            }
            manager.on_shortcut(key, pressed).map_err(|error| {
                log::warn!("Could not register the Computer Use shortcut: {error}");
                "This shortcut is in use or unavailable. Choose another combination.".into()
            })
        },
        |key| {
            manager.unregister(key).map_err(|error| {
                log::warn!("Could not release the Computer Use shortcut: {error}");
                "Nexa could not release the shortcut. Try again or restart Nexa.".into()
            })
        },
    )?;
    binding.chord = value.filter(|v| !v.is_empty()).map(str::to_owned);
    nexa_core::tools::computer_use_tool::reserve_launcher(binding.chord.as_deref());
    Ok(())
}

#[cfg(windows)]
pub(crate) fn active_chord(app: &AppHandle) -> Option<String> {
    app.try_state::<ComputerUseShortcut>()?
        .0
        .try_lock()
        .ok()?
        .chord
        .clone()
}

#[cfg(any(windows, test))]
pub(crate) fn valid_launcher(value: &str) -> bool {
    matches!(parse_shortcut(Some(value)), Ok(Some(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
    use tauri::{Listener, WebviewBuilder, WebviewWindowBuilder};

    fn desktop() -> tauri::App<MockRuntime> {
        let app = mock_builder()
            .manage(ComputerUseShortcut::default())
            .build(mock_context(noop_assets()))
            .unwrap();
        WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        app
    }

    #[test]
    fn only_explicit_chords_can_replace_a_working_shortcut() {
        for invalid in [
            "A",
            "Space",
            "Mod+X",
            "Mod+Shift+A",
            "Mod+Shift+B",
            "Mod+Alt+Space",
            "Mod+Alt+2",
            "Mod+Alt+Shift+Q",
            "Mod+Shift+é",
            "Ctrl+Shift+J",
        ] {
            assert!(parse_shortcut(Some(invalid)).is_err(), "{invalid}");
        }
        let first = parse_shortcut(Some("Mod+Shift+Space")).unwrap();
        let next = parse_shortcut(Some("Mod+Alt+U")).unwrap();
        let mut binding = Binding::default();
        binding
            .replace(first, |_| Ok(()), |_| unreachable!())
            .unwrap();
        assert!(binding
            .replace(next, |_| Err("busy".into()), |_| unreachable!())
            .is_err());
        assert_eq!(binding.current, first);
        assert!(binding
            .replace(next, |_| Ok(()), |_| Err("release failed".into()))
            .is_err());
        assert_eq!(binding.current, first);
        assert_eq!(binding.pending_release, next);
        binding
            .replace(None, |_| unreachable!(), |_| Ok(()))
            .unwrap();
        assert_eq!((binding.current, binding.pending_release), (None, None));
    }

    #[test]
    fn clearing_is_lazy_and_only_the_main_webview_can_toggle() {
        let app = desktop();
        let main = app.get_webview("main").unwrap();
        let child = main
            .window()
            .add_child(
                WebviewBuilder::new("browser-child", Default::default()),
                tauri::LogicalPosition::new(0.0, 0.0),
                tauri::LogicalSize::new(200.0, 200.0),
            )
            .unwrap();
        configure(&main, None).unwrap();
        assert!(configure(&child, Some("Mod+Shift+U")).is_err());
        assert!(app.try_state::<GlobalShortcut<MockRuntime>>().is_none());
        let (send, receive) = std::sync::mpsc::channel();
        for view in [main, child] {
            let send = send.clone();
            let label = view.label().to_owned();
            view.listen("computer-use:toggle", move |_| {
                send.send(label.clone()).unwrap()
            });
        }
        let key = parse_shortcut(Some("Mod+Shift+U")).unwrap().unwrap();
        app.state::<ComputerUseShortcut>().0.lock().unwrap().current = Some(key);
        for state in [ShortcutState::Pressed, ShortcutState::Released] {
            pressed(
                app.handle(),
                &key,
                ShortcutEvent {
                    id: key.id(),
                    state,
                },
            );
        }
        toggle(app.handle());
        assert_eq!(receive.try_iter().collect::<Vec<_>>(), ["main", "main"]);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Temporarily registers two global shortcuts on the interactive Windows desktop"]
    fn native_windows_conflict_preserves_the_first_key_and_clear_releases_it() {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, VK_Y,
        };
        let app = desktop();
        let main = app.get_webview("main").unwrap();
        let first = parse_shortcut(Some("Mod+Alt+U")).unwrap().unwrap();
        configure(&main, Some("Mod+Alt+U")).unwrap();
        let manager = manager(app.handle()).unwrap();
        // Reserve the replacement on this test thread, separately from the
        // plugin's native window. No keyboard input is generated.
        unsafe { RegisterHotKey(None, 0x4210, MOD_CONTROL | MOD_ALT, VK_Y.0.into()).unwrap() };
        let conflict = configure(&main, Some("Mod+Alt+Y"));
        unsafe { UnregisterHotKey(None, 0x4210).unwrap() };
        assert!(conflict.is_err());
        assert!(manager.is_registered(first));
        configure(&main, Some("Mod+Alt+Y")).unwrap();
        assert!(!manager.is_registered(first));
        configure(&main, None).unwrap();
        assert!(!manager.is_registered(parse_shortcut(Some("Mod+Alt+Y")).unwrap().unwrap()));
    }
}
