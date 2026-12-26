//! Opt-in Windows test for the same public actions used by the control bar.
//! The PowerShell harness supplies an isolated, initially minimized form.
#![cfg(all(windows, feature = "desktop-control"))]

use nexa_core::activity::ActivityRuntime;
use nexa_core::app_settings::ComputerUseMode;
use nexa_core::db::Database;
use nexa_core::tools::computer_use_tool::fast_live::Desktop;
use nexa_core::tools::{default_tool_registry, ToolExecutionContext};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

// Exercise the same ledger as a live request. This test uses no provider
// keys, never sends an image and has access only to the isolated fixture.
async fn check_dispatch(name: &str, fixture_pid: u32, x: u32, y: u32) {
    use nexa_core::agent::{
        AgentConfig, CancellationToken, ExternalToolSession, ExternalToolSessionInput,
    };
    use nexa_core::approval::{
        ApprovalDecision, SessionApprovalStore, ToolApprovalMode, ToolPermissionKey,
    };
    use nexa_core::conversation::{ConversationMessage, CreateConversationInput};
    use nexa_core::llm::{Role, ToolCallRequest};
    let camera = Arc::new(nexa_core::tools::computer_use_tool::fast_live::Desktop::default());
    let tools = default_tool_registry()
        .with_computer_use_mode(ComputerUseMode::Fast)
        .with_nexa_desktop(camera.clone(), false);
    let store = SessionApprovalStore::default();
    let prompts = Arc::new(std::sync::Mutex::new(Vec::new()));
    let prompted = prompts.clone();
    let db = Arc::new(Database::open_memory().unwrap());
    let conversation = db
        .create_conversation(&CreateConversationInput {
            provider: "live".into(),
            model: "fixture".into(),
            system_prompt: None,
            collection_context: None,
            project_id: None,
            persona_id: None,
        })
        .unwrap();
    let user = ConversationMessage {
        id: "fixture-request".into(),
        conversation_id: conversation.id.clone(),
        role: Role::User,
        content: "Return to the desktop test form and inspect the screen".into(),
        tool_call_id: None,
        tool_calls: vec![],
        artifacts: None,
        token_count: 1,
        created_at: String::new(),
        sort_order: 0,
        thinking: None,
        image_attachments: None,
    };
    db.add_message(&user).unwrap();
    let turn = db
        .create_conversation_turn(&conversation.id, &user.id, None)
        .unwrap();
    db.create_agent_task_run(
        &conversation.id,
        &turn.id,
        &user.id,
        &user.content,
        Some("live"),
        Some("fixture"),
    )
    .unwrap();
    let (events, mut rx) = tokio::sync::mpsc::channel(256);
    let session = ExternalToolSession::new(ExternalToolSessionInput {
        runtime_provider: "live".into(),
        tools,
        config: AgentConfig {
            model: Some("fixture".into()),
            tool_approval_mode: ToolApprovalMode::Ask,
            require_tool_confirmation: true,
            ..AgentConfig::default()
        },
        db: db.clone(),
        conversation_id: conversation.id.clone(),
        turn_id: turn.id,
        tool_scope: None,
        next_sort_order: 1,
        user_prompt: user.content,
        events,
        cancellation: CancellationToken::new(),
        approval: Arc::new(move |req| {
            let store = store.clone();
            let prompted = prompted.clone();
            Box::pin(async move {
                let key = ToolPermissionKey::from_request(&req);
                if store.resolve(&key) == Some(ApprovalDecision::AllowSession) {
                    return ApprovalDecision::AllowOnce;
                }
                prompted.lock().unwrap().push(req.target_kind.clone());
                if req.target_kind == "desktop_submission" {
                    return ApprovalDecision::Deny;
                }
                if req.target_kind == "desktop_session_control" {
                    // Real approval can easily exceed the six-second visual TTL.
                    tokio::time::sleep(Duration::from_millis(6500)).await;
                    assert_foreground(fixture_pid);
                }
                if matches!(
                    req.target_kind.as_str(),
                    "desktop_session_control" | "desktop_session_view"
                ) {
                    store.set(&req.permission_key, ApprovalDecision::AllowSession);
                    ApprovalDecision::AllowSession
                } else {
                    ApprovalDecision::AllowOnce
                }
            })
        }),
        visual_interpreter: None,
        native_vision: true,
    })
    .unwrap();
    let request = |id: &str, args: serde_json::Value| ToolCallRequest {
        id: id.into(),
        name: "computer_use".into(),
        arguments: args.to_string(),
        thought_signature: None,
    };
    let observed = session
        .execute(request("first", json!({"action":"observe"})))
        .await
        .unwrap();
    assert!(!observed.result.is_error, "{}", observed.result.content);
    assert!(
        !observed.visual_parts.is_empty(),
        "desktop frame missing from model channel"
    );
    let look = session
        .execute(request(
            "panorama",
            json!({"action":"look","view":"desktop"}),
        ))
        .await
        .unwrap();
    assert!(!look.result.is_error, "{}", look.result.content);
    let app =
        json!({"action":"open_app","app":name,"frame":301,"submit":false,"more":true,"x":null});
    let opened = session.execute(request("next", app.clone())).await.unwrap();
    assert!(!opened.result.is_error, "{}", opened.result.content);
    assert!(!opened.visual_parts.is_empty());
    let duplicate = session.execute(request("next", app)).await.unwrap();
    assert!(
        duplicate.visual_parts.is_empty(),
        "a duplicate should not capture or submit a second image"
    );
    for key in ["home", "end"] {
        assert_foreground(fixture_pid);
        let frame = camera.publish_latest().expect("missing fixture frame");
        let action = json!({"action":"press","key_sequence":key,"frame":frame});
        assert_eq!(camera.receiver(&action).unwrap().1, fixture_pid);
        let outcome = session.execute(request(key, action)).await.unwrap();
        assert!(!outcome.result.is_error, "{}", outcome.result.content);
        assert!(camera.publish_latest().unwrap() > frame);
    }
    let frame = camera.publish_latest().unwrap();
    let guide = json!({"action":"highlight","highlight_style":"arrow","x":x,"y":y,"frame":frame});
    assert_eq!(camera.receiver(&guide).unwrap().1, fixture_pid);
    let guided = session.execute(request("guide", guide)).await.unwrap();
    assert!(!guided.result.is_error, "{}", guided.result.content);
    assert!(
        guided.visual_parts.is_empty(),
        "a guide must not disclose new pixels"
    );
    assert_eq!(camera.publish_latest(), Some(frame));
    assert_foreground(fixture_pid);
    let write = json!({"action":"click","frame":frame,"x":x,"y":y,"text":"line one\nline two","intent":"draft"});
    assert_eq!(camera.receiver(&write).unwrap().1, fixture_pid);
    let written = session.execute(request("draft", write)).await.unwrap();
    assert!(!written.result.is_error, "{}", written.result.content);
    let frame = camera.publish_latest().unwrap();
    let send = json!({"action":"click","frame":frame,"x":x,"y":y});
    assert_eq!(camera.receiver(&send).unwrap().1, fixture_pid);
    let denied = session
        .execute(request("possible-send", send))
        .await
        .unwrap();
    assert!(
        denied.result.is_error,
        "an unlabelled click bypassed the draft review"
    );
    let mut dialogs = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let nexa_core::agent::AgentEvent::ApprovalRequested { request } = event {
            dialogs.push(request.target_kind);
        }
    }
    assert_eq!(
        dialogs,
        *prompts.lock().unwrap(),
        "cached grants flashed an extra approval"
    );
    assert_eq!(
        *prompts.lock().unwrap(),
        [
            "desktop_session_view",
            "installed_desktop_launch",
            "desktop_session_control",
            "desktop_view_action",
            "desktop_submission"
        ]
    );
    let messages = db.get_messages(&conversation.id).unwrap();
    assert_eq!(messages.iter().filter(|m| m.role == Role::User).count(), 1);
    let stored = serde_json::to_string(&messages).unwrap();
    assert!(!stored.contains("/9j/") && !stored.contains("\"base64\""));
    println!("6.5s approval, one view grant and one navigation grant across fresh frames. No replay or persistent screen payload.");
}

fn assert_foreground(expected_pid: u32) {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
    assert_eq!(pid, expected_pid, "Focus is not on the isolated fixture");
}

type TestWindow = (u64, u32);

fn assert_fixture_pair((from, pid): TestWindow, to: TestWindow) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindow, GetWindowLongPtrW, IsWindowVisible, GWL_EXSTYLE, GW_HWNDNEXT, GW_OWNER,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };
    assert_foreground(pid);
    let mut current = unsafe { GetForegroundWindow() };
    assert_eq!(current.0 as usize as u64, from);
    // Stop before issuing any shortcut if another application intervened.
    for _ in 0..128 {
        current = unsafe { GetWindow(current, GW_HWNDNEXT) }.expect("Fixture is not adjacent");
        if unsafe {
            !IsWindowVisible(current).as_bool()
                || GetWindow(current, GW_OWNER).is_ok()
                || GetWindowLongPtrW(current, GWL_EXSTYLE) as u32
                    & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0)
                    != 0
        } {
            continue;
        }
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(current, Some(&mut owner)) };
        assert_eq!((current.0 as usize as u64, owner), to);
        return;
    }
    panic!("Missing second fixture window");
}

// Exercise the same two Windows session adapters as the text and voice bar.
// Both forms belong to this temporary process. No text is sent in this phase.
async fn check_switch(
    dir: &std::path::Path,
    pid: u32,
    db: &Database,
    activities: &ActivityRuntime,
) {
    assert_foreground(pid);
    std::fs::write(dir.join("start-switch"), "").unwrap();
    let mut pair = vec![];
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        if let Ok(values) = std::fs::read_to_string(dir.join("windows")) {
            pair = values
                .split_whitespace()
                .map(|s| s.parse::<u64>().unwrap())
                .collect();
            if pair.len() == 2 && unsafe { GetForegroundWindow() }.0 as usize as u64 == pair[1] {
                break;
            }
        }
    }
    assert_eq!(
        pair.len(),
        2,
        "The fixture lost focus or could not create its second window"
    );
    round_trip((pair[0], pid), (pair[1], pid), db, activities).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "interactive, use scripts/test-nexa-desktop.ps1 -CrossAppOnly"]
async fn alt_tab_between_two_disposable_applications() {
    let dir = std::path::PathBuf::from(std::env::var_os("NEXA_DESKTOP_FIXTURE").unwrap());
    let window = |role: &str| -> TestWindow {
        let raw = std::fs::read_to_string(dir.join(role)).unwrap();
        let (hwnd, pid) = raw.split_once(' ').unwrap();
        (hwnd.parse().unwrap(), pid.parse().unwrap())
    };
    let editor = window("editor");
    let other = window("reference");
    assert_ne!(editor.1, other.1);
    let db = Database::open_memory().unwrap();
    let activities = ActivityRuntime::with_database(db.clone()).unwrap();
    round_trip(editor, other, &db, &activities).await;
}

async fn round_trip(
    editor: TestWindow,
    other: TestWindow,
    db: &Database,
    activities: &ActivityRuntime,
) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU, VK_TAB};
    assert_ne!(editor, other);
    tokio::time::sleep(Duration::from_millis(220)).await;
    let mut origin = None;
    for (live, from, to) in [(false, other, editor), (true, editor, other)] {
        assert_fixture_pair(from, to);
        let camera = Arc::new(Desktop::default());
        let tools = default_tool_registry()
            .with_computer_use_mode(ComputerUseMode::Fast)
            .with_nexa_desktop(camera.clone(), live);
        camera.sample().unwrap();
        let before = camera.publish_latest().unwrap();
        let chord = |frame| json!({"action":"press","key_sequence":"alt+tab","frame":frame});
        let args = chord(before);
        let receiver = camera.receiver(&args).unwrap();
        assert_eq!((receiver.0, receiver.1), from);
        if !live {
            origin = Some(receiver);
        }
        let raw = args.to_string();
        let id = if live { "switch-live" } else { "switch-text" };
        let execute = async {
            let result = tools
                .execute(
                    "computer_use",
                    ToolExecutionContext::new(id, &raw, db, &[])
                        .with_conversation_id(Some("desktop-switch-fixture"))
                        .with_activity_runtime(activities),
                )
                .await
                .unwrap();
            assert!(!result.is_error, "{id}: {}", result.content);
            let output = result.output_channels();
            if live {
                assert!(output.attachments.is_empty());
                camera.readback().await.unwrap().number
            } else {
                assert_eq!(output.attachments.len(), 1);
                output.data.unwrap()["frame"].as_u64().unwrap()
            }
        };
        assert_fixture_pair(from, to);
        let after = if live {
            let producer = async {
                loop {
                    tokio::time::sleep(Duration::from_millis(75)).await;
                    camera.sample().unwrap();
                    camera.publish_latest();
                }
            };
            tokio::select! {
                n = execute => n,
                _ = producer => unreachable!(),
                _ = tokio::time::sleep(Duration::from_secs(6)) => panic!("Live switch timed out"),
            }
        } else {
            execute.await
        };
        assert_foreground(to.1);
        assert_eq!(unsafe { GetForegroundWindow() }.0 as usize as u64, to.0);
        assert!(after > before);
        assert!(
            camera.receiver(&args).is_none(),
            "The source frame was reusable"
        );
        let arrived = camera.receiver(&chord(after)).unwrap();
        assert_eq!((arrived.0, arrived.1), to);
        if live {
            assert_eq!(
                Some(arrived),
                origin,
                "Return reached a different process instance"
            );
        }
        if from.1 == to.1 {
            assert_eq!(arrived.2, receiver.2);
        }
        for key in [VK_MENU, VK_TAB] {
            assert!(
                unsafe { GetAsyncKeyState(key.0 as i32) } >= 0,
                "A switch key is still held"
            );
        }
    }
    println!(
        "Verified native Alt+Tab to the second form and back, including text and live readback."
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "interactive, use scripts/test-nexa-desktop.ps1 to provide the disposable application"]
async fn one_tool_launches_and_types_into_a_verified_fixture() {
    let dir = std::path::PathBuf::from(std::env::var_os("NEXA_DESKTOP_FIXTURE").unwrap());
    let name = std::fs::read_to_string(dir.join("name")).unwrap();
    let name = name.trim();
    assert!(name.starts_with("NexaForm") && name.chars().all(|c| c.is_ascii_alphanumeric()));
    let target = std::fs::read_to_string(dir.join("target")).unwrap();
    let info: Vec<u32> = target
        .split_whitespace()
        .map(|v| v.parse().unwrap())
        .collect();
    let pid = info[0];
    let db = Database::open_memory().unwrap();
    let activities = ActivityRuntime::with_database(db.clone()).unwrap();
    let camera = Arc::new(Desktop::default());
    let tools = default_tool_registry()
        .with_computer_use_mode(ComputerUseMode::Fast)
        .with_nexa_desktop(camera.clone(), false);
    let defs = tools.definitions();
    assert_eq!(defs.len(), 1);
    assert_eq!(defs[0].name, "computer_use");
    let run = |id: &'static str, args: serde_json::Value| {
        let (db, tools, activities) = (&db, &tools, &activities);
        if matches!(args["action"].as_str(), Some("click" | "drag" | "move")) {
            // An always-on-top window can cover a point while the fixture
            // still owns the foreground. Require the actual pixel receiver.
            assert_foreground(pid);
            let hwnd = unsafe { GetForegroundWindow() }.0 as usize as u64;
            assert_eq!(
                camera.receiver(&args).map(|r| (r.0, r.1)),
                Some((hwnd, pid)),
                "The fixture is covered or focus moved"
            );
        }
        async move {
            let raw = args.to_string();
            let result = tools
                .execute(
                    "computer_use",
                    ToolExecutionContext::new(id, &raw, db, &[])
                        .with_conversation_id(Some("desktop-fixture"))
                        .with_activity_runtime(activities),
                )
                .await
                .unwrap();
            assert!(!result.is_error, "{id}: {}", result.content);
            let out = result.output_channels();
            assert_eq!(out.attachments.len(), 1);
            assert_eq!(out.attachments[0].mime_type, "image/jpeg");
            (
                out.display_content,
                out.data.unwrap()["frame"].as_u64().unwrap(),
            )
        }
    };
    let (_, first) = run("overview", json!({"action":"observe"})).await;
    let (_, full) = run("full", json!({"action":"look","view":"desktop"})).await;
    let (_, detail) = run(
        "inspect",
        json!({"action":"look","frame":full,"view":"detail","x":500,"y":500}),
    )
    .await;
    assert!(first < full && full < detail);
    let start = Instant::now();
    let (status, frame) = run(
        "open",
        json!({"action":"open_app","app":name,"frame":detail,"x":null,"submit":false}),
    )
    .await;
    println!("Open app including post-action frame {:?}", start.elapsed());
    assert_eq!(status, "window_activated");
    assert_foreground(pid);
    // Move inside the same verified disposable editor first. No other
    // application can be selected by the benchmark.
    let start = Instant::now();
    let motion: Vec<i32> = std::fs::read_to_string(dir.join("motion-target"))
        .unwrap()
        .split_whitespace()
        .map(|s| s.parse().unwrap())
        .collect();
    assert_eq!(motion.len(), 5);
    let (_, hovered) = run(
        "hover",
        json!({"action":"move","frame":frame,"x":motion[0],"y":motion[1]}),
    )
    .await;
    println!("Pointer move including fresh view {:?}", start.elapsed());
    assert!(hovered > frame);
    let cursor = || {
        let mut point = windows::Win32::Foundation::POINT::default();
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point) }.unwrap();
        (point.x, point.y)
    };
    let location = cursor();
    let (_, aim) = run(
        "preview",
        json!({"action":"look","view":"aim","frame":hovered,"x":info[1],"y":info[2]}),
    )
    .await;
    assert_eq!(cursor(), location);
    let (_, tip) = run("mouse", json!({"action":"look","view":"pointer"})).await;
    assert_eq!(cursor(), location);
    let (_, active) = run("return", json!({"action":"look","view":"active"})).await;
    assert!(hovered < aim && aim < tip && tip < active);
    assert!(!dir.join("receipt").exists());
    println!("Aim and pointer crops returned fresh frames without moving the cursor or submitting input.");
    std::fs::write(dir.join("measure"), "").unwrap();
    let start = Instant::now();
    let (_,after)=run("fill",json!({"action":"click","frame":active,"x":info[1],"y":info[2],"text":"Nexa test 123","submit":true})).await;
    assert!(after > active);
    let elapsed = start.elapsed();
    tokio::time::sleep(Duration::from_millis(180)).await;
    let value = std::fs::read_to_string(dir.join("receipt")).unwrap();
    assert_eq!(value.trim(), "1 Nexa test 123");
    let path: Vec<Vec<i32>> = std::fs::read_to_string(dir.join("trajectory"))
        .unwrap()
        .lines()
        .map(|line| {
            line.split_whitespace()
                .map(|s| s.parse().unwrap())
                .collect()
        })
        .collect();
    let (down, moves) = path.split_last().unwrap();
    assert_eq!(down.len(), 5);
    assert_eq!(
        &down[1..3],
        &down[3..5],
        "physical cursor disagrees with MouseDown"
    );
    assert!(
        (down[1] - motion[2]).abs() <= motion[4] && (down[2] - motion[3]).abs() <= motion[4],
        "actual press missed the designated center"
    );
    let waypoints = moves
        .iter()
        .map(|p| (p[1], p[2]))
        .filter(|&p| p != (down[1], down[2]))
        .collect::<std::collections::HashSet<_>>();
    assert!(
        waypoints.len() >= 3,
        "The real pointer jumped to the click: {path:?}"
    );
    let flight = down[0] - moves[0][0];
    assert!(
        flight >= 20,
        "Movement must span multiple compositor frames: {path:?}"
    );
    println!("Observed {} distinct intermediate MouseMove points over {flight} ms, expected center=({},{}), OS cursor and MouseDown=({},{})",waypoints.len(),motion[2],motion[3],down[1],down[2]);
    println!("Click, type and submit in one model call {:?}", elapsed);
    assert_foreground(pid);
    let start = Instant::now();
    let (_, modified) = run(
        "modified",
        json!({"action":"click","frame":after,"x":info[1],"y":info[2],"modifiers":["ctrl"]}),
    )
    .await;
    println!("Ctrl+click including fresh view {:?}", start.elapsed());
    assert!(dir.join("ctrl-click").is_file());
    assert_foreground(pid);
    run("drag",json!({"action":"drag","frame":modified,"x":info[1],"y":info[2],"to_x":info[1]+18,"to_y":info[2],"modifiers":["shift"]})).await;
    assert!(dir.join("shift-drag").is_file());
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_SHIFT};
    for key in [VK_CONTROL, VK_SHIFT] {
        assert!(
            unsafe { GetAsyncKeyState(key.0 as i32) } >= 0,
            "a modifier remained pressed"
        );
    }
    println!("Verified Ctrl+Click and Shift+Drag, with both modifiers released.");
    let (status, _) = run(
        "missing",
        json!({"action":"open_app","app":"NexaNotInstalled6d8b8eb0"}),
    )
    .await;
    assert!(status.starts_with("app_not_found_in_catalog"));
    check_dispatch(name, pid, info[1], info[2]).await;
    assert_eq!(
        std::fs::read_to_string(dir.join("receipt")).unwrap().trim(),
        "1 Nexa test 123"
    );
    assert!(
        dir.join("shift-enter").is_file(),
        "a line break must use Shift+Enter"
    );
    check_switch(&dir, pid, &db, &activities).await;
}
