//! Only the synthetic chat in scripts/test-nexa-pointer.ps1 is eligible.
//! Numbered frames are decoded in memory and never logged or sent.
use super::*;
use base64::Engine;
use nexa_core::browser_runtime::ForegroundInputWatch;
use std::path::PathBuf;
use windows::Win32::{
    Foundation::POINT,
    UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
    UI::WindowsAndMessaging::{GetAncestor, GetWindowTextW, WindowFromPoint, GA_ROOT},
};

/// A short-lived, untitled WS_EX_NOACTIVATE notification is an independent
/// top-level receiver above a disposable window from the same test app.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "interactive, use scripts/test-nexa-pointer.ps1 -PopupOnly"]
async fn transient_notice_receives_one_click_without_taking_focus() {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindow, GetWindowLongPtrW, GWL_EXSTYLE, GW_OWNER, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };
    let dir = PathBuf::from(std::env::var_os("NEXA_POINTER_FIXTURE").unwrap());
    let tag = dir.file_name().unwrap().to_str().unwrap();
    assert!(tag.starts_with("NexaPointer") && tag.len() == 43);
    assert!(dir.join("popup-only").is_file());
    let owner = fixture_window(&dir, "window");
    let watch = ForegroundInputWatch::start().unwrap();
    let check = || {
        assert!(
            !watch.changed() && !dir.join("lost").exists(),
            "focus or input changed"
        );
        assert_active(owner);
        let mut title = [0u16; 64];
        let n = unsafe { GetWindowTextW(GetForegroundWindow(), &mut title) } as usize;
        assert_eq!(String::from_utf16_lossy(&title[..n]), tag);
    };
    let db = Database::open_memory().unwrap();
    let activities = ActivityRuntime::with_database(db.clone()).unwrap();
    let camera = Arc::new(Desktop::default());
    let tools = default_tool_registry()
        .with_computer_use_mode(ComputerUseMode::Fast)
        .with_nexa_desktop(camera.clone(), false);
    check();
    let began = Instant::now();
    std::fs::write(dir.join("show"), b"1").unwrap();
    while !dir.join("popup").is_file() {
        check();
        assert!(
            began.elapsed() < Duration::from_secs(2),
            "notification did not appear"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let popup = fixture_window(&dir, "popup");
    assert_eq!(popup.1, owner.1);
    assert_ne!(popup.0, owner.0);
    let (px, py) = {
        let raw = std::fs::read_to_string(dir.join("point")).unwrap();
        let (x, y) = raw.trim().split_once(' ').unwrap();
        (x.parse::<i32>().unwrap(), y.parse::<i32>().unwrap())
    };
    let hit = || {
        check();
        assert_eq!(fixture_window(&dir, "popup"), popup);
        let (root, parent, title, styles) = unsafe {
            let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            assert!(!previous.0.is_null());
            let root = GetAncestor(WindowFromPoint(POINT { x: px, y: py }), GA_ROOT);
            let parent = GetWindow(root, GW_OWNER);
            let styles = GetWindowLongPtrW(root, GWL_EXSTYLE) as u32;
            let mut title = [0u16; 2];
            let len = GetWindowTextW(root, &mut title);
            SetThreadDpiAwarenessContext(previous);
            (root, parent, len, styles)
        };
        assert_eq!(
            root.0 as usize as u64, popup.0,
            "another surface covers the notification"
        );
        assert_eq!(parent.unwrap().0 as usize as u64, owner.0);
        assert_eq!(title, 0);
        let required = WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0;
        assert_eq!(styles & required, required);
    };
    tokio::time::sleep(Duration::from_millis(140)).await;
    let mut frame = 0;
    for (step, expected) in [("initial", [43u8, 91, 198]), ("notice", [31, 165, 112])] {
        hit();
        let args = if frame == 0 {
            json!({"action":"observe"})
        } else {
            let (x, y) = point(&camera.frame_metadata(frame).unwrap(), px, py);
            let args = json!({"action":"click","frame":frame,"x":x,"y":y,"button":"left","click_count":1,"wait_ms":150});
            assert!(
                camera.receiver(&args).is_some_and(|w| (w.0, w.1) == popup),
                "wrong published receiver"
            );
            assert!(
                began.elapsed() < Duration::from_secs(4),
                "popup too close to expiry"
            );
            assert!(!dir.join("buttons").exists(), "unexpected earlier input");
            args
        };
        let raw = args.to_string();
        hit();
        let result = tools
            .execute(
                "computer_use",
                ToolExecutionContext::new(step, &raw, &db, &[])
                    .with_conversation_id(Some("pointer-notice-fixture"))
                    .with_activity_runtime(&activities),
            )
            .await
            .unwrap();
        hit();
        assert!(!result.is_error, "{step}: input or capture failed");
        let out = result.output_channels();
        let data = out.data.as_ref().unwrap();
        let next = data["frame"].as_u64().unwrap();
        assert!(next > frame && out.attachments.len() == 1);
        let meta = camera.frame_metadata(next).unwrap();
        let jpeg = base64::engine::general_purpose::STANDARD
            .decode(out.attachments[0].data["base64"].as_str().unwrap())
            .unwrap();
        let image = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        // Away from the cursor marker. A masked or absent popup fails
        // before any input is attempted, even if an HWND was enumerated.
        let (x, y) = point(&meta, px + 78, py + 35);
        let color = image.get_pixel(
            (image.width() - 1) * x / 1000,
            (image.height() - 1) * y / 1000,
        );
        assert!(
            color
                .0
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) < 38),
            "{step}: popup paint missing"
        );
        if frame != 0 {
            let p = &data["pointerDispatch"];
            assert_eq!(p["requestedDelivered"], true);
            assert_eq!(p["buttonDown"], 1);
            assert_eq!(p["buttonUp"], 1);
            assert_eq!(p["moveEvents"], 1);
            assert!(p["firstButtonDownUs"].is_u64());
            assert_eq!(p["firstMoveUs"], p["firstButtonDownUs"]);
            assert_eq!(data["screenChanged"], true);
            assert_eq!(data["sameReceiver"], true);
            assert_eq!(data["inputEpochMatched"], true);
            assert_eq!(
                std::fs::read_to_string(dir.join("buttons")).unwrap(),
                "down\nup\n"
            );
            println!(
                "notification confirmed, first_button_us={} total_ms={}",
                p["firstButtonDownUs"],
                began.elapsed().as_millis()
            );
        }
        frame = next;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "interactive, use scripts/test-nexa-pointer.ps1 with the temporary chat"]
async fn chat_hover_clicks_double_click_and_wheel() {
    let dir = PathBuf::from(std::env::var_os("NEXA_POINTER_FIXTURE").unwrap());
    let tag = dir.file_name().unwrap().to_str().unwrap();
    assert!(tag.starts_with("NexaPointer") && tag.len() == 43);
    let target = fixture_window(&dir, "window");
    let origin = std::fs::read_to_string(dir.join("origin")).unwrap();
    let (left, top) = origin.split_once(' ').unwrap();
    let (left, top) = (left.parse::<i32>().unwrap(), top.parse::<i32>().unwrap());
    let watch = ForegroundInputWatch::start().unwrap();
    let check = |id: &str| {
        assert!(
            !dir.join("lost").exists() && !watch.changed(),
            "{id}: user takeover or focus loss"
        );
        assert_active(target);
        let mut title = [0u16; 64];
        let n = unsafe { GetWindowTextW(GetForegroundWindow(), &mut title) } as usize;
        assert!(
            String::from_utf16_lossy(&title[..n]) == tag,
            "{id}: fixture identity changed"
        );
    };
    let db = Database::open_memory().unwrap();
    let activities = ActivityRuntime::with_database(db.clone()).unwrap();
    let camera = Arc::new(Desktop::default());
    let tools = default_tool_registry()
        .with_computer_use_mode(ComputerUseMode::Fast)
        .with_nexa_desktop(camera.clone(), false);
    let mut frame = 0u64;
    tokio::time::sleep(Duration::from_millis(220)).await;
    // Every click moves onto a different row, changing the hover paint
    // between the source frame and the real button-down. Expected counters:
    // left down/up, right down/up, double-click, wheel detents, first message.
    let chat = [
        (
            "initial",
            -1,
            json!({"action":"observe"}),
            [0, 0, 0, 0, 0, 0, 0],
        ),
        (
            "move",
            0,
            json!({"action":"move","wait_ms":150}),
            [0, 0, 0, 0, 0, 0, 0],
        ),
        (
            "single",
            1,
            json!({"action":"click","wait_ms":150}),
            [1, 1, 0, 0, 0, 0, 0],
        ),
        (
            "left",
            2,
            json!({"action":"click","button":"left","wait_ms":150}),
            [2, 2, 0, 0, 0, 0, 0],
        ),
        (
            "right",
            3,
            json!({"action":"click","button":"right","wait_ms":150}),
            [2, 2, 1, 1, 0, 0, 0],
        ),
        (
            "double",
            4,
            json!({"action":"click","button":"left","click_count":2,"wait_ms":150}),
            [4, 4, 1, 1, 1, 0, 0],
        ),
        (
            "down",
            -1,
            json!({"action":"scroll","scroll_y":3,"wait_ms":500}),
            [4, 4, 1, 1, 1, 3, 3],
        ),
        (
            "up",
            -1,
            json!({"action":"scroll","scroll_y":-3,"wait_ms":500}),
            [4, 4, 1, 1, 1, 6, 0],
        ),
    ];
    // One unscored warm-up, then four passes over each of twelve cells.
    // Counterbalance the extra observe for each cell across successive passes.
    let grid = dir.join("grid").is_file();
    let mut cell = None;
    let mut hits = 0;
    let mut extra_ms = 0;
    let mut steps = vec![chat[0].clone()];
    if grid {
        for i in 0..=48 {
            if i > 0 && ((i - 1) % 2 + (i - 1) / 12) % 2 == 0 {
                steps.push(chat[0].clone());
            }
            steps.push(("grid", -1, json!({"action":"click","wait_ms":80}), [0; 7]));
        }
    } else {
        steps.extend(chat.into_iter().skip(1));
    }
    let center = |index: i32| (left + 110 + 160 * (index % 4), top + 80 + 130 * (index / 4));
    for (id, row, mut args, expected) in steps {
        println!("pointer_step={id} source_frame={frame}");
        check(id);
        if id != "initial" {
            let (px, py) = if grid {
                center(cell.take().expect("missing observed target"))
            } else if row >= 0 {
                (left + 175, top + 48 + 80 * row)
            } else {
                (left + 485, top + 205)
            };
            let (x, y) = point(&camera.frame_metadata(frame).unwrap(), px, py);
            args["frame"] = json!(frame);
            args["x"] = json!(x);
            args["y"] = json!(y);
            assert!(
                camera.receiver(&args).is_some_and(|r| (r.0, r.1) == target),
                "{id}: numbered target is covered or stale"
            );
            let root = unsafe {
                let previous =
                    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                assert!(!previous.0.is_null());
                let result = GetAncestor(WindowFromPoint(POINT { x: px, y: py }), GA_ROOT);
                SetThreadDpiAwarenessContext(previous);
                result
            };
            assert_eq!(
                root.0 as usize as u64, target.0,
                "{id}: another surface covers the point"
            );
        }
        let raw = args.to_string();
        let started = Instant::now();
        check(id);
        let result = tools
            .execute(
                "computer_use",
                ToolExecutionContext::new(id, &raw, &db, &[])
                    .with_conversation_id(Some("pointer-fixture"))
                    .with_activity_runtime(&activities),
            )
            .await;
        check(id);
        let events = std::fs::read_to_string(dir.join("events")).unwrap();
        let receipt: Vec<i32> = events
            .lines()
            .last()
            .unwrap()
            .split_whitespace()
            .skip(1)
            .map(|value| value.parse().unwrap())
            .collect();
        println!("step={id} elapsed_ms={} [hover,leftDown,leftUp,rightDown,rightUp,double,wheels,first,downRow,upRow,doubleRow]={receipt:?}",started.elapsed().as_millis());
        let result = result.unwrap_or_else(|_| panic!("{id}: dispatch error"));
        let out = result.output_channels();
        let data = out.data.as_ref().unwrap_or(&serde_json::Value::Null);
        println!(
            "step={id} error={} status={} next={} changed={} target_changed={} delivery={}",
            result.is_error,
            data["status"],
            data["frame"],
            data["screenChanged"],
            data["targetRegionChanged"],
            data["evidence"]["delivery"]
        );
        assert!(
            !result.is_error && out.attachments.len() == 1,
            "{id}: expected one post-action image. Native error={} events={}",
            if result.is_error {
                result.content.as_str()
            } else {
                "none"
            },
            data["pointerDispatch"]
        );
        if id != "initial" {
            let p = &data["pointerDispatch"];
            assert_eq!(
                p["requestedDelivered"], true,
                "{id}: missing actual input receipt"
            );
            match id {
                "single" | "left" | "right" | "double" | "grid" => {
                    let count = if id == "double" { 2 } else { 1 };
                    assert_eq!(p["buttonDown"], count);
                    assert_eq!(p["buttonUp"], count);
                    assert!(p["firstButtonDownUs"].is_u64());
                }
                "up" | "down" => {
                    assert!(p["firstWheelUs"].is_u64());
                    assert_eq!(p["wheelY"], if id == "down" { 3 } else { -3 });
                    assert_eq!(p["wheelX"], 0);
                }
                "move" => assert_eq!(p["buttonDown"], 0),
                _ => {}
            }
        }
        let next = data["frame"].as_u64().unwrap();
        assert!(next > frame, "{id}: stale image");
        frame = next;
        let meta = camera.frame_metadata(frame).unwrap();
        let jpeg = base64::engine::general_purpose::STANDARD
            .decode(out.attachments[0].data["base64"].as_str().unwrap())
            .unwrap();
        let image = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        if grid {
            let mut candidates = (0..12).filter(|&index| {
                let (px, py) = center(index);
                let (x, y) = point(&meta, px - 22, py - 22);
                let [r, g, b] = image
                    .get_pixel(
                        (image.width() - 1) * x / 1000,
                        (image.height() - 1) * y / 1000,
                    )
                    .0;
                (95..200).contains(&r) && g < 55 && b > 160
            });
            let seen = candidates.next().expect("target missing or masked");
            assert!(candidates.next().is_none(), "ambiguous target");
            if id == "grid" {
                let log = std::fs::read_to_string(dir.join("hits")).unwrap();
                assert_eq!(log.lines().count(), hits + 1);
                let receipt = log.lines().last().unwrap();
                println!("GRID {receipt} {extra_ms}");
                hits += 1;
                extra_ms = 0;
            } else {
                assert!(cell.is_none_or(|previous| previous == seen));
                extra_ms = started.elapsed().as_millis();
            }
            cell = Some(seen);
            continue;
        }
        assert_eq!(
            &receipt[1..8],
            &expected,
            "{id}: unexpected event counts or scroll offset"
        );
        if row >= 0 {
            assert_eq!(receipt[0], row, "{id}: wrong hover target");
            if row > 0 {
                assert_eq!(&receipt[8..10], &[row, row], "{id}: wrong button target");
            }
            if row == 4 {
                assert_eq!(receipt[10], row, "{id}: wrong double-click target");
            }
        }
        let (x, y, color) = if row >= 0 {
            (240, 48 + 80 * row, [32, 165, 112])
        } else {
            (
                610,
                44,
                if id == "down" {
                    [211, 106, 32]
                } else {
                    [66, 95, 202]
                },
            )
        };
        let (x, y) = point(&meta, left + x, top + y);
        let pixel = image.get_pixel(
            (image.width() - 1) * x / 1000,
            (image.height() - 1) * y / 1000,
        );
        assert!(
            pixel
                .0
                .into_iter()
                .zip(color)
                .all(|(a, b)| a.abs_diff(b) < 40),
            "{id}: hover highlight or scrolled message missing from fresh image"
        );
    }
}
