//! Opt-in, interactive Windows Start test. Send no Enter, external
//! requests or actual app launch. Only query a standard Windows app.
use super::*;
use nexa_core::browser_runtime::ForegroundInputWatch;
use serde_json::Value;

// Only click the test form. Neither the panel nor any notification is a
// click target. The second click must be backed by a new, usable frame.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "interactive, use scripts/test-nexa-desktop.ps1 -ShellOnly Start, Taskbar, Notifications or Background"]
async fn shell_then_two_clicks_in_a_visible_fixture() {
    use windows::Win32::{
        Foundation::{HWND, POINT, RECT},
        UI::{
            HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
            WindowsAndMessaging::{
                GetAncestor, GetPhysicalCursorPos, GetWindowRect, WindowFromPoint, GA_ROOT,
            },
        },
    };
    let dir = std::path::PathBuf::from(std::env::var_os("NEXA_DESKTOP_FIXTURE").unwrap());
    let top = fixture_window(&dir, "reference");
    let key = match std::fs::read_to_string(dir.join("shell")).unwrap().trim() {
        "Start" => "win",
        "Taskbar" => "win+t",
        "Notifications" => "win+n",
        "Background" => "button",
        _ => panic!("unknown panel"),
    };
    let background = key == "button";
    let role = if background { "editor" } else { "reference" };
    let receiver = fixture_window(&dir, role);
    let cursor = || {
        let mut pos = POINT::default();
        unsafe { GetPhysicalCursorPos(&mut pos) }.unwrap();
        (pos.x, pos.y)
    };
    let initial_cursor = cursor();
    let db = Database::open_memory().unwrap();
    let activity = ActivityRuntime::with_database(db.clone()).unwrap();
    let camera = Arc::new(Desktop::default());
    let tools = default_tool_registry()
        .with_computer_use_mode(ComputerUseMode::Fast)
        .with_nexa_desktop(camera.clone(), false);
    let watch = ForegroundInputWatch::start().unwrap();
    let mut frame = 0;
    for step in ["observe", "panel", "first", "second"] {
        assert!(!watch.changed());
        let args = match step {
            "observe" => {
                assert_active(top);
                json!({"action":"observe"})
            }
            "panel" => {
                assert_active(top);
                if background {
                    continue;
                }
                json!({"action":"press","frame":frame,"key_sequence":key})
            }
            _ => {
                assert_eq!(fixture_window(&dir, role), receiver);
                let (px, py, hit) = unsafe {
                    let old =
                        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                    assert!(!old.0.is_null());
                    let mut r = RECT::default();
                    let ok = GetWindowRect(HWND(receiver.0 as usize as *mut _), &mut r);
                    let x = r.left.midpoint(r.right);
                    let y = r.top.midpoint(r.bottom);
                    let root = GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT);
                    SetThreadDpiAwarenessContext(old);
                    ok.unwrap();
                    (x, y, root.0 as usize as u64)
                };
                assert_eq!(hit, receiver.0, "fixture is not exposed, refusing input");
                let (x, y) = point(&camera.frame_metadata(frame).unwrap(), px, py);
                let args = json!({"action":"click","frame":frame,"x":x,"y":y,"wait_ms":250});
                assert!(
                    camera
                        .receiver(&args)
                        .is_some_and(|w| (w.0, w.1) == receiver),
                    "visible fixture is not the published receiver"
                );
                args
            }
        };
        let raw = args.to_string();
        let result = tools
            .execute(
                "computer_use",
                ToolExecutionContext::new(step, &raw, &db, &[])
                    .with_conversation_id(Some("fast-control-shell-test"))
                    .with_activity_runtime(&activity),
            )
            .await
            .unwrap();
        let output = result.output_channels();
        let data = output.data.as_ref().unwrap_or(&Value::Null);
        println!(
            "{key}/{step}: delivery={} check={} shell={} route={} capture={}",
            data["evidence"]["delivery"],
            data["evidence"]["viewCheck"],
            data["shellTransition"],
            data["route"],
            data["captureFailure"]
        );
        assert!(!result.is_error, "{step}: {}", result.content);
        assert_eq!(output.attachments.len(), 1, "no numbered view");
        let next = data["frame"].as_u64().unwrap();
        assert!(next > frame && !watch.changed());
        if step == "panel" {
            assert_ne!(unsafe { GetForegroundWindow() }.0 as usize as u64, top.0);
            assert_eq!(data["evidence"]["uncertain"], false);
        }
        if matches!(step, "first" | "second") {
            if background {
                // Invoke may itself activate the button. It may not
                // route an action into an unrelated foreground.
                let root = unsafe { GetAncestor(GetForegroundWindow(), GA_ROOT) }.0 as usize as u64;
                assert!(root == top.0 || root == receiver.0);
                assert_eq!(
                    cursor(),
                    initial_cursor,
                    "UIA must leave the cursor untouched"
                );
                assert!(data["pointerDispatch"].is_null());
                assert_eq!(data["route"], "invoke_pattern");
            } else {
                assert_active(top);
                assert_eq!(data["pointerDispatch"]["buttonDown"], 1);
                assert_eq!(data["pointerDispatch"]["buttonUp"], 1);
            }
            assert_eq!(data["evidence"]["uncertain"], false);
            assert_eq!(
                std::fs::read_to_string(dir.join("count")).unwrap(),
                if step == "first" { "1" } else { "2" }
            );
        }
        frame = next;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "interactive, use scripts/test-nexa-desktop.ps1 -StartOnly"]
async fn visual_start_and_search_require_three_distinct_images() {
    let dir = std::path::PathBuf::from(std::env::var_os("NEXA_DESKTOP_FIXTURE").unwrap());
    let top = fixture_window(&dir, "reference");
    assert_foreground(top.1);
    verify_start(top, false).await;
}

/// Reproduce the bar asking Windows for Start while the user has not
/// focused an external editor. A separate application is not equivalent:
/// the host is deliberately marked observation-only in the inventory.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "interactive, opt in with NEXA_HOST_START_TEST=1"]
async fn start_from_read_only_host_uses_only_the_global_win_key() {
    run_host(false, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "interactive, opt in with NEXA_HOST_START_TEST=1"]
async fn start_from_excluded_control_bar_keeps_text_blocked() {
    run_host(true, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "interactive taskbar focus only, opt in with NEXA_HOST_START_TEST=1"]
async fn taskbar_focus_from_control_bar() {
    run_host(true, true).await;
}

async fn run_host(bar: bool, taskbar: bool) {
    use nexa_core::tools::computer_use_tool::register_desktop_status_window;
    use windows::{
        core::w,
        Win32::{
            Foundation::HWND, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*,
        },
    };
    assert_eq!(std::env::var("NEXA_HOST_START_TEST").as_deref(), Ok("1"));
    struct Host(u64, bool);
    impl Drop for Host {
        fn drop(&mut self) {
            if self.1 {
                register_desktop_status_window(0);
            }
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.0 as usize as *mut _)),
                    WM_CLOSE,
                    Default::default(),
                    Default::default(),
                );
            }
        }
    }
    unsafe extern "system" fn proc(
        hwnd: HWND,
        msg: u32,
        w: windows::Win32::Foundation::WPARAM,
        l: windows::Win32::Foundation::LPARAM,
    ) -> windows::Win32::Foundation::LRESULT {
        if msg == WM_DESTROY {
            unsafe {
                PostQuitMessage(0);
            }
        }
        unsafe { DefWindowProcW(hwnd, msg, w, l) }
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let ui = std::thread::spawn(move || unsafe {
        let class = WNDCLASSW {
            lpszClassName: w!("Tauri Window"),
            lpfnWndProc: Some(proc),
            hInstance: GetModuleHandleW(None).unwrap().into(),
            ..Default::default()
        };
        assert_ne!(RegisterClassW(&class), 0);
        let window = CreateWindowExW(
            WS_EX_APPWINDOW,
            class.lpszClassName,
            if bar {
                w!("Nexa Computer Use")
            } else {
                w!("Nexa desktop test")
            },
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            650,
            400,
            None,
            None,
            Some(class.hInstance),
            None,
        )
        .unwrap();
        let _ = SetForegroundWindow(window);
        tx.send(window.0 as usize as u64).unwrap();
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        UnregisterClassW(class.lpszClassName, Some(class.hInstance)).unwrap();
    });
    let own = Host(rx.recv_timeout(Duration::from_secs(5)).unwrap(), bar);
    if bar {
        register_desktop_status_window(own.0);
        let mut affinity = 0;
        unsafe { GetWindowDisplayAffinity(HWND(own.0 as usize as *mut _), &mut affinity) }.unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
    }
    tokio::time::sleep(Duration::from_millis(380)).await;
    let top = (own.0, std::process::id());
    assert_active(top);
    if taskbar {
        verify_taskbar(top).await;
    } else {
        verify_start(top, true).await;
    }
    drop(own);
    ui.join().unwrap();
}

// Independent local check for the synthetic query. No window titles,
// search results or field contents go to the test log.
fn exact_test_query(pid: u32) -> bool {
    use windows::Win32::{
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_MULTITHREADED,
        },
        UI::Accessibility::{
            CUIAutomation8, IUIAutomation, IUIAutomationValuePattern, UIA_ValuePatternId,
        },
    };
    let check = || -> windows::core::Result<bool> {
        unsafe {
            let client: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            let field = client.GetFocusedElement()?;
            if field.CurrentProcessId()? as u32 != pid
                || !field.CurrentHasKeyboardFocus()?.as_bool()
                || field.CurrentIsPassword()?.as_bool()
                || !matches!(
                    field.CurrentAutomationId()?.to_string().as_str(),
                    "SearchBox" | "SearchTextBox" | "SearchBoxTextBox"
                )
            {
                return Ok(false);
            }
            let text =
                field.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)?;
            Ok(text.CurrentValue()?.to_string() == "计算器")
        }
    };
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return false;
        }
        let matched = check().unwrap_or(false);
        CoUninitialize();
        matched
    }
}

async fn verify_taskbar(top: TestWindow) {
    let watch = ForegroundInputWatch::start().unwrap();
    let db = Database::open_memory().unwrap();
    let activity = ActivityRuntime::with_database(db.clone()).unwrap();
    let camera = Arc::new(Desktop::default());
    let tools = default_tool_registry()
        .with_computer_use_mode(ComputerUseMode::Fast)
        .with_nexa_desktop(camera.clone(), false);
    let mut n = 0u64;
    for step in ["desktop", "taskbar"] {
        assert!(!watch.changed());
        assert_active(top);
        let raw = if n == 0 {
            json!({"action":"observe"})
        } else {
            json!({"action":"press","frame":n,"key_sequence":"win+t"})
        }
        .to_string();
        let result = tools
            .execute(
                "computer_use",
                ToolExecutionContext::new(step, &raw, &db, &[])
                    .with_conversation_id(Some("fast-control-taskbar-test"))
                    .with_activity_runtime(&activity),
            )
            .await
            .unwrap();
        assert!(!result.is_error, "Unexpected failure during {step}");
        let output = result.output_channels();
        let data = output.data.as_ref().unwrap();
        println!(
            "step={step} taskbar={} changed={} images={} elapsed_ms={}",
            data["taskbarFocused"],
            data["screenChanged"],
            output.attachments.len(),
            data["elapsedMs"]
        );
        assert_eq!(output.attachments.len(), 1);
        if n == 0 {
            assert!(output.llm_content.contains("runningApps"));
        } else {
            assert_eq!(data["taskbarFocused"], true);
            assert_eq!(data["inputEpochMatched"], true);
            assert_eq!(data["baselineFrame"], n);
            assert_eq!(data["evidence"]["delivery"], "delivered");
        }
        n = data["frame"].as_u64().unwrap();
    }
}

async fn verify_start(top: TestWindow, own: bool) {
    let watch = ForegroundInputWatch::start().unwrap();
    let db = Database::open_memory().unwrap();
    let activity = ActivityRuntime::with_database(db.clone()).unwrap();
    let camera = Arc::new(Desktop::default());
    let tools = default_tool_registry()
        .with_computer_use_mode(ComputerUseMode::Fast)
        .with_nexa_desktop(camera.clone(), false);
    let mut frame = 0;
    for step in ["desktop", "start", "search", "query", "dismiss"] {
        assert!(!watch.changed(), "User took over");
        let surface = camera.start_surface(frame);
        let command = match step {
            "desktop" => json!({"action":"observe"}),
            "start" => {
                assert_eq!(unsafe { GetForegroundWindow() }.0 as usize as u64, top.0);
                assert_eq!(surface, None);
                if own {
                    assert!(camera
                        .receiver(&json!({"action":"type","frame":frame,"text":"test"}))
                        .is_none());
                }
                json!({"action":"press","key_sequence":"win","frame":frame})
            }
            "search" => {
                if surface == Some("search") && camera.start_search_ready(frame) {
                    continue;
                }
                assert!(
                    matches!(surface, Some("start" | "search")),
                    "Start not visible. Stop before any search."
                );
                json!({"action":"press","key_sequence":"win+s","frame":frame})
            }
            "query" => {
                assert_eq!(surface, Some("search"));
                assert!(
                    camera.start_search_ready(frame),
                    "No verified search field, refusing text."
                );
                json!({"action":"type","frame":frame,"text":"计算器"})
            }
            _ => {
                assert_eq!(surface, Some("search"));
                json!({"action":"press","key_sequence":"escape","frame":frame})
            }
        };
        let raw = command.to_string();
        let result = tools
            .execute(
                "computer_use",
                ToolExecutionContext::new(step, &raw, &db, &[])
                    .with_conversation_id(Some("fast-control-menu-test"))
                    .with_activity_runtime(&activity),
            )
            .await
            .unwrap();
        let output = result.output_channels();
        let data = output.data.as_ref().unwrap_or(&Value::Null);
        println!(
            "step={step} visible={} ready={} check={} capture={} images={}",
            data["startSurface"],
            data["startSearchReady"],
            data["evidence"]["viewCheck"],
            data["captureFailure"],
            output.attachments.len()
        );
        assert!(!result.is_error, "{step}: {}", result.content);
        if step == "dismiss" {
            assert_eq!(output.attachments.len(), 1, "No view after Escape");
            assert!(data["startSurface"].is_null(), "Search is still visible");
            break;
        }
        assert_eq!(output.attachments.len(), 1);
        let n = data["frame"].as_u64().unwrap();
        assert!(n > frame);
        if matches!(step, "start" | "search") {
            assert_eq!(data["startTransitionVerified"], true);
            assert_eq!(data["evidence"]["uncertain"], false);
        }
        if step == "query" {
            assert_eq!(data["screenChanged"], true);
            assert_eq!(data["startSurface"], "search");
            assert!(!watch.changed() && camera.start_search_ready(n));
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
            }
            assert!(
                pid != 0 && !watch.changed() && exact_test_query(pid),
                "Search did not receive the exact test query"
            );
        }
        frame = n;
    }
}
