//! Interactive opt-in check. Only point this at a disposable Chrome window.
//! No pages are navigated and no screenshot is saved or sent.
#![cfg(all(windows, feature = "desktop-control"))]

use nexa_core::db::Database;
use nexa_core::tools::{
    computer_use_tool::fast_live::Desktop, default_tool_registry, ToolExecutionContext,
};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

// Take focus through a real process-owned top-level control before sending
// keys, just as clicking the bar does. No hardcoded window id or app path.
fn check_panel_handoff() {
    use nexa_core::tools::computer_use_tool::{
        remember_fast_panel_focus, restore_fast_panel_focus,
    };
    use windows::core::w;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
        MOUSEINPUT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, DispatchMessageW, GetCursorPos, PeekMessageW,
        SetForegroundWindow, ShowWindow, WindowFromPoint, MSG, PM_REMOVE, SW_SHOW,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };
    let original = fixture_is_active();
    unsafe {
        let mut point = POINT::default();
        GetCursorPos(&mut point).unwrap();
        let panel = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("BUTTON"),
            w!("Nexa test input"),
            WS_POPUP,
            point.x - 80,
            point.y - 28,
            160,
            56,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        remember_fast_panel_focus(panel.0 as usize as u64);
        let _ = ShowWindow(panel, SW_SHOW);
        // A hidden test runner can supply SW_HIDE for the process's
        // first ShowWindow. Explicitly show this test window in that case.
        if !windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(panel).as_bool() {
            let _ = ShowWindow(panel, SW_SHOW);
        }
        let _ = SetForegroundWindow(panel);
        // A background test process may not take focus programmatically.
        // Exercise a genuine click only on the fixture's own button and
        // only with explicit permission from the interactive test runner.
        if GetForegroundWindow() != panel
            && std::env::var("NEXA_TEST_PANEL_CLICK").as_deref() == Ok("1")
        {
            let mut current = POINT::default();
            GetCursorPos(&mut current).unwrap();
            assert_eq!(WindowFromPoint(current), panel);
            assert_eq!(GetForegroundWindow().0 as usize as u64, original);
            let mouse = |flags| INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dwFlags: flags,
                        ..Default::default()
                    },
                },
            };
            assert_eq!(
                SendInput(
                    &[mouse(MOUSEEVENTF_LEFTDOWN), mouse(MOUSEEVENTF_LEFTUP)],
                    std::mem::size_of::<INPUT>() as i32
                ),
                2
            );
        }
        for _ in 0..30 {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            if GetForegroundWindow() == panel {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(GetForegroundWindow(), panel);
        assert!(restore_fast_panel_focus());
        assert!(!restore_fast_panel_focus());
        DestroyWindow(panel).unwrap();
    }
    assert_eq!(fixture_is_active(), original);
}

fn fixture_is_active() -> u64 {
    let expected: u64 = std::env::var("NEXA_TEST_CHROME_HWND")
        .unwrap()
        .parse()
        .unwrap();
    let pid: u32 = std::env::var("NEXA_TEST_CHROME_PID")
        .unwrap()
        .parse()
        .unwrap();
    let window = unsafe { GetForegroundWindow() };
    assert_eq!(
        window.0 as usize as u64, expected,
        "The disposable browser must be in front."
    );
    let mut owner = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
    assert_ne!(owner, 0);
    assert_eq!(owner, pid);
    expected
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires an isolated foreground Chrome profile and explicit fixture identifiers"]
async fn live_screen_keeps_sampling_while_opening_tabs_in_one_browser() {
    check_panel_handoff();
    let db = Database::open_memory().unwrap();
    let activities = nexa_core::activity::ActivityRuntime::with_database(db.clone()).unwrap();
    let registry = default_tool_registry();
    let screen = Arc::new(Desktop::default());
    let camera = screen.clone();
    let tick = tokio::spawn(async move {
        let mut timer = tokio::time::interval(Duration::from_millis(125));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut times = Vec::new();
        for n in 0..56 {
            timer.tick().await;
            let src = camera.clone();
            tokio::task::spawn_blocking(move || src.sample())
                .await
                .unwrap()
                .unwrap();
            times.push(Instant::now());
            if n % 3 == 0 {
                camera.publish_latest();
            }
        }
        times
    });
    tokio::time::sleep(Duration::from_millis(650)).await;
    let mut current = screen.publish_latest().unwrap();
    for mode in ["desktop", "detail", "active"] {
        screen
            .look(&serde_json::json!({"frame":current,"action":"look","view":mode,"x":510,"y":500}))
            .unwrap();
        let view = screen.readback().await.unwrap();
        assert!(view.number > current && !view.jpeg.is_empty());
        current = view.number;
    }
    let scope = "isolated-tab-probe";
    let mut last = 0;
    for (index, chord) in [
        "ctrl+t",
        "ctrl+shift+tab",
        "ctrl+tab",
        // Return to the original fixture. A never-navigated new tab
        // might not be recorded in the browser's closed-tab history.
        "ctrl+shift+tab",
        "ctrl+w",
        "ctrl+shift+t",
    ]
    .into_iter()
    .enumerate()
    {
        let target = fixture_is_active();
        let mut proposal =
            serde_json::json!({"frame":screen.publish_latest().unwrap(),"action":"press"});
        assert!(proposal["frame"].as_u64().unwrap() > last);
        last = proposal["frame"].as_u64().unwrap();
        proposal["key_sequence"] = chord.into();
        let action = screen.action(scope, proposal).unwrap();
        assert_eq!(action["target"]["window_id"], target);
        let args = action.to_string();
        let call = format!("tab-check-{index}");
        let start = Instant::now();
        let output = registry
            .execute(
                "computer_use",
                ToolExecutionContext::new(&call, &args, &db, &[])
                    .with_conversation_id(Some(scope))
                    .with_activity_runtime(&activities),
            )
            .await
            .unwrap();
        assert!(
            !output.is_error,
            "{}",
            output.content.chars().take(320).collect::<String>()
        );
        screen.delivered("press", false);
        let view = screen.readback().await.unwrap();
        assert!(view.number > last);
        assert_eq!(fixture_is_active(), target);
        println!(
            "step {} {chord}, fresh view, changed={}, elapsed {:?}",
            index + 1,
            view.changed,
            start.elapsed()
        );
        if chord == "ctrl+w" {
            // Give the external test observer a chance to sample after
            // close. The desktop runtime has no tab count dependency.
            tokio::time::sleep(Duration::from_millis(350)).await;
        }
    }
    let samples = tick.await.unwrap();
    let mut gaps: Vec<_> = samples
        .windows(2)
        .map(|p| p[1].duration_since(p[0]))
        .collect();
    gaps.sort();
    println!(
        "{} local samples, median gap {:?}, longest gap {:?}",
        samples.len(),
        gaps[gaps.len() / 2],
        gaps.last().unwrap()
    );
}

// This fixture knows the names of its own three local documents. It uses
// only the OS foreground title as an independent assertion. Neither a
// debugging port nor a browser extension participates in the test.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "interactive, starts a disposable local Chrome profile and sends tab shortcuts"]
async fn disposable_chrome_verifies_real_tab_close_restore_and_navigation() {
    use nexa_core::app_settings::ComputerUseMode;
    use nexa_core::tools::desktop_automation_tool::AppIndex;
    use std::process::{Child, Command};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowTextW, PostMessageW, WM_CLOSE};

    struct Browser {
        child: Child,
        hwnd: usize,
        token: String,
        _scratch: tempfile::TempDir,
    }

    fn owner(window: HWND) -> u32 {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
        pid
    }
    fn title(window: HWND) -> String {
        let mut buffer = [0u16; 256];
        let len = unsafe { GetWindowTextW(window, &mut buffer) };
        String::from_utf16_lossy(&buffer[..len.max(0) as usize])
    }
    impl Browser {
        fn active(&self) -> Option<char> {
            let front = unsafe { GetForegroundWindow() };
            assert_eq!(front.0 as usize, self.hwnd, "The fixture lost focus");
            assert_eq!(owner(front), self.child.id());
            let title = title(front);
            let page = title.strip_suffix(" - Google Chrome").unwrap_or(&title);
            if matches!(
                page,
                "New Tab" | "新标签页" | "新建标签页" | "新分頁" | "新しいタブ"
            ) {
                return Some('N');
            }
            title.strip_prefix(&self.token)?.chars().next()
        }
        async fn expect_tab(&self, expected: char) {
            let started = Instant::now();
            loop {
                if self.active() == Some(expected) {
                    return;
                }
                assert!(
                    started.elapsed() < Duration::from_secs(4),
                    "The expected document did not become active: {expected}"
                );
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        }
    }
    impl Drop for Browser {
        fn drop(&mut self) {
            let window = HWND(self.hwnd as *mut _);
            if self.hwnd != 0
                && matches!(self.child.try_wait(), Ok(None))
                && owner(window) == self.child.id()
            {
                let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                for _ in 0..50 {
                    if !matches!(self.child.try_wait(), Ok(None)) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(60));
                }
            }
            // Only this newly spawned process handle. A user's existing
            // browser is never selected by executable name or killed.
            if matches!(self.child.try_wait(), Ok(None)) {
                let _ = self.child.kill();
                let _ = self.child.wait();
            }
        }
    }

    let _ = AppIndex::cached().unwrap();
    let exe = std::path::PathBuf::from(std::env::var_os("ProgramFiles").unwrap())
        .join(r"Google\Chrome\Application\chrome.exe");
    let scratch = tempfile::tempdir().unwrap();
    let token = format!("NexaFixture{}-", uuid::Uuid::new_v4().simple());
    let mut command = Command::new(exe);
    command
        .arg(format!(
            "--user-data-dir={}",
            scratch.path().join("profile").display()
        ))
        .args([
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-networking",
            "--disable-sync",
            "--disable-extensions",
            "--new-window",
        ]);
    for (tab, color) in [('A', "skyblue"), ('B', "peachpuff"), ('C', "thistle")] {
        let document = scratch.path().join(format!("{tab}.html"));
        std::fs::write(&document, format!(
            "<!DOCTYPE html><title>{token}{tab}</title><body style='background:{color}'><h1>Local test {tab}</h1>"
        )).unwrap();
        command.arg(url::Url::from_file_path(document).unwrap().as_str());
    }
    let mut browser = Browser {
        child: command.spawn().unwrap(),
        hwnd: 0,
        token,
        _scratch: scratch,
    };
    let start = Instant::now();
    loop {
        let front = unsafe { GetForegroundWindow() };
        if owner(front) == browser.child.id() && title(front).starts_with(&browser.token) {
            browser.hwnd = front.0 as usize;
            break;
        }
        assert!(
            browser.child.try_wait().unwrap().is_none(),
            "Disposable browser exited"
        );
        assert!(
            start.elapsed() < Duration::from_secs(12),
            "The disposable profile did not get focus"
        );
        tokio::time::sleep(Duration::from_millis(60)).await;
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
    let db = Database::open_memory().unwrap();
    let activities = nexa_core::activity::ActivityRuntime::with_database(db.clone()).unwrap();
    let registry = default_tool_registry().with_computer_use_mode(ComputerUseMode::Fast);
    for live in [false, true] {
        let camera = Arc::new(Desktop::default());
        let adapter = registry.with_nexa_desktop(camera.clone(), live);
        camera.sample().unwrap();
        assert!(
            camera.foreground_browser_frame().is_none(),
            "An unpublished image cannot authorize a shortcut"
        );
        let mut frame = camera.publish_latest().unwrap();
        assert_eq!(camera.foreground_browser_frame(), Some(frame));
        for (index, (key, expected)) in [
            ("ctrl+1", 'A'),
            ("ctrl+tab", 'B'),
            ("ctrl+w", 'C'),
            ("ctrl+shift+t", 'B'),
            ("ctrl+shift+tab", 'A'),
            ("ctrl+9", 'C'),
            ("ctrl+t", 'N'),
            ("ctrl+w", 'C'),
            ("ctrl+2", 'B'),
        ]
        .into_iter()
        .enumerate()
        {
            assert!(matches!(browser.active(), Some('A' | 'B' | 'C' | 'N')));
            let args = serde_json::json!({"action":"press","frame":frame,"key_sequence":key});
            let receiver = camera.receiver(&args).unwrap();
            assert_eq!(
                (receiver.0, receiver.1),
                (browser.hwnd as u64, browser.child.id())
            );
            let raw = args.to_string();
            let id = format!("fixture-{live}-{index}");
            let execute = async {
                let result = adapter
                    .execute(
                        "computer_use",
                        ToolExecutionContext::new(&id, &raw, &db, &[])
                            .with_conversation_id(Some("isolated-three-tabs"))
                            .with_activity_runtime(&activities),
                    )
                    .await
                    .unwrap();
                assert!(
                    !result.is_error,
                    "Shortcut {key} failed: {}",
                    result.content
                );
                let output = result.output_channels();
                if live {
                    assert!(output.attachments.is_empty());
                    camera.readback().await.unwrap().number
                } else {
                    assert_eq!(output.attachments.len(), 1);
                    output.data.unwrap()["frame"].as_u64().unwrap()
                }
            };
            let next = if live {
                let mut interval = tokio::time::interval(Duration::from_millis(100));
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                let sample = async {
                    loop {
                        interval.tick().await;
                        // Match the production sampler. Debug JPEG encoding
                        // must not block foreground verification on this task.
                        let sampler = camera.clone();
                        tokio::task::spawn_blocking(move || {
                            sampler.sample().unwrap();
                            sampler.publish_latest();
                        })
                        .await
                        .unwrap();
                    }
                };
                tokio::select! {
                    number = execute => number,
                    _ = sample => unreachable!(),
                    _ = tokio::time::sleep(Duration::from_secs(9)) => panic!("No live readback for {key}"),
                }
            } else {
                execute.await
            };
            assert!(next > frame);
            assert!(
                camera.receiver(&args).is_none(),
                "Old input was still eligible after {key}"
            );
            browser.expect_tab(expected).await;
            let after =
                serde_json::json!({"frame":next,"action":"press","key_sequence":"ctrl+tab"});
            assert_eq!(camera.receiver(&after), Some(receiver));
            println!(
                "{} {key} -> {expected}, verified current document and fresh receiver",
                if live { "live" } else { "text" }
            );
            frame = next;
        }
    }
}
