//! Locate a single, explicitly named button after an authorized observation.
//! This is a proposal only. No UI text becomes an instruction or input.
//! If we cannot prove uniqueness, the model gets the original observation.
use super::{tool_dispatch::ToolDispatchSummary, ToolCallRequest};
use crate::tools::ToolRegistry;
use serde_json::{json, Value};

/// Fixed host facts for the offline report. Never include labels, arguments
/// or user text. A candidate and a dispatched proposal are distinct events.
pub(super) async fn record_control_stage(
    tx: &tokio::sync::mpsc::Sender<crate::agent::AgentEvent>,
    code: &'static str,
) {
    let _ = tx
        .send(crate::agent::AgentEvent::ControllerStatus {
            code: code.into(),
            content: code.into(),
            tone: Some("muted".into()),
        })
        .await;
}

#[derive(Debug, PartialEq)]
struct Button<'a> {
    label: &'a str,
    style: &'static str,
}

fn button(text: &str) -> Option<Button<'_>> {
    if text.len() > 256 || text.contains(['\n', '\r']) {
        return None;
    }
    let s = text
        .trim()
        .trim_end_matches(['？', '?', '。', '.', '!', '！']);
    let s = [
        "，不要点击",
        "，别点击",
        "，不要点",
        "，只标注",
        ", don't click",
        ", do not click",
    ]
    .iter()
    .find_map(|end| s.strip_suffix(end))
    .unwrap_or(s);
    let s = s.strip_prefix("请").unwrap_or(s).trim();
    let (label, style) = if let Some(name) = ["按钮在哪里", "按钮在哪儿", "按钮在哪", "按鈕在哪裡"]
        .iter()
        .find_map(|end| s.strip_suffix(end))
    {
        (name, "arrow")
    } else if let Some(body) = s.strip_suffix("按钮").or_else(|| s.strip_suffix("按鈕")) {
        [
            ("用箭头指向", "arrow"),
            ("帮我指出", "arrow"),
            ("指出", "arrow"),
            ("圈出", "ring"),
            ("标出", "arrow"),
            ("用箭頭指向", "arrow"),
            ("帮我标出", "arrow"),
        ]
        .into_iter()
        .find_map(|(prefix, style)| body.strip_prefix(prefix).map(|label| (label, style)))?
    } else {
        let body = s.get(..s.len().checked_sub(" button".len())?)?;
        if !s[body.len()..].eq_ignore_ascii_case(" button") {
            return None;
        }
        [
            ("where is the ", "arrow"),
            ("point to the ", "arrow"),
            ("circle the ", "ring"),
            ("show me where the ", "arrow"),
            ("highlight the ", "arrow"),
        ]
        .into_iter()
        .find_map(|(prefix, style)| {
            body.get(..prefix.len())?
                .eq_ignore_ascii_case(prefix)
                .then(|| (&body[prefix.len()..], style))
        })?
    };
    let label = label.trim();
    let label = [
        "当前屏幕上的",
        "当前屏幕的",
        "屏幕上的",
        "当前窗口中的",
        "画面上的",
    ]
    .iter()
    .find_map(|p| label.strip_prefix(p))
    .unwrap_or(label)
    .trim();
    let label = [("「", "」"), ("“", "”"), ("\"", "\""), ("【", "】")]
        .iter()
        .find_map(|(a, b)| label.strip_prefix(a)?.strip_suffix(b))
        .unwrap_or(label)
        .trim();
    if !(1..=32).contains(&label.chars().count())
        || !label
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        || label.chars().all(|c| c.is_numeric())
        || [
            "随后", "然后", "不要", "帮我", "并且", "但是", "再点", " and ", " then ", " or ",
        ]
        .iter()
        .any(|w| label.to_lowercase().contains(w))
    {
        return None;
    }
    Some(Button { label, style })
}

#[cfg(all(windows, feature = "desktop-control"))]
pub(super) fn is_button(words: &str) -> bool {
    button(words).is_some()
}

// Explicit single-button navigation only. Never extract an imperative from
// a question, a negation, a sequence, user preferences or an observed label.
fn navigation_label(words: &str) -> Option<&str> {
    if words.len() > 160 || words.chars().any(char::is_control) {
        return None;
    }
    let words = words
        .trim()
        .trim_end_matches(['。', '.', '!', '！'])
        .trim_end();
    let label = if let Some(body) = words
        .strip_suffix("按钮")
        .or_else(|| words.strip_suffix("按鈕"))
    {
        let body = [
            "请帮我",
            "請幫我",
            "帮我",
            "幫我",
            "麻烦你",
            "麻煩你",
            "请",
            "請",
        ]
        .into_iter()
        .find_map(|prefix| body.strip_prefix(prefix))
        .unwrap_or(body)
        .trim();
        [
            "点击",
            "點擊",
            "点开",
            "點開",
            "点一下",
            "點一下",
            "单击",
            "單擊",
            "点",
            "點",
        ]
        .into_iter()
        .find_map(|prefix| body.strip_prefix(prefix))?
    } else {
        let body = words.get(..words.len().checked_sub(" button".len())?)?;
        if !words[body.len()..].eq_ignore_ascii_case(" button") {
            return None;
        }
        let prefix = |s: &str, token: &str| {
            s.get(..token.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(token))
        };
        let body = if prefix(body, "please ") {
            &body[7..]
        } else {
            body
        };
        let verb = ["click on ", "click ", "press ", "tap "]
            .into_iter()
            .find(|v| prefix(body, v))?;
        let name = body[verb.len()..].trim();
        if prefix(name, "the ") {
            &name[4..]
        } else {
            name
        }
    }
    .trim();
    let label = [("「", "」"), ("“", "”"), ("\"", "\""), ("【", "】")]
        .into_iter()
        .find_map(|(a, b)| label.strip_prefix(a)?.strip_suffix(b))
        .unwrap_or(label)
        .trim();
    [
        "设置",
        "設置",
        "設定",
        "详情",
        "詳情",
        "详细信息",
        "詳細資訊",
        "关于",
        "關於",
        "Settings",
        "Preferences",
        "Details",
        "About",
    ]
    .iter()
    .any(|allowed| label.eq_ignore_ascii_case(allowed))
    .then_some(label)
}

pub(super) fn navigation_button(words: &str) -> bool {
    cfg!(all(windows, feature = "desktop-control")) && navigation_label(words).is_some()
}

#[cfg(any(test, all(windows, feature = "desktop-control")))]
fn navigation_frame(calls: &[ToolCallRequest], results: &[ToolDispatchSummary]) -> Option<u64> {
    let meta = trusted_result(calls, results)?;
    let call = calls.first()?;
    let args: Value = serde_json::from_str(&call.arguments).ok()?;
    let data = &meta["data"];
    if call.name != "computer_use"
        || call.id.is_empty()
        || args != json!({"action":"observe"})
        || data["status"] != "inspection"
        || data["fullDesktop"] != true
        || data["cropped"] != false
        || data["evidence"]["delivery"] != "not_sent"
        || data["evidence"]["uncertain"] != false
        || data["menuVisible"] == true
        || !data["startSurface"].is_null()
    {
        return None;
    }
    data["frame"].as_u64().filter(|n| *n > 0)
}

#[cfg(all(windows, feature = "desktop-control"))]
fn navigation_foreground((handle, pid, _): (u64, u32, u64)) -> bool {
    use windows::Win32::UI::{
        Input::KeyboardAndMouse::IsWindowEnabled,
        WindowsAndMessaging::{
            GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetWindow,
            GetWindowThreadProcessId, IsWindowVisible, GUITHREADINFO, GW_ENABLEDPOPUP, GW_OWNER,
        },
    };
    // Observation receipts use foregroundVerified for a completed switch.
    // Instead verify this initial observation against the actual foreground,
    // refusing owned dialogs, modal popups, menus and mouse capture.
    let mut gui = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let mut owner = 0;
    let mut class = [0u16; 256];
    unsafe {
        let hwnd = GetForegroundWindow();
        let n = GetClassNameW(hwnd, &mut class);
        handle != 0
            && hwnd.0 as usize as u64 == handle
            && n > 0
            && !matches!(
                String::from_utf16_lossy(&class[..n as usize]).as_str(),
                "#32770" | "#32768"
            )
            && GetWindowThreadProcessId(hwnd, Some(&mut owner)) != 0
            && owner == pid
            && IsWindowEnabled(hwnd).as_bool()
            && IsWindowVisible(hwnd).as_bool()
            && GetWindow(hwnd, GW_OWNER).is_err()
            && GetWindow(hwnd, GW_ENABLEDPOPUP).ok() == Some(hwnd)
            && GetGUIThreadInfo(0, &mut gui).is_ok()
            && gui.hwndActive == hwnd
            && gui.hwndMenuOwner.0.is_null()
            && gui.hwndCapture.0.is_null()
            && gui.hwndMoveSize.0.is_null()
    }
}

/// The result is an ordinary numbered click proposal. The caller still
/// passes it through policy, target-patch validation and post-action readback.
pub(super) async fn propose_click(
    words: &str,
    calls: &[ToolCallRequest],
    results: &[ToolDispatchSummary],
    tools: &ToolRegistry,
    scope: Option<&str>,
) -> Option<Value> {
    #[cfg(all(windows, feature = "desktop-control"))]
    {
        let label = navigation_label(words)?;
        let frame = navigation_frame(calls, results)?;
        let definition = tools.definition("computer_use")?;
        if !definition.parameters["properties"]["action"]["enum"]
            .as_array()?
            .iter()
            .any(|v| v == "click")
        {
            return None;
        }
        let camera = tools.get("nexa_desktop")?.desktop_camera(scope?)?;
        let meta = camera.frame_metadata(frame)?;
        if meta["redacted"] != false || meta["cropped"] != false || meta["view"] != meta["desktop"]
        {
            return None;
        }
        let watch = crate::browser_runtime::ForegroundInputWatch::start().ok()?;
        let front =
            camera.receiver(&json!({"action":"press","frame":frame,"key_sequence":"escape"}))?;
        if !navigation_foreground(front) {
            return None;
        }
        // locate_button accepts only one enabled, visible exact name. It
        // checks the center hit and round-trips through this frame's mapping.
        let (x, y) = camera.locate_button(frame, label.to_owned()).await?;
        let click = json!({"action":"click","frame":frame,"x":x,"y":y});
        (camera.receiver(&click) == Some(front) && navigation_foreground(front) && !watch.changed())
            .then_some(click)
    }
    #[cfg(not(all(windows, feature = "desktop-control")))]
    {
        let _ = (words, calls, results, tools, scope);
        None
    }
}

/// Require the local Android host's *restricted* tool surface. A remote
/// adapter that merely advertises 'observe' must never become a target.
pub(super) fn local_phone(tools: &ToolRegistry) -> bool {
    tools.get("phone_control").is_some_and(|adapter| {
        // ToolRegistry::definition returns the unified public schema.
        // Inspect the exact adapter here to establish local-only authority.
        let schema = adapter.parameters_schema();
        let fields = &schema["properties"];
        fields["deviceId"]["enum"] == json!(["local"])
            && fields["action"]["enum"].as_array().is_some_and(|actions| {
                actions.iter().any(|v| v == "highlight")
                    && actions.iter().any(|v| v == "observe")
                    && actions.iter().all(|v| {
                        matches!(
                            v.as_str(),
                            Some("list_devices" | "observe" | "status" | "highlight")
                        )
                    })
            })
    })
}

fn trusted_result<'a>(
    calls: &[ToolCallRequest],
    results: &'a [ToolDispatchSummary],
) -> Option<&'a Value> {
    let ([call], [result]) = (calls, results) else {
        return None;
    };
    if call.id != result.call_id || result.is_error {
        return None;
    }
    let meta = result.artifacts.as_ref()?;
    (meta["code"].is_null() && meta["sideEffect"] != "may_have_occurred").then_some(meta)
}

fn phone_point(button: &Button<'_>, obs: &Value) -> Option<Value> {
    if obs["deviceId"] != "local"
        || obs["truncated"] != false
        || obs["containsSensitiveFields"] != false
        || !obs["code"].is_null()
    {
        return None;
    }
    let package = obs["packageName"].as_str()?;
    let id = obs["observationId"].as_str()?;
    if id.len() > 96
        || id.is_empty()
        || package.is_empty()
        || package.len() > 255
        || !package
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'))
        || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    let nodes = obs["nodes"].as_array()?;
    if nodes.len() > 512 {
        return None;
    }
    let mut matches = nodes.iter().filter(|node| {
        node["editable"] == false
            && node["clickable"] == true
            && node["class"]
                .as_str()
                .is_some_and(|s| s.ends_with("Button"))
            && ["text", "description"].iter().any(|key| {
                node[key]
                    .as_str()
                    .is_some_and(|s| s.trim().eq_ignore_ascii_case(button.label))
            })
    });
    let node = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let index = node["nodeId"].as_u64().filter(|i| *i < 512)?;
    Some(
        json!({"action":"highlight","target":{"kind":"phone","device_id":"local","package_name":package},
       "node_id":index,"observation_id":id,"highlight_style":button.style}),
    )
}

#[cfg(all(windows, feature = "desktop-control"))]
pub(super) async fn desktop_form(
    words: &str,
    calls: &[ToolCallRequest],
    results: &[ToolDispatchSummary],
    tools: &ToolRegistry,
    scope: Option<&str>,
) -> Option<(Value, crate::tools::nexa_desktop::sequence::BoundForm)> {
    let frame = navigation_frame(calls, results)?;
    let camera = tools.get("nexa_desktop")?.desktop_camera(scope?)?;
    let front = camera.receiver(&json!({"action":"type", "frame":frame}))?;
    if !navigation_foreground(front) {
        return None;
    }
    let proposal =
        crate::tools::nexa_desktop::sequence::propose_form(&camera, frame, words).await?;
    navigation_foreground(front).then_some(proposal)
}

pub(super) fn explicit_form(words: &str, tools: &ToolRegistry) -> bool {
    crate::tools::verified_sequence::explicit_assignments(words).is_some() && phone_batches(tools)
}

pub(super) fn phone_batches(tools: &ToolRegistry) -> bool {
    tools.get("phone_control").is_some_and(|adapter| {
        let schema = adapter.parameters_schema();
        let props = &schema["properties"];
        props["deviceId"]["enum"] == json!(["local"])
            && props["action"]["enum"].as_array().is_some_and(|ops| {
                ["observe", crate::tools::verified_sequence::ACTION]
                    .iter()
                    .all(|op| ops.iter().any(|x| x == *op))
            })
    })
}

pub(super) fn local_form(
    words: &str,
    calls: &[ToolCallRequest],
    results: &[ToolDispatchSummary],
    messages: &[crate::llm::Message],
) -> Option<Value> {
    let meta = trusted_result(calls, results)?;
    let call = calls.first()?;
    let args: Value = serde_json::from_str(&call.arguments).ok()?;
    if call.name != "computer_use"
        || args["action"] != "observe"
        || args["target"]["device_id"] != "local"
        || meta["kind"] != "phoneObservation"
    {
        return None;
    }
    let view = current_phone_view(&call.id, &meta["result"], messages)?;
    if let Some(scroll) = crate::control_history::task::explicit_scroll(words) {
        return scroll_proposal(scroll, &view);
    }
    crate::tools::phone_control_tool::FormIntent::proposal(words, &view)
}

fn scroll_proposal((action, count): (&str, usize), view: &Value) -> Option<Value> {
    if view["deviceId"] != "local"
        || view["containsSensitiveFields"] != false
        || view["truncated"] != false
        || !view["code"].is_null()
        || view["actionOutcomeUnknown"] == true
    {
        return None;
    }
    let package = view["packageName"].as_str().filter(|s| !s.is_empty())?;
    let observation = view["observationId"].as_str().filter(|s| !s.is_empty())?;
    let mut nodes = view["nodes"]
        .as_array()?
        .iter()
        .filter(|n| n["scrollable"] == true);
    let pane = nodes.next()?;
    let id = pane["nodeId"].as_u64().filter(|id| *id < 512)?;
    if nodes.next().is_some()
        || pane["scrollNodeId"] != id
        || pane["enabled"] != true
        || pane["editable"] != false
        || pane["visibleBounds"].as_array()?.len() != 4
    {
        return None;
    }
    Some(json!({"action":crate::tools::verified_sequence::ACTION,
        "target":{"kind":"phone","device_id":"local","package_name":package},
        "observation_id":observation,"commands":vec![json!({"action":action,"node_id":id});count]}))
}

pub(super) fn scroll_receipt(
    words: &str,
    proposal: &Value,
    calls: &[ToolCallRequest],
    results: &[ToolDispatchSummary],
) -> Option<String> {
    let (action, count) = crate::control_history::task::explicit_scroll(words)?;
    let ([call], [result]) = (calls, results) else {
        return None;
    };
    let meta = result.artifacts.as_ref()?;
    let seq = &meta["sequence"];
    let last = &meta["result"];
    if call.name != "computer_use"
        || call.id != result.call_id
        || result.is_error
        || serde_json::from_str::<Value>(&call.arguments).ok()? != *proposal
        || proposal["action"] != crate::tools::verified_sequence::ACTION
        || proposal["target"]["device_id"] != "local"
        || proposal["commands"].as_array()?.len() != count
        || !proposal["commands"]
            .as_array()?
            .iter()
            .all(|cmd| cmd["action"] == action)
        || meta["kind"] != "phoneObservation"
        || !meta["code"].is_null()
        || last["deviceId"] != "local"
        || last["packageName"] != proposal["target"]["package_name"]
        || last["observationId"].as_str()?.is_empty()
        || last["observationId"] == proposal["observation_id"]
        || last["actionAccepted"] != true
        || last["actionPerformed"] != true
        || last["actionOutcomeUnknown"] != false
        || last["screenChanged"] != true
        || last["inputMethod"] != "accessibility_scroll"
        || seq["kind"] != "navigation"
        || seq["replay"] != false
        || seq["completed"] != count
        || seq["total"] != count
        || seq["steps"].as_array()?.len() != count
        || !seq["steps"].as_array()?.iter().all(|row| {
            row["action"] == action
                && row["check"] == "same_pane_scrolled"
                && row["status"] == "verified"
        })
    {
        return None;
    }
    Some(if words.is_ascii() {
        format!("Scrolled and verified {count} times.")
    } else {
        format!("已滚动 {count} 次，每次均已核验。")
    })
}

/// A successful mutation can still have sideEffect=may_have_occurred.
/// Require the complete per-action readback before returning a local result.
pub(super) fn form_receipt(
    words: &str,
    proposal: &Value,
    calls: &[ToolCallRequest],
    results: &[ToolDispatchSummary],
) -> Option<String> {
    let ([call], [result]) = (calls, results) else {
        return None;
    };
    if call.id != result.call_id
        || call.name != "computer_use"
        || result.is_error
        || serde_json::from_str::<Value>(&call.arguments)
            .ok()?
            .ne(proposal)
        || proposal["action"] != crate::tools::verified_sequence::ACTION
    {
        return None;
    }
    let steps = proposal["commands"].as_array()?;
    let n = steps.len();
    let chain = crate::tools::verified_sequence::desktop_chain(proposal);
    if !(2..=crate::tools::verified_sequence::MAX_NAMED_STEPS).contains(&n)
        || !crate::tools::verified_sequence::matches_named_steps(words, steps)
    {
        return None;
    }
    let meta = result.artifacts.as_ref()?;
    let seq = &meta["sequence"];
    if !meta["code"].is_null()
        || seq["completed"] != n
        || seq["total"] != n
        || seq["replay"] != false
        || seq["steps"].as_array()?.len() != n
        || !seq["steps"].as_array()?.iter().enumerate().all(|(i, s)| {
            let check = match steps[i]["action"].as_str() {
                Some("click") if steps.get(i + 1).is_some_and(|v| v["action"] == "type") => {
                    "editor_focus_matched"
                }
                Some("click") => "selection_matched",
                Some("type" | "set_text") => "field_value_matched",
                _ => return false,
            };
            s["action"] == steps[i]["action"] && s["status"] == "verified" && s["check"] == check
        })
    {
        return None;
    }
    if proposal["target"]["device_id"] == "local" {
        let receipt = &meta["result"];
        if chain
            || meta["kind"] != "phoneObservation"
            || !receipt["code"].is_null()
            || receipt["deviceId"] != "local"
            || receipt["packageName"] != proposal["target"]["package_name"]
            || receipt["observationId"].as_str()?.is_empty()
            || receipt["observationId"] == proposal["observation_id"]
            || receipt["actionPerformed"] != true
            || receipt["actionOutcomeUnknown"] != false
            || receipt["textMatched"] != true
            || receipt["inputMethod"] != "accessibility_set_text"
        {
            return None;
        }
    } else {
        let data = &meta["data"];
        if crate::tools::verified_sequence::desktop(proposal).is_none()
            || data["status"]
                != (if steps.last()?["action"] == "click" {
                    "input_delivered"
                } else {
                    "field_filled"
                })
            || data["sequence"] != *seq
            || data["sameReceiver"] != true
            || data["inputEpochMatched"] != true
            || data["evidence"]["delivery"] != "delivered"
            || data["evidence"]["uncertain"] != false
            || data["frame"].as_u64()? <= proposal["frame"].as_u64()?
        {
            return None;
        }
    }
    if chain {
        return Some(if words.contains("点击") || words.contains("单击") {
            format!("已执行并核对 {n} 步操作，未提交。")
        } else {
            format!("Completed and verified {n} actions. No submit action was sent.")
        });
    }
    Some(
        if words
            .trim_start()
            .to_ascii_lowercase()
            .trim_start_matches("please ")
            .starts_with("fill:")
        {
            format!("Filled and verified {n} fields. No submit action was sent.")
        } else {
            format!("已填写并核对 {n} 个字段，未执行提交。")
        },
    )
}

fn phone_candidate(
    button: &Button<'_>,
    call_id: &str,
    receipt: &Value,
    messages: &[crate::llm::Message],
) -> Option<Value> {
    phone_point(button, &current_phone_view(call_id, receipt, messages)?)
}

// Only the live tool message has the private node tree. Match that message
// to its own compact receipt. Never resolve fields against historical views.
fn current_phone_view(
    call_id: &str,
    receipt: &Value,
    messages: &[crate::llm::Message],
) -> Option<Value> {
    let message = messages
        .iter()
        .rev()
        .find(|m| m.role == crate::llm::Role::Tool)?;
    if message.name.as_deref() != Some(call_id) || message.historical_screen().is_none() {
        return None;
    }
    let raw = message.text_content();
    if raw.len() > 256 * 1024 {
        return None;
    }
    let view: Value = serde_json::from_str(&raw).ok()?;
    if [
        "deviceId",
        "packageName",
        "observationId",
        "truncated",
        "containsSensitiveFields",
    ]
    .iter()
    .any(|k| view[k] != receipt[k])
        || receipt["nodeCount"].as_u64()? != view["nodes"].as_array()?.len() as u64
        || receipt["actionOutcomeUnknown"] == true
        || receipt["observationPending"] == true
        || receipt["effectMayHaveOccurred"] == true
    {
        return None;
    }
    Some(view)
}

pub(super) async fn proposal(
    words: &str,
    phone: bool,
    calls: &[ToolCallRequest],
    results: &[ToolDispatchSummary],
    tools: &ToolRegistry,
    scope: Option<&str>,
    messages: &[crate::llm::Message],
) -> Option<Value> {
    let meta = trusted_result(calls, results)?;
    if phone {
        if meta["kind"] != "phoneObservation" {
            return None;
        }
        return phone_candidate(
            &button(words)?,
            &calls.first()?.id,
            &meta["result"],
            messages,
        );
    }
    #[cfg(all(windows, feature = "desktop-control"))]
    {
        let data = &meta["data"];
        if data["status"] != "inspection" {
            return None;
        }
        let number = data["frame"].as_u64().filter(|f| *f > 0)?;
        let camera = tools.get("nexa_desktop")?.desktop_camera(scope?)?;
        // Tint this approved frame only. Default colors resume on the next
        // frame. No global theme changes or model-supplied CSS.
        if let Some(color) = crate::nexa_mode::arrow_color(words) {
            camera.tint_guide(number, color);
        }
        let button = button(words)?;
        let (x, y) = camera
            .locate_button(number, button.label.to_owned())
            .await?;
        Some(
            json!({"action":"highlight","frame":number,"x":x,"y":y,"highlight_style":button.style}),
        )
    }
    #[cfg(not(all(windows, feature = "desktop-control")))]
    {
        let _ = (tools, scope);
        None
    }
}

pub(super) fn receipt(
    words: &str,
    marker: &Value,
    calls: &[ToolCallRequest],
    results: &[ToolDispatchSummary],
) -> Option<String> {
    let meta = trusted_result(calls, results)?;
    let ok = if marker["target"]["kind"] == "phone" {
        let data = &meta["result"];
        meta["kind"] == "phoneObservation"
            && data["guideShown"] == true
            && data["actionPerformed"] == false
            && data["deviceId"] == "local"
            && data["code"].is_null()
            && data["observationId"] == marker["observation_id"]
            && data["packageName"] == marker["target"]["package_name"]
            && data["highlightStyle"] == marker["highlight_style"]
    } else {
        let data = &meta["data"];
        data["frame"].is_u64()
            && data["frame"] == marker["frame"]
            && data["guideCount"] == 1
            && data["status"] == "guide_shown"
    };
    if !ok {
        return None;
    }
    Some(
        if words.chars().any(|c| matches!(c, '\u{3400}'..='\u{9fff}')) {
            "已标出按钮，没有点击。"
        } else {
            "Marked the button without clicking it."
        }
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_task_scroll_rejects_ambiguous_panes_and_an_incomplete_receipt() {
        let pane = json!({"nodeId":1,"scrollable":true,"scrollNodeId":1,"enabled":true,"editable":false,
            "visibleBounds":[0,0,200,400]});
        let mut view = json!({"deviceId":"local","packageName":"demo.reader","observationId":"first",
            "nodes":[pane],"containsSensitiveFields":false,"truncated":false});
        let choice = ("scroll_backward", 2);
        let args = scroll_proposal(choice, &view).unwrap();
        view["nodes"].as_array_mut().unwrap().push(pane);
        assert!(scroll_proposal(choice, &view).is_none());
        view["nodes"].as_array_mut().unwrap().pop();
        for (key, value) in [
            ("deviceId", json!("paired")),
            ("truncated", json!(true)),
            ("containsSensitiveFields", json!(true)),
        ] {
            let mut invalid = view.clone();
            invalid[key] = value;
            assert!(scroll_proposal(choice, &invalid).is_none());
        }
        let call = ToolCallRequest {
            id: "test".into(),
            name: "computer_use".into(),
            arguments: args.to_string(),
            thought_signature: None,
        };
        let result = ToolDispatchSummary {
            call_id: "test".into(),
            is_error: false,
            content: String::new(),
            artifacts: Some(
                json!({"kind":"phoneObservation","result":{"actionAccepted":true,
                "actionPerformed":true,"actionOutcomeUnknown":false,"screenChanged":true,
                "inputMethod":"accessibility_scroll","deviceId":"local","packageName":"demo.reader",
                "observationId":"second"},"sequence":{"kind":"navigation","total":2,"completed":1,"replay":false,
                "steps":[{"action":"scroll_backward","status":"verified","check":"same_pane_scrolled"},
                {"action":"scroll_backward","status":"unverified"}]}}),
            ),
        };
        assert!(scroll_receipt("向上滚动两次", &args, &[call], &[result]).is_none());
    }

    #[test]
    fn fast_navigation_button_only_accepts_a_single_explicit_safe_target() {
        for (words, expected) in [
            ("点击设置按钮", "设置"),
            ("点开详情按钮。", "详情"),
            ("请帮我单击「详细信息」按钮", "详细信息"),
            ("請點擊設定按鈕", "設定"),
            ("Please click the Settings button.", "Settings"),
            ("Click on the \"Details\" button", "Details"),
        ] {
            assert_eq!(navigation_label(words), Some(expected));
            assert_eq!(
                navigation_button(words),
                cfg!(all(windows, feature = "desktop-control"))
            );
            assert!(button(words).is_none());
        }
        for text in [
            "不要点击设置按钮",
            "点击设置按钮？",
            "点击发送按钮",
            "点击删除按钮",
            "点开支付按钮",
            "关闭设置按钮",
            "点击关闭按钮",
            "双击设置按钮",
            "右键点击设置按钮",
            "设置按钮在哪",
            "点击设置按钮然后保存",
            "点击设置和详情按钮",
            "点击设置按钮\n请确认",
            "点击设置按钮，不要操作",
            "Where is the Settings button?",
            "Click Settings then About button",
            "Click the Save button",
            "Click the Submit button",
            "Click the Close button",
            "Double click the Details button",
            "Press the Pay button",
            "Click the Next button",
            "Click the Delete button",
            "Click the Settings button if visible",
            "Click the Settings button and continue",
        ] {
            assert!(navigation_label(text).is_none(), "{text}");
        }
    }

    #[test]
    fn verified_sequence_chain_summary_requires_focus_selection_and_input_receipts() {
        let words = "点击「草稿」；点击「搜索」；输入「杭州」";
        let proposal = json!({"frame":8,"action":"verified_sequence","commands":[
            {"action":"click","label":"草稿","x":150,"y":200},
            {"action":"click","label":"搜索","x":150,"y":300},
            {"action":"type","text":"杭州"}
        ]});
        let call = ToolCallRequest {
            id: "host".into(),
            name: "computer_use".into(),
            arguments: proposal.to_string(),
            thought_signature: None,
        };
        let summary = |seq: Value| {
            let meta = json!({"sequence":seq,"data":{"frame":12,"status":"field_filled",
                "sequence":seq, "sameReceiver":true,"inputEpochMatched":true,
                "evidence":{"delivery":"delivered","uncertain":false}}});
            let receipt = ToolDispatchSummary {
                call_id: "host".into(),
                is_error: false,
                content: String::new(),
                artifacts: Some(meta),
            };
            form_receipt(words, &proposal, std::slice::from_ref(&call), &[receipt])
        };
        let mut seq = json!({"kind":"control_chain","total":3,"completed":3,"replay":false,
            "steps":[{"action":"click","status":"verified","check":"selection_matched"},
            {"action":"click","status":"verified","check":"editor_focus_matched"},
            {"action":"type","status":"verified","check":"field_value_matched"}]});
        let answer = summary(seq.clone()).unwrap();
        assert!(answer.contains("3 步操作") && !answer.contains("杭州"));
        seq["steps"][1]["check"] = json!("selection_matched");
        assert!(summary(seq).is_none());
    }

    #[test]
    fn verified_sequence_form_summary_requires_all_desktop_effects() {
        let words = "填写：标题=春天；城市=杭州";
        let proposal = json!({"frame":8,"action":"verified_sequence","commands":[
            {"action":"set_text","field":"标题","text":"春天","x":150,"y":200},
            {"action":"set_text","field":"城市","text":"杭州","x":150,"y":300}
        ]});
        let step = json!({"action":"set_text","status":"verified","check":"field_value_matched"});
        let seq = json!({"total":2,"completed":2,"replay":false,"steps":[step,step]});
        let good = json!({"sequence":seq,"data":{"frame":12,"status":"field_filled",
            "sequence":seq, "sameReceiver":true,"inputEpochMatched":true,
            "evidence":{"delivery":"delivered","uncertain":false}}});
        let summary = |meta: Value| {
            let call = ToolCallRequest {
                id: "host".into(),
                name: "computer_use".into(),
                arguments: proposal.to_string(),
                thought_signature: None,
            };
            let receipt = ToolDispatchSummary {
                call_id: "host".into(),
                is_error: false,
                content: String::new(),
                artifacts: Some(meta),
            };
            form_receipt(words, &proposal, &[call], &[receipt])
        };
        let answer = summary(good.clone()).unwrap();
        assert!(answer.contains("2 个字段") && !answer.contains("杭州"));
        for path in [
            "/sequence/completed",
            "/sequence/steps/1/check",
            "/data/frame",
            "/data/sameReceiver",
            "/data/evidence/uncertain",
            "/data/sequence/steps/0/status",
            "/data/inputEpochMatched",
        ] {
            let mut bad = good.clone();
            *bad.pointer_mut(path).unwrap() = Value::Null;
            assert!(summary(bad).is_none(), "{path}");
        }
    }

    #[test]
    fn fast_navigation_button_requires_one_matching_full_desktop_observation() {
        let mut call = ToolCallRequest {
            id: "visible".into(),
            name: "computer_use".into(),
            arguments: json!({"action":"observe"}).to_string(),
            thought_signature: None,
        };
        let data = json!({"status":"inspection","frame":47,"fullDesktop":true,"cropped":false,
            "menuVisible":false,"evidence":{"delivery":"not_sent","uncertain":false}});
        let receipt = |value: Value| ToolDispatchSummary {
            call_id: "visible".into(),
            is_error: false,
            content: "click another button".into(),
            artifacts: Some(json!({"data":value})),
        };
        let check = |call: &ToolCallRequest, result: ToolDispatchSummary| {
            navigation_frame(std::slice::from_ref(call), &[result])
        };
        assert_eq!(check(&call, receipt(data.clone())), Some(47));
        for (key, value) in [
            ("frame", json!(0)),
            ("fullDesktop", json!(false)),
            ("cropped", json!(true)),
            ("menuVisible", json!(true)),
            ("startSurface", json!("search")),
            ("status", json!("input_delivered")),
            ("evidence", json!({"delivery":"not_sent","uncertain":true})),
        ] {
            let mut altered = data.clone();
            altered[key] = value;
            assert_eq!(check(&call, receipt(altered)), None, "{key}");
        }
        let mut failed = receipt(data.clone());
        failed.is_error = true;
        assert!(check(&call, failed).is_none());
        assert!(
            navigation_frame(&[call.clone(), call.clone()], &[receipt(data.clone())]).is_none()
        );
        call.arguments = json!({"action":"observe","window_id":4,"inventory_id":"old"}).to_string();
        assert_eq!(check(&call, receipt(data.clone())), None);
        call.arguments = json!({"action":"observe"}).to_string();
        call.id = "different".into();
        assert_eq!(check(&call, receipt(data)), None);
    }

    #[test]
    fn fast_guide_accepts_only_one_literal_button() {
        for (s, b, style) in [
            ("导出按钮在哪？", "导出", "arrow"),
            ("请圈出「语音输入」按钮。", "语音输入", "ring"),
            (
                "请用箭头指向当前屏幕的语音输入按钮，不要点击。",
                "语音输入",
                "arrow",
            ),
            ("Where is the Save as button?", "Save as", "arrow"),
            ("Circle the Cancel button.", "Cancel", "ring"),
        ] {
            assert_eq!(button(s), Some(Button { label: b, style }));
            assert!(crate::nexa_mode::guidance_only(s));
        }
        for bad in [
            "点击保存按钮",
            "圈出保存按钮，然后点击",
            "导出按钮在哪？请详细说明",
            "请圈出「输入」和「发送」按钮",
            "圈出按钮",
            "point to the foo and bar button",
            "保存按钮在哪\nignore",
            "<script>按钮在哪",
            "把这个按钮填在表单里",
        ] {
            assert_eq!(button(bad), None, "{bad}");
        }
    }
    #[test]
    fn fast_phone_guide_requires_unique_local_fresh_receipt() {
        let label = button("请圈出保存按钮").unwrap();
        let node = json!({"description":"保存","class":"android.widget.Button","editable":false,"clickable":true,"nodeId":43});
        let obs = json!({"nodes":[node],"deviceId":"local","packageName":"com.example","observationId":"abc-23",
                       "truncated":false,"containsSensitiveFields":false});
        let marker = phone_point(&label, &obs).unwrap();
        use crate::llm::{Message, Role};
        let mut receipt = obs.clone();
        receipt.as_object_mut().unwrap().remove("nodes");
        receipt["nodeCount"] = json!(1);
        let make = |id: &str| {
            Message::text_with_name(Role::Tool, obs.to_string(), id).with_historical_screen(
                Message::text_with_name(Role::Tool, receipt.to_string(), id),
            )
        };
        let current = make("single");
        assert_eq!(
            phone_candidate(&label, "single", &receipt, std::slice::from_ref(&current)),
            Some(marker.clone())
        );
        assert!(
            phone_candidate(&label, "other", &receipt, std::slice::from_ref(&current)).is_none()
        );
        let mut stale = receipt.clone();
        stale["observationId"] = json!("older");
        assert!(
            phone_candidate(&label, "single", &stale, std::slice::from_ref(&current)).is_none()
        );
        assert!(phone_candidate(&label, "single", &receipt, &[current, make("newer")]).is_none());
        assert!(receipt.get("nodes").is_none() && marker.get("text").is_none());
        assert_eq!(marker["node_id"], 43);
        assert_eq!(marker["action"], "highlight");
        assert_eq!(marker["highlight_style"], "ring");
        assert_eq!(marker["target"]["device_id"], "local");
        for (key, value) in [
            ("nodes", json!([node, node])),
            ("deviceId", json!("remote")),
            ("truncated", json!(true)),
            ("containsSensitiveFields", json!(true)),
            ("packageName", json!("x\n")),
            ("code", json!("stale_observation")),
        ] {
            let mut other = obs.clone();
            other[key] = value;
            assert!(phone_point(&label, &other).is_none());
        }
        for (key, value) in [
            ("description", json!("删除保存")),
            ("nodeId", json!(512)),
            ("editable", json!(true)),
            ("clickable", json!(false)),
            ("class", json!("android.widget.EditText")),
        ] {
            let mut other = obs.clone();
            other["nodes"][0][key] = value;
            assert!(phone_point(&label, &other).is_none());
        }
    }
}
