//! Opt-in Windows integration checks for a machine with Google Chrome.
//! The new-window case is previewed only. The live test cannot start Chrome.
#![cfg(all(windows, feature = "desktop-control"))]

use nexa_core::db::Database;
use nexa_core::tools::desktop_automation_tool::{
    app_request, AppIndex, DesktopAutomationTool, BROWSER_REUSED,
};
use nexa_core::tools::{Tool, ToolExecutionContext};
use serde_json::{json, Value};
use windows::core::PWSTR;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

const SCOPE: &str = "chrome-reuse-test";

fn proposal(index: &AppIndex, command: &str) -> (Value, String, Value) {
    let app = app_request(command).expect("standalone command");
    let action = index
        .launch(SCOPE, command, &app)
        .expect("Chrome installed");
    assert!(action.get("args").is_none());
    let preview = DesktopAutomationTool
        .confirmation_message_in_context(&action, Some(SCOPE))
        .unwrap()
        .unwrap();
    let (question, fields) = preview.split_once('\n').unwrap();
    let fields: Value = serde_json::from_str(fields).unwrap();
    assert!(fields["executable"]
        .as_str()
        .unwrap()
        .to_lowercase()
        .ends_with(r"\chrome.exe"));
    (action, question.to_owned(), fields["args"].clone())
}

#[test]
#[ignore = "requires a real Windows Chrome installation, previews only"]
fn opening_current_and_requesting_a_new_window_have_distinct_approval_receipts() {
    let index = AppIndex::load().unwrap();
    for command in ["打开我的 Chrome", "帮我打开谷歌浏览器", "Open my Chrome"] {
        let (_, question, args) = proposal(&index, command);
        assert!(question.contains("current browser window"));
        assert_eq!(args, json!([]));
    }
    for command in [
        "打开一个新的 Chrome 窗口",
        "新开一个 Chrome 窗口",
        "Open a new Chrome window",
    ] {
        let (_, question, args) = proposal(&index, command);
        assert!(question.contains("new blank browser window"));
        assert_eq!(args, json!(["--new-window", "about:blank"]));
    }
}

#[tokio::test]
#[ignore = "requires the user's Chrome window in the foreground, never opens a new window"]
async fn returning_to_chrome_preserves_the_same_window_and_consumes_the_token() {
    let db = Database::open_memory().unwrap();
    let index = AppIndex::load().unwrap();
    let (action, question, args) = proposal(&index, "回到我正在用的 Chrome 窗口");
    assert!(question.contains("without opening"));
    assert_eq!(args, json!([]));
    let original = unsafe { GetForegroundWindow() };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(original, Some(&mut pid)) };
    assert_ne!(pid, 0);
    let mut path = vec![0u16; 32768];
    let mut size = path.len() as u32;
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).unwrap();
        let result = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut size,
        );
        CloseHandle(process).unwrap();
        result.unwrap();
    }
    assert!(
        String::from_utf16_lossy(&path[..size as usize])
            .to_lowercase()
            .ends_with(r"\chrome.exe"),
        "This opt-in test needs a foreground Chrome window"
    );
    let arguments = action.to_string();
    let result = DesktopAutomationTool
        .execute(
            ToolExecutionContext::new("return", &arguments, &db, &[])
                .with_conversation_id(Some(SCOPE)),
        )
        .await
        .unwrap();
    assert!(!result.is_error && result.content.starts_with(BROWSER_REUSED));
    let receipt = result.artifacts.unwrap();
    assert_eq!(receipt["launched"], false);
    assert_eq!(receipt["reusedWindow"], true);
    assert_eq!(receipt["windowId"], original.0 as usize as u64);
    let mut after = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut after)) };
    assert_eq!(pid, after);
    assert_eq!(unsafe { GetForegroundWindow() }, original);
    assert!(DesktopAutomationTool
        .confirmation_message_in_context(&action, Some(SCOPE))
        .is_err());
}
