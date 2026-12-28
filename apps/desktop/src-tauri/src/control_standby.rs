//! Optional post-exit shortcut listener. The child owns only a hotkey. It
//! never opens the database, loads WebView, records audio, or sends input.
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};
use tauri::{AppHandle, Webview};
static OPEN: AtomicBool = AtomicBool::new(false);
const START: &str = "--nexa-open-control";
const HELPER: &str = "--nexa-control-standby";

fn directory() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .map(|p| p.join("com.nexa.desktop").join("launcher"))
}
fn enabled() -> bool {
    cfg!(windows) && directory().is_some_and(|dir| dir.join("enabled").is_file())
}
fn main_only(view: &Webview) -> Result<(), String> {
    if view.label() == "main" && view.window().label() == "main" {
        Ok(())
    } else {
        Err("Open the main settings window.".into())
    }
}

#[tauri::command]
pub fn control_standby_cmd(webview: Webview, enabled: Option<bool>) -> Result<bool, String> {
    main_only(&webview)?;
    if let Some(value) = enabled {
        if !cfg!(windows) {
            return Err("Standby is only available on Windows.".into());
        }
        let dir = directory().ok_or("Cannot locate the local profile.")?;
        if value {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            std::fs::write(dir.join("enabled"), b"1").map_err(|e| e.to_string())?;
        } else if dir.join("enabled").exists() {
            std::fs::remove_file(dir.join("enabled")).map_err(|e| e.to_string())?;
        }
    }
    Ok(self::enabled())
}

#[tauri::command]
pub fn take_control_launch_cmd(webview: Webview) -> Result<bool, String> {
    main_only(&webview)?;
    Ok(OPEN.swap(false, Ordering::AcqRel))
}

pub fn starting() {
    OPEN.store(
        std::env::args_os().nth(1).is_some_and(|arg| arg == START),
        Ordering::Release,
    );
    #[cfg(windows)]
    if let Some(dir) = directory() {
        // A manual restart revokes the previous listener, including one
        // waiting to register after the original window's event loop exits.
        if std::fs::remove_file(dir.join("owner")).is_ok() {
            for _ in 0..20 {
                if !dir.join("listening").exists() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
        }
    }
}
pub fn handoff(app: &AppHandle) {
    #[cfg(not(windows))]
    let _ = app;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if !enabled() {
            return;
        }
        let (Some(dir), Some(chord), Ok(exe)) = (
            directory(),
            super::computer_use_shortcut::active_chord(app),
            std::env::current_exe(),
        ) else {
            return;
        };
        let nonce = uuid::Uuid::new_v4().to_string();
        if !super::computer_use_shortcut::valid_launcher(&chord)
            || std::fs::write(dir.join("owner"), &nonce).is_err()
        {
            return;
        }
        if let Err(error) = std::process::Command::new(exe)
            .args([HELPER, &nonce, &chord])
            .creation_flags(0x08000000)
            .spawn()
        {
            log::warn!("Could not launch the Nexa shortcut listener: {error}");
        }
    }
}

pub fn helper_requested() -> bool {
    if !std::env::args_os().nth(1).is_some_and(|arg| arg == HELPER) {
        return false;
    }
    #[cfg(windows)]
    if let (Some(dir), Some(token), Some(chord)) = (
        directory(),
        std::env::args_os().nth(2),
        std::env::args_os().nth(3),
    ) {
        let (token, chord) = (token.to_string_lossy(), chord.to_string_lossy());
        if uuid::Uuid::parse_str(&token).is_ok()
            && super::computer_use_shortcut::valid_launcher(&chord)
        {
            listen(dir, &token, &chord);
        }
    }
    true
}

#[cfg(windows)]
fn listen(dir: PathBuf, token: &str, chord: &str) {
    use std::time::Duration;
    use windows::Win32::UI::{
        Input::KeyboardAndMouse::{
            RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
        },
        WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY},
    };
    let valid =
        || enabled() && std::fs::read_to_string(dir.join("owner")).as_deref().ok() == Some(token);
    let Some((modifier, key)) = chord.strip_prefix("Mod+").and_then(|s| s.split_once('+')) else {
        return;
    };
    let mods = MOD_NOREPEAT
        | MOD_CONTROL
        | if modifier == "Shift" {
            MOD_SHIFT
        } else {
            MOD_ALT
        };
    let vk = if key == "Space" {
        32
    } else {
        u32::from(key.as_bytes()[0])
    };
    let mut registered = false;
    for _ in 0..60 {
        if !valid() {
            return;
        }
        if unsafe { RegisterHotKey(None, 1, mods, vk) }.is_ok() {
            registered = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if !registered {
        return;
    }
    let _ = std::fs::write(dir.join("listening"), token);
    let mut msg = MSG::default();
    let mut wake = false;
    while valid() {
        if unsafe { PeekMessageW(&mut msg, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }.as_bool()
            && msg.wParam.0 == 1
        {
            wake = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = unsafe { UnregisterHotKey(None, 1) };
    let _ = std::fs::remove_file(dir.join("listening"));
    if wake && valid() {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).arg(START).spawn();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn standby_cannot_receive_program_paths_or_arbitrary_keys() {
        use super::super::computer_use_shortcut::valid_launcher;
        for input in [
            "",
            "Mod+Shift+A",
            "cmd.exe",
            "Ctrl+Shift+D",
            "Mod+Alt+F12",
            "Mod+Shift+D --admin",
        ] {
            assert!(!valid_launcher(input));
        }
        assert!(valid_launcher("Mod+Shift+D"));
        assert!(valid_launcher("Mod+Shift+Space"));
    }
}
