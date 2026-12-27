//! Read-only hints for choosing a shortcut. No window title, field
//! contents, executable path or native identifier leaves the host.
use super::*;

fn application(exe: &str, class: &str) -> &'static str {
    match (exe.to_ascii_lowercase().as_str(), class) {
        ("explorer.exe", "CabinetWClass") => "explorer",
        ("winword.exe", "OpusApp") => "word",
        ("excel.exe", "XLMAIN") => "excel",
        ("powerpnt.exe", "PPTFrameClass") => "powerpoint",
        ("notepad.exe", "Notepad") => "notepad",
        ("code.exe" | "code - insiders.exe", "Chrome_WidgetWin_1") => "editor",
        ("wechat.exe", "WeChatMainWndForPC")
        | ("weixin.exe", "Qt51514QWindowIcon")
        | ("qq.exe", "TXGuiFoundation")
        | ("qq.exe" | "teams.exe" | "slack.exe", "Chrome_WidgetWin_1")
        | ("ms-teams.exe", "TeamsWebView") => "chat",
        ("acrobat.exe" | "acrord32.exe", "AcrobatSDIWindow")
        | ("sumatrapdf.exe", "SUMATRA_PDF_FRAME") => "pdf",
        _ => "generic",
    }
}

type Source = (WindowSnapshot, readback::State, monitors::DesktopMapping);

impl Desktop {
    fn shortcut_source(&self, n: u64, epoch: InputEpoch) -> Option<Source> {
        let frames = self.frames.lock().ok()?;
        let camera = self.camera.lock().ok()?;
        let f = frames.back()?;
        if !f.published
            || f.reviewing
            || f.number != n
            || n <= self.invalid_through.load(AtomicOrdering::Acquire)
            || f.started.elapsed() >= MAX_AGE
            || f.epoch != epoch
            || f.framing != Framing::Full
            || camera.mode != Framing::Full
            || f.view != f.mapping
            || !f.layered
            || camera.switching
            || camera.switched_to.is_some()
            || self.before_input.lock().ok()?.is_some()
        {
            return None;
        }
        // A different window, including the Stop bar, can be masked.
        // Require this specific foreground to be unprotected and exposed.
        let w = f.visible_foreground()?;
        let state = f.input_state?;
        if state.foreground != identity(w)
            || state.focus? == 0
            || state.menu != readback::Menu::Closed
            || w.modal_owner.is_some()
            || platform::start::host_name(&w.app_name)
            || matches!(
                w.window_class.as_str(),
                "#32768"
                    | "#32770"
                    | "Progman"
                    | "WorkerW"
                    | "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "NotifyIconOverflowWindow"
            )
            || !effects::visible(&f.windows, f.view, &f.pixels, w)
        {
            return None;
        }
        Some((w.clone(), state, f.capture_mapping()))
    }

    /// A category is not authority to dispatch. Input still requires a
    /// proposal bound to this frame and all normal pre-delivery checks.
    pub(in crate::tools) fn shortcut_context(&self, n: u64) -> Option<&'static str> {
        let epoch = physical_epoch();
        if !epoch.is_monitored() {
            return None;
        }
        let (window, state, mapping) = self.shortcut_source(n, epoch)?;
        let focus = state.focus?;
        if !mapping.current() || !platform::shortcut_focus(&window, focus) {
            return None;
        }
        let kind = application(&window.app_name, &window.window_class);
        // Electron and Chromium share a class. Only the browser registry
        // and exact executable hash can make a window a browser receiver.
        let chrome = window.app_name.eq_ignore_ascii_case("chrome.exe");
        let browser = kind == "generic"
            && matches!(
                window.window_class.as_str(),
                "Chrome_WidgetWin_1" | "MozillaWindowClass"
            )
            && self.foreground_browser_frame() == Some(n);
        if !browser {
            platform::check_fast_surface(&window, &[], false).ok()?;
        }
        // A provider call can outlast the current foreground, focus or
        // authorization. Keep all such work outside the source snapshot.
        if !state.still_current(&[], true)
            || !platform::shortcut_focus(&window, focus)
            || !mapping.current()
            || physical_epoch() != epoch
            || self.shortcut_source(n, epoch)? != (window, state, mapping)
        {
            return None;
        }
        Some(if browser && chrome {
            "chrome"
        } else if browser {
            "browser"
        } else {
            kind
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::desktop_frame;
    use super::*;

    #[test]
    fn fast_desktop_shortcut_context_requires_exact_executable_and_class_pairs() {
        for (exe, class, expected) in [
            ("EXPLORER.EXE", "CabinetWClass", "explorer"),
            ("WINWORD.EXE", "OpusApp", "word"),
            ("EXCEL.EXE", "XLMAIN", "excel"),
            ("POWERPNT.EXE", "PPTFrameClass", "powerpoint"),
            ("Notepad.exe", "Notepad", "notepad"),
            ("Code.exe", "Chrome_WidgetWin_1", "editor"),
            ("WeChat.exe", "WeChatMainWndForPC", "chat"),
            ("Weixin.exe", "Qt51514QWindowIcon", "chat"),
            ("QQ.exe", "TXGuiFoundation", "chat"),
            ("ms-teams.exe", "TeamsWebView", "chat"),
            ("slack.exe", "Chrome_WidgetWin_1", "chat"),
            ("AcroRd32.exe", "AcrobatSDIWindow", "pdf"),
            ("SumatraPDF.exe", "SUMATRA_PDF_FRAME", "pdf"),
        ] {
            assert_eq!(application(exe, class), expected);
            assert_eq!(application("unverified.exe", class), "generic");
            assert_eq!(application(exe, &format!("{class}Popup")), "generic");
        }
        // Browser classification additionally requires the registry and
        // an exact path hash; class or filename alone can never suffice.
        assert_eq!(application("chrome.exe", "Chrome_WidgetWin_1"), "generic");
        assert_eq!(application("EXCEL.EXE", "OpusApp"), "generic");
        assert_eq!(application("explorer.exe", "Shell_TrayWnd"), "generic");
    }

    fn source() -> Evidence {
        let mut frame = desktop_frame();
        frame.layered = true;
        frame.input_state = Some(readback::State {
            foreground: identity(&frame.windows[0]),
            focus: Some(18),
            selection: None,
            caret: None,
            menu: readback::Menu::Closed,
        });
        frame
    }

    #[test]
    fn fast_desktop_shortcut_context_rejects_hidden_obsolete_and_ambiguous_frames() {
        let eligible = |mutate: fn(&mut Evidence)| {
            let camera = Desktop::default();
            let mut frame = source();
            mutate(&mut frame);
            let epoch = frame.epoch;
            camera.frames.lock().unwrap().push_back(frame);
            camera.shortcut_source(400, epoch).is_some()
        };
        assert!(eligible(|_| {}));
        assert!(!eligible(|f| f.published = false));
        assert!(!eligible(|f| f.number += 1));
        assert!(!eligible(|f| f.reviewing = true));
        assert!(!eligible(|f| f.started -= MAX_AGE));
        assert!(!eligible(|f| f.framing = Framing::Aim(4, 8)));
        assert!(!eligible(|f| f.view.width /= 2));
        assert!(eligible(|f| {
            f.redacted = true;
            f.windows[1].observation_only = true;
            let pixels = Arc::make_mut(&mut f.pixels);
            for (x, _, pixel) in pixels.enumerate_pixels_mut() {
                if x >= 500 {
                    *pixel = image::Rgba([0; 4]);
                }
            }
        }));
        assert!(!eligible(|f| {
            f.redacted = true;
            f.pixels = Arc::new(RgbaImage::new(1000, 250));
        }));
        assert!(!eligible(|f| f.windows[0].observation_only = true));
        assert!(!eligible(|f| f.windows[1].focused = true));
        assert!(!eligible(|f| f.windows[0].focused = false));
        assert!(!eligible(|f| f.windows[0].window_class = "#32770".into()));
        assert!(!eligible(|f| f.windows[0].process_started_at_100ns += 1));
        assert!(!eligible(|f| f.input_state = None));
        assert!(!eligible(|f| f.input_state.as_mut().unwrap().focus = None));
        assert!(!eligible(
            |f| f.input_state.as_mut().unwrap().menu = readback::Menu::Open(8)
        ));
        assert!(!eligible(
            |f| f.input_state.as_mut().unwrap().menu = readback::Menu::Unknown
        ));
        assert!(!eligible(|f| {
            let owner = f.windows[1].clone();
            f.windows[0].modal_owner = Some(Box::new(owner));
        }));
        assert!(!eligible(|f| {
            let mut overlay = f.windows[1].clone();
            overlay.x = f.windows[0].x;
            f.windows.insert(0, overlay);
        }));
    }

    #[test]
    fn fast_desktop_shortcut_context_never_consumes_a_frame_or_crosses_an_input_fence() {
        let camera = Desktop::default();
        let frame = source();
        let epoch = frame.epoch;
        let before = Baseline::from_frame(&frame);
        camera.frames.lock().unwrap().push_back(frame.clone());
        let valid = || camera.shortcut_source(400, epoch).is_some();
        assert!(valid() && valid());
        camera.camera.lock().unwrap().switching = true;
        assert!(!valid());
        camera.camera.lock().unwrap().switching = false;
        *camera.before_input.lock().unwrap() = Some(before);
        assert!(!valid());
        camera.before_input.lock().unwrap().take();
        let mut newer = frame;
        newer.number += 1;
        camera.frames.lock().unwrap().push_back(newer);
        assert!(!valid());
        camera.invalid_through.store(401, AtomicOrdering::Release);
        assert!(camera.shortcut_source(401, epoch).is_none());
    }
}
