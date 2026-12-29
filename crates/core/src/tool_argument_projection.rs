//! Mandatory, non-configurable projection for sensitive tool arguments.
//!
//! Execution receives the original in-memory JSON. UI events, approvals and
//! durable traces must use this projection so typed text and key sequences do
//! not become an accidental credential store.

use serde_json::{json, Value};

pub fn is_sensitive_computer_control_name(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case("computer_control")
        || name.trim().eq_ignore_ascii_case("nexa_desktop")
        || name.trim().eq_ignore_ascii_case("computer_use")
        || name.trim().eq_ignore_ascii_case("phone_control")
}

pub fn is_browser_session_name(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case("browser_session")
}

fn browser_session_arguments_contain_sensitive_input(arguments: &Value) -> bool {
    let Some(object) = arguments.as_object() else {
        return true;
    };
    object.contains_key("text")
        || object.contains_key("guideLabel")
        || object.contains_key("guide_label")
        || object.contains_key("value")
        || object.contains_key("key")
        || object
            .get("condition")
            .and_then(Value::as_object)
            .is_some_and(|condition| {
                ["text", "name", "pattern"]
                    .iter()
                    .any(|field| condition.contains_key(*field))
            })
}

pub fn tool_arguments_contain_sensitive_input(tool_name: &str, arguments: &Value) -> bool {
    is_sensitive_computer_control_name(tool_name)
        || (tool_name.trim().eq_ignore_ascii_case("update_scratchpad")
            && (arguments.get("path").is_some() || arguments["named"] == true))
        || (is_browser_session_name(tool_name)
            && browser_session_arguments_contain_sensitive_input(arguments))
}

pub fn tool_call_contains_sensitive_input(tool_name: &str, arguments: &str) -> bool {
    match serde_json::from_str::<Value>(arguments) {
        Ok(arguments) => tool_arguments_contain_sensitive_input(tool_name, &arguments),
        Err(_) => {
            is_sensitive_computer_control_name(tool_name)
                || is_browser_session_name(tool_name)
                || tool_name.trim().eq_ignore_ascii_case("update_scratchpad")
        }
    }
}

fn text_summary(value: &str) -> Value {
    json!({
        "redacted": true,
        "kind": "text",
        "charCount": value.chars().count(),
        "lineCount": value.lines().count().max(1),
        "utf8Bytes": value.len()
    })
}

pub(crate) fn window_close_shortcut(value: &Value) -> bool {
    if let Some(keys) = value.as_str() {
        let mut keys = keys.split('+').map(str::trim);
        return keys
            .next()
            .is_some_and(|key| key.eq_ignore_ascii_case("alt"))
            && keys
                .next()
                .is_some_and(|key| key.eq_ignore_ascii_case("f4"))
            && keys.next().is_none();
    }
    value.get("kind").and_then(Value::as_str) == Some("keySequence")
        && value
            .get("windowClose")
            .or_else(|| value.get("window_close"))
            .and_then(Value::as_bool)
            == Some(true)
}

fn key_sequence_summary(value: &str) -> Value {
    let keys = value
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    let modifier_count = keys
        .iter()
        .filter(|key| {
            matches!(
                key.to_ascii_lowercase().as_str(),
                "ctrl"
                    | "control"
                    | "alt"
                    | "option"
                    | "shift"
                    | "meta"
                    | "win"
                    | "windows"
                    | "command"
                    | "cmd"
            )
        })
        .count();
    json!({
        "redacted": true,
        "kind": "keySequence",
        "keyCount": keys.len(),
        "modifierCount": modifier_count
    })
}

fn redacted_invalid_value(kind: &str, value: &Value) -> Value {
    let value_type = match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    };
    json!({
        "redacted": true,
        "kind": kind,
        "valueType": value_type,
        "invalidShape": true
    })
}

/// Return the audit-safe form of a parsed tool argument object.
pub fn audit_safe_arguments(tool_name: &str, arguments: &Value) -> Value {
    if tool_name.trim().eq_ignore_ascii_case("update_scratchpad")
        && tool_arguments_contain_sensitive_input(tool_name, arguments)
    {
        let action = arguments["action"]
            .as_str()
            .filter(|v| matches!(*v, "list" | "read" | "append" | "replace" | "clear"));
        return json!({"action":action,"named":true,"redacted":true});
    }
    // The batch name and count are host facts. Never retain child field
    // values, accessibility identifiers or a replayable command list.
    if matches!(tool_name.trim(), "phone_control" | "nexa_desktop")
        && arguments["action"] == crate::tools::verified_sequence::ACTION
    {
        let count = arguments["commands"]
            .as_array()
            .map(Vec::len)
            .filter(|n| (2..=crate::tools::verified_sequence::MAX_NAMED_STEPS).contains(n));
        if let Some(count) = count {
            return json!({"action":crate::tools::verified_sequence::ACTION,"stepCount":count});
        }
        return redacted_invalid_value("invalidSequence", arguments);
    }
    if tool_name.eq_ignore_ascii_case("nexa_desktop") {
        if arguments["action"] == "annotate" {
            return json!({"action":"annotate","editCount":arguments["edits"].as_array().map(Vec::len)});
        }
        let mut result = audit_safe_computer_control_arguments(arguments);
        if let Some(map) = result.as_object_mut() {
            map.remove("url");
            map.remove("app");
            if let Some(n) = arguments["frame"].as_u64() {
                map.insert("frame".into(), json!(n));
            }
            if let Some(submit) = arguments["submit"].as_bool() {
                map.insert("submit".into(), json!(submit));
            }
        }
        return result;
    }
    if tool_name.trim().eq_ignore_ascii_case("computer_use") {
        let Ok(Some(route)) = crate::tools::unified_control::route_call("computer_use", arguments)
        else {
            return redacted_invalid_value("invalidComputerUseArguments", arguments);
        };
        let mut projected = if route.tool_name == "computer_observe" {
            audit_safe_computer_observation_arguments(&route.arguments)
        } else {
            audit_safe_arguments(route.tool_name, &route.arguments)
        };
        if let Some(object) = projected.as_object_mut() {
            if let Some(style) = arguments
                .get("highlight_style")
                .or_else(|| arguments.get("highlightStyle"))
                .and_then(Value::as_str)
                .filter(|style| matches!(*style, "ring" | "arrow" | "box"))
            {
                object.insert("highlight_style".into(), json!(style));
            }
            if object.get("action").is_some_and(Value::is_string) {
                if let Some(action) = arguments.get("action").and_then(Value::as_str) {
                    object.insert("action".into(), json!(action.to_ascii_lowercase()));
                }
            }
            let mut target =
                serde_json::Map::from_iter([("kind".into(), json!(route.target_kind))]);
            for (canonical, public) in [
                ("sessionId", "session_id"),
                ("session_id", "session_id"),
                ("tabId", "tab_id"),
                ("tab_id", "tab_id"),
                ("window_id", "window_id"),
                ("deviceId", "device_id"),
                ("packageName", "package_name"),
            ] {
                if let Some(value) = object.remove(canonical) {
                    target.insert(public.into(), value);
                }
            }
            object.insert("target".into(), Value::Object(target));
        }
        return projected;
    }
    if tool_name.trim().eq_ignore_ascii_case("phone_control") {
        let mut fields = serde_json::Map::new();
        if let Some(action) = arguments.get("action") {
            let known = action
                .as_str()
                .filter(|name| crate::tools::phone_control_tool::PHONE_ACTIONS.contains(name));
            fields.insert(
                "action".into(),
                known
                    .map(|name| json!(name))
                    .unwrap_or_else(|| redacted_invalid_value("action", action)),
            );
        }
        for key in ["deviceId", "packageName"] {
            if let Some(value) = arguments[key].as_str() {
                fields.insert(key.into(), json!(value));
            }
        }
        for key in ["nodeId", "x", "y"] {
            if arguments[key].is_number() {
                fields.insert(key.into(), arguments[key].clone());
            }
        }
        for key in ["text", "query", "observationId"] {
            if let Some(value) = arguments[key].as_str() {
                fields.insert(key.into(), text_summary(value));
            }
        }
        return Value::Object(fields);
    }
    if is_sensitive_computer_control_name(tool_name) {
        return audit_safe_computer_control_arguments(arguments);
    }
    if is_browser_session_name(tool_name) {
        return audit_safe_browser_session_arguments(arguments);
    }
    arguments.clone()
}

fn audit_safe_computer_observation_arguments(arguments: &Value) -> Value {
    let mut projected = serde_json::Map::new();
    if let Some(action) = arguments
        .get("action")
        .and_then(Value::as_str)
        .filter(|action| {
            matches!(
                *action,
                "list_windows"
                    | "wait_for_window"
                    | "capture_window"
                    | "capture_desktop"
                    | "wait_for_change"
                    | "cursor_position"
            )
        })
    {
        projected.insert("action".into(), json!(action));
    }
    for field in [
        "window_id",
        "process_id",
        "max_results",
        "offset",
        "max_elements",
        "timeout_ms",
        "poll_interval_ms",
    ] {
        if let Some(value) = arguments.get(field) {
            projected.insert(
                field.into(),
                value.as_u64().map_or_else(
                    || redacted_invalid_value(field, value),
                    |number| json!(number),
                ),
            );
        }
    }
    for field in ["observation_id", "app_name", "reason"] {
        if let Some(value) = arguments.get(field) {
            projected.insert(
                field.into(),
                value
                    .as_str()
                    .map_or_else(|| redacted_invalid_value(field, value), text_summary),
            );
        }
    }
    Value::Object(projected)
}

fn audit_safe_computer_control_arguments(arguments: &Value) -> Value {
    let Some(object) = arguments.as_object() else {
        return json!({
            "redacted": true,
            "kind": "invalidComputerControlArgumentsRoot",
            "invalidShape": true
        });
    };
    let mut projected = serde_json::Map::new();

    if let Some(action) = object.get("action") {
        let canonical = action.as_str().map(str::trim).map(str::to_ascii_lowercase);
        let safe = canonical.filter(|action| {
            matches!(
                action.as_str(),
                "focus_window"
                    | "move_mouse"
                    | "highlight"
                    | "click"
                    | "drag"
                    | "scroll"
                    | "type_text"
                    | "key"
                    | "expand"
                    | "collapse"
                    | "invoke"
                    | "set_value"
            )
        });
        projected.insert(
            "action".to_string(),
            safe.map(Value::String)
                .unwrap_or_else(|| redacted_invalid_value("action", action)),
        );
    }
    if object.contains_key("observation_id") || object.contains_key("observationId") {
        projected.insert(
            "observation_id".to_string(),
            Value::String("<observation-token-redacted>".to_string()),
        );
    }
    for key in [
        "window_id",
        "windowId",
        "x",
        "y",
        "to_x",
        "to_y",
        "scroll_x",
        "scroll_y",
        "click_count",
        "max_elements",
        "drag_duration_ms",
    ] {
        if let Some(value) = object.get(key) {
            projected.insert(
                key.to_string(),
                match value {
                    Value::Number(_) => value.clone(),
                    _ => redacted_invalid_value(key, value),
                },
            );
        }
    }
    if let Some(raw) = object.get("point") {
        use crate::tools::computer_use_tool::ScreenshotPoint;
        use serde::Deserialize;
        let safe = ScreenshotPoint::deserialize(raw)
            .map(|point| serde_json::json!(point.coordinates()))
            .unwrap_or_else(|_| redacted_invalid_value("point", raw));
        projected.insert("point".into(), safe);
    }
    for key in ["include_elements", "wait_for_previous"] {
        if let Some(value) = object.get(key) {
            projected.insert(
                key.to_string(),
                match value {
                    Value::Bool(_) => value.clone(),
                    _ => redacted_invalid_value(key, value),
                },
            );
        }
    }
    for (key, allowed) in [
        (
            "coordinate_space",
            &[
                "captured_image_pixels",
                "desktop_pixels",
                "detail_pixels",
                "normalized_0_1",
                "normalized_0_1000",
            ][..],
        ),
        ("button", &["left", "right", "middle"][..]),
        ("capture_mode", &["raw", "som"][..]),
        (
            "approval_scope",
            &["action", "window_session", "window_screen_session"][..],
        ),
        ("delivery", &["auto", "background", "foreground"][..]),
    ] {
        if let Some(value) = object.get(key) {
            let safe = value
                .as_str()
                .map(str::trim)
                .map(str::to_ascii_lowercase)
                .filter(|candidate| allowed.contains(&candidate.as_str()));
            projected.insert(
                key.to_string(),
                safe.map(Value::String)
                    .unwrap_or_else(|| redacted_invalid_value(key, value)),
            );
        }
    }
    for key in ["element_id", "to_element_id"] {
        if let Some(value) = object.get(key) {
            let safe = value.as_str().filter(|candidate| {
                candidate.strip_prefix('e').is_some_and(|digits| {
                    !digits.is_empty()
                        && digits.len() <= 4
                        && digits.bytes().all(|byte| byte.is_ascii_digit())
                        && !digits.starts_with('0')
                })
            });
            projected.insert(
                key.to_string(),
                safe.map(|value| Value::String(value.to_string()))
                    .unwrap_or_else(|| redacted_invalid_value(key, value)),
            );
        }
    }
    for key in ["text", "expected_window_title"] {
        if let Some(raw) = object.get(key) {
            let value = raw
                .as_str()
                .map(text_summary)
                .unwrap_or_else(|| redacted_invalid_value(key, raw));
            projected.insert(key.to_string(), value);
        }
    }
    if let Some(raw) = object.get("key_steps") {
        let summary = raw
            .as_array()
            .filter(|steps| steps.iter().all(Value::is_string))
            .map(|steps| json!({"kind":"keySteps","chordCount":steps.len()}))
            .unwrap_or_else(|| redacted_invalid_value("keySteps", raw));
        projected.insert("key_steps".into(), summary);
    }
    if let Some(raw) = object.get("modifiers") {
        let safe = raw.as_array().filter(|keys| {
            keys.len() <= 3
                && keys
                    .iter()
                    .all(|key| matches!(key.as_str(), Some("shift" | "ctrl" | "alt")))
        });
        projected.insert(
            "modifiers".into(),
            safe.map(|keys| Value::Array(keys.clone()))
                .unwrap_or_else(|| redacted_invalid_value("modifiers", raw)),
        );
    }
    for key in ["key_sequence", "keySequence"] {
        if let Some(raw) = object.get(key) {
            let mut value = raw
                .as_str()
                .map(key_sequence_summary)
                .unwrap_or_else(|| redacted_invalid_value("keySequence", raw));
            if raw.is_string() && window_close_shortcut(raw) {
                value["windowClose"] = Value::Bool(true);
            }
            projected.insert(key.to_string(), value);
        }
    }
    if let Some(reason) = object.get("reason") {
        projected.insert(
            "reason".to_string(),
            reason
                .as_str()
                .map(|value| {
                    let mut summary = text_summary(value);
                    summary["kind"] = Value::String("reason".to_string());
                    summary
                })
                .unwrap_or_else(|| redacted_invalid_value("reason", reason)),
        );
    }
    let known = [
        "action",
        "observation_id",
        "observationId",
        "window_id",
        "windowId",
        "element_id",
        "to_element_id",
        "point",
        "coordinate_space",
        "x",
        "y",
        "to_x",
        "to_y",
        "button",
        "click_count",
        "scroll_x",
        "scroll_y",
        "text",
        "key_sequence",
        "keySequence",
        "key_steps",
        "modifiers",
        "expected_window_title",
        "reason",
        "include_elements",
        "max_elements",
        "capture_mode",
        "wait_for_previous",
        "approval_scope",
        "delivery",
        "drag_duration_ms",
    ];
    let unknown_field_count = object
        .keys()
        .filter(|key| !known.contains(&key.as_str()))
        .count();
    if unknown_field_count > 0 {
        projected.insert("unknownFieldCount".to_string(), unknown_field_count.into());
    }
    Value::Object(projected)
}

fn audit_safe_browser_condition(condition: &Value) -> Value {
    let Some(object) = condition.as_object() else {
        return redacted_invalid_value("condition", condition);
    };
    let mut projected = serde_json::Map::new();
    if let Some(condition_type) = object.get("type") {
        let safe = condition_type
            .as_str()
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .filter(|candidate| {
                matches!(
                    candidate.as_str(),
                    "page_loaded"
                        | "text_present"
                        | "text_absent"
                        | "url_matches"
                        | "element_present"
                        | "element_absent"
                )
            });
        projected.insert(
            "type".to_string(),
            safe.map(Value::String)
                .unwrap_or_else(|| redacted_invalid_value("conditionType", condition_type)),
        );
    }
    for key in ["ref", "targetRef"] {
        if let Some(value) = object.get(key) {
            projected.insert(
                key.to_string(),
                value
                    .as_str()
                    .map(|value| Value::String(value.to_string()))
                    .unwrap_or_else(|| redacted_invalid_value(key, value)),
            );
        }
    }
    for key in ["text", "name", "pattern"] {
        if let Some(value) = object.get(key) {
            let mut summary = value
                .as_str()
                .map(text_summary)
                .unwrap_or_else(|| redacted_invalid_value(key, value));
            if summary.is_object() {
                summary["kind"] = Value::String(format!("condition{key}"));
            }
            projected.insert(key.to_string(), summary);
        }
    }
    if let Some(role) = object.get("role") {
        projected.insert(
            "role".to_string(),
            role.as_str()
                .map(|value| Value::String(value.to_string()))
                .unwrap_or_else(|| redacted_invalid_value("role", role)),
        );
    }
    let known = [
        "type",
        "ref",
        "targetRef",
        "text",
        "name",
        "pattern",
        "role",
    ];
    let unknown_field_count = object
        .keys()
        .filter(|key| !known.contains(&key.as_str()))
        .count();
    if unknown_field_count > 0 {
        projected.insert("unknownFieldCount".to_string(), unknown_field_count.into());
    }
    Value::Object(projected)
}

fn audit_safe_browser_session_arguments(arguments: &Value) -> Value {
    let Some(object) = arguments.as_object() else {
        return json!({
            "redacted": true,
            "kind": "invalidBrowserSessionArgumentsRoot",
            "invalidShape": true
        });
    };
    let mut projected = serde_json::Map::new();
    if let Some(action) = object.get("action") {
        let safe = action
            .as_str()
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .filter(|candidate| {
                matches!(
                    candidate.as_str(),
                    "create_session"
                        | "list_sessions"
                        | "list_tabs"
                        | "open_tab"
                        | "activate_tab"
                        | "navigate"
                        | "go_back"
                        | "go_forward"
                        | "reload"
                        | "observe"
                        | "move"
                        | "hover"
                        | "highlight"
                        | "set_checked"
                        | "upload_files"
                        | "show_workspace"
                        | "hide_workspace"
                        | "click"
                        | "double_click"
                        | "drag"
                        | "type"
                        | "select"
                        | "press"
                        | "scroll"
                        | "wait_for"
                        | "close_tab"
                        | "close_session"
                )
            });
        projected.insert(
            "action".to_string(),
            safe.map(Value::String)
                .unwrap_or_else(|| redacted_invalid_value("action", action)),
        );
    }
    for key in [
        "sessionId",
        "session_id",
        "tabId",
        "tab_id",
        "observationId",
        "observation_id",
        "targetRef",
        "target_ref",
        "endRef",
        "end_ref",
        "url",
    ] {
        if let Some(value) = object.get(key) {
            projected.insert(
                key.to_string(),
                value
                    .as_str()
                    .map(|value| Value::String(value.to_string()))
                    .unwrap_or_else(|| redacted_invalid_value(key, value)),
            );
        }
    }
    for key in ["text", "value"] {
        if let Some(value) = object.get(key) {
            projected.insert(
                key.to_string(),
                value
                    .as_str()
                    .map(text_summary)
                    .unwrap_or_else(|| redacted_invalid_value(key, value)),
            );
        }
    }
    if let Some(value) = object.get("key") {
        projected.insert(
            "key".to_string(),
            value
                .as_str()
                .map(key_sequence_summary)
                .unwrap_or_else(|| redacted_invalid_value("key", value)),
        );
    }
    if let Some(value) = object.get("button") {
        let safe = value
            .as_str()
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .filter(|candidate| matches!(candidate.as_str(), "left" | "middle" | "right"));
        projected.insert(
            "button".to_string(),
            safe.map(Value::String)
                .unwrap_or_else(|| redacted_invalid_value("button", value)),
        );
    }
    if let Some(value) = object.get("modifiers") {
        let safe = value.as_array().and_then(|values| {
            values
                .iter()
                .map(|value| {
                    value
                        .as_str()
                        .filter(|candidate| {
                            matches!(*candidate, "Alt" | "Control" | "Meta" | "Shift")
                        })
                        .map(|value| Value::String(value.to_string()))
                })
                .collect::<Option<Vec<_>>>()
        });
        projected.insert(
            "modifiers".to_string(),
            safe.map(Value::Array)
                .unwrap_or_else(|| redacted_invalid_value("modifiers", value)),
        );
    }
    for key in [
        "scrollX",
        "scroll_x",
        "scrollY",
        "scroll_y",
        "timeoutMs",
        "timeout_ms",
    ] {
        if let Some(value) = object.get(key) {
            projected.insert(
                key.to_string(),
                match value {
                    Value::Number(_) => value.clone(),
                    _ => redacted_invalid_value(key, value),
                },
            );
        }
    }
    for key in ["wait_for_previous", "waitForPrevious"] {
        if let Some(value) = object.get(key) {
            projected.insert(
                key.to_string(),
                match value {
                    Value::Bool(_) => value.clone(),
                    _ => redacted_invalid_value(key, value),
                },
            );
        }
    }
    if let Some(condition) = object.get("condition") {
        projected.insert(
            "condition".to_string(),
            audit_safe_browser_condition(condition),
        );
    }
    let known = [
        "action",
        "sessionId",
        "session_id",
        "tabId",
        "tab_id",
        "url",
        "observationId",
        "observation_id",
        "targetRef",
        "target_ref",
        "endRef",
        "end_ref",
        "text",
        "value",
        "key",
        "button",
        "modifiers",
        "scrollX",
        "scroll_x",
        "scrollY",
        "scroll_y",
        "condition",
        "timeoutMs",
        "timeout_ms",
        "wait_for_previous",
        "waitForPrevious",
    ];
    let unknown_field_count = object
        .keys()
        .filter(|key| !known.contains(&key.as_str()))
        .count();
    if unknown_field_count > 0 {
        projected.insert("unknownFieldCount".to_string(), unknown_field_count.into());
    }
    Value::Object(projected)
}

/// Parse and project a raw argument string. Invalid partial JSON is hidden for
/// sensitive tools rather than copied into UI or persistence verbatim.
pub fn audit_safe_arguments_string(tool_name: &str, arguments: &str) -> String {
    match serde_json::from_str::<Value>(arguments) {
        Ok(value) => serde_json::to_string(&audit_safe_arguments(tool_name, &value))
            .unwrap_or_else(|_| "{\"redacted\":true}".to_string()),
        Err(_)
            if is_sensitive_computer_control_name(tool_name)
                || tool_name.trim().eq_ignore_ascii_case("update_scratchpad")
                || is_browser_session_name(tool_name) =>
        {
            "{\"redacted\":true,\"kind\":\"incompleteSensitiveInteractionArguments\"}".to_string()
        }
        Err(_) => arguments.to_string(),
    }
}

/// Clone a tool call for durable storage. Provider-native thought signatures
/// can themselves embed the original function-call arguments, so sensitive
/// interaction calls retain replay metadata only through the separately
/// projected provider envelope.
pub fn audit_safe_tool_call(call: &crate::llm::ToolCallRequest) -> crate::llm::ToolCallRequest {
    let mut projected = call.clone();
    projected.arguments = audit_safe_arguments_string(&call.name, &call.arguments);
    if tool_call_contains_sensitive_input(&call.name, &call.arguments) {
        projected.thought_signature = None;
    }
    projected
}

pub fn audit_safe_tool_calls(
    calls: &[crate::llm::ToolCallRequest],
) -> Vec<crate::llm::ToolCallRequest> {
    let sensitive_batch = calls
        .iter()
        .any(|call| tool_call_contains_sensitive_input(&call.name, &call.arguments));
    calls
        .iter()
        .map(|call| {
            let mut projected = audit_safe_tool_call(call);
            if sensitive_batch {
                projected.thought_signature = None;
            }
            projected
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_guide_labels_never_reach_audit_or_provider_replay() {
        for (tool, request) in [
            (
                "browser_session",
                json!({"action":"highlight","guideLabel":"visible note"}),
            ),
            (
                "browser_session",
                json!({"action":"highlight","guide_label":"visible note"}),
            ),
            (
                "computer_use",
                json!({"action":"highlight","target":{"kind":"browser","tab_id":"t","session_id":"s"},"guide_label":"visible note"}),
            ),
            (
                "computer_control",
                json!({"action":"highlight","guide_label":"visible note"}),
            ),
        ] {
            assert!(tool_arguments_contain_sensitive_input(tool, &request));
            assert!(!audit_safe_arguments(tool, &request)
                .to_string()
                .contains("visible note"));
        }
    }

    #[test]
    fn unified_control_projects_each_backend_without_storing_sensitive_input() {
        for (target, action, input) in [
            (
                json!({"kind":"window","window_id":42}),
                "type",
                json!({"text":"unified-secret"}),
            ),
            (
                json!({"kind":"browser","session_id":"session","tab_id":"tab"}),
                "press",
                json!({"key":"Control+unified-secret"}),
            ),
            (
                json!({"kind":"phone","device_id":"local","package_name":"app.example"}),
                "set_text",
                json!({"text":"unified-secret"}),
            ),
        ] {
            let mut arguments = input;
            arguments["action"] = json!(action);
            arguments["target"] = target.clone();
            arguments["observation_id"] = json!("current-observation");
            let projected = audit_safe_arguments("computer_use", &arguments);
            assert_eq!(projected["target"], target);
            assert!(!projected.to_string().contains("unified-secret"));
            assert!(tool_arguments_contain_sensitive_input(
                "computer_use",
                &arguments
            ));
        }
        assert!(
            !audit_safe_arguments_string("computer_use", r#"{"text":"partial-secret"#)
                .contains("partial-secret")
        );
        assert!(!audit_safe_arguments(
            "computer_use",
            &json!({"target":{"kind":"invalid-secret"},"text":"invalid-secret"})
        )
        .to_string()
        .contains("invalid-secret"));
        for tool in ["computer_use", "phone_control"] {
            assert!(!audit_safe_arguments(
                tool,
                &json!({"target":{"kind":"phone","device_id":"local"},"action":"invalid-secret"})
            )
            .to_string()
            .contains("invalid-secret"));
        }
    }

    #[test]
    fn ordered_shortcuts_redact_keytips_and_preserve_only_click_modifier_names() {
        let projected = audit_safe_arguments(
            "computer_control",
            &json!({
                "key_steps":["alt","private"], "modifiers":["ctrl","shift"]
            }),
        );
        assert_eq!(projected["key_steps"]["chordCount"], 2);
        assert_eq!(projected["modifiers"], json!(["ctrl", "shift"]));
        assert!(!projected.to_string().contains("private"));
    }

    #[test]
    fn computer_control_projection_never_contains_typed_text_or_key_sequence() {
        let sentinel = "sentinel-password-4f19";
        let projected = audit_safe_arguments(
            "computer_control",
            &json!({
                "action": "set_value",
                "text": sentinel,
                "key_sequence": "ctrl+sentinel-key",
                "window_id": 42
            }),
        );
        let serialized = serde_json::to_string(&projected).unwrap();
        assert!(!serialized.contains(sentinel));
        assert!(!serialized.contains("sentinel-key"));
        assert_eq!(projected["text"]["charCount"], sentinel.chars().count());
        assert_eq!(projected["key_sequence"]["keyCount"], 2);
    }

    #[test]
    fn browser_session_projection_never_contains_typed_text_selected_values_or_keys() {
        let sentinel = "browser-input-secret-719d";
        let projected = audit_safe_arguments(
            "browser_session",
            &json!({
                "action": "type",
                "sessionId": "browser-a",
                "observationId": "observation-a",
                "targetRef": "e7",
                "text": sentinel,
                "value": format!("selected-{sentinel}"),
                "key": format!("Control+{sentinel}"),
            }),
        );
        let serialized = serde_json::to_string(&projected).unwrap();

        assert!(!serialized.contains(sentinel));
        assert_eq!(projected["text"]["charCount"], sentinel.chars().count());
        assert_eq!(
            projected["value"]["charCount"],
            format!("selected-{sentinel}").chars().count()
        );
        assert_eq!(projected["key"]["keyCount"], 2);
        assert_eq!(projected["action"], "type");
        assert_eq!(projected["targetRef"], "e7");
    }

    #[test]
    fn malformed_streaming_browser_arguments_fail_closed() {
        let projected = audit_safe_arguments_string(
            "browser_session",
            r#"{"action":"type","text":"browser-stream-secret"#,
        );

        assert!(!projected.contains("browser-stream-secret"));
        assert!(projected.contains("redacted"));
    }

    #[test]
    fn valid_desktop_delivery_fields_are_not_reported_as_unknown() {
        let projected = audit_safe_arguments(
            "computer_control",
            &json!({
                "action": "click", "approval_scope": "window_session", "delivery": "foreground",
                "observation_id": "private-token", "window_id": 7606500,
                "x": 211, "y": 433, "coordinate_space": "captured_image_pixels",
            }),
        );
        assert!(projected.get("unknownFieldCount").is_none());
        assert_eq!(projected["approval_scope"], "window_session");
        assert_eq!(projected["delivery"], "foreground");
        assert!(!projected.to_string().contains("private-token"));
        let point = audit_safe_arguments(
            "computer_control",
            &json!({
                "point":{"x":250,"y":750}, "coordinate_space":"normalized_0_1000"
            }),
        );
        assert_eq!(point["point"], json!([250.0, 750.0]));
        assert!(point.get("unknownFieldCount").is_none());
        let invalid = audit_safe_arguments(
            "computer_control",
            &json!({"point":{"x":2, "y":3, "name":"private-text"}}),
        );
        assert!(!invalid.to_string().contains("private-text"));
    }

    #[test]
    fn malformed_streaming_computer_arguments_fail_closed() {
        let projected = audit_safe_arguments_string(
            "computer_control",
            r#"{"action":"type_text","text":"secret"#,
        );
        assert!(!projected.contains("secret"));
        assert!(projected.contains("redacted"));
    }

    #[test]
    fn invalid_sensitive_argument_shapes_are_redacted_before_validation() {
        let sentinel = "nested-invalid-secret-3c22";
        let projected = audit_safe_arguments(
            "computer_control",
            &json!({
                "action": "type_text",
                "text": { "nested": sentinel },
                "key_sequence": ["ctrl", sentinel]
            }),
        );
        let serialized = serde_json::to_string(&projected).unwrap();
        assert!(!serialized.contains(sentinel));
        assert_eq!(projected["text"]["invalidShape"], true);
        assert_eq!(projected["key_sequence"]["invalidShape"], true);
    }

    #[test]
    fn encoded_object_root_reason_and_unknown_fields_cannot_smuggle_text() {
        let sentinel = "root-or-reason-secret-5e81";
        let encoded_root =
            Value::String(format!(r#"{{"action":"type_text","text":"{sentinel}"}}"#));
        let root_projection = audit_safe_arguments("computer_control", &encoded_root);
        assert!(!root_projection.to_string().contains(sentinel));
        assert_eq!(root_projection["invalidShape"], true);
        let raw_projection = audit_safe_arguments_string(
            " computer_control ",
            &serde_json::to_string(&encoded_root).unwrap(),
        );
        assert!(!raw_projection.contains(sentinel));

        let object_projection = audit_safe_arguments(
            "computer_control",
            &json!({
                "action": "type_text",
                "text": "safe-length-only",
                "reason": format!("type {sentinel}"),
                "metadata": { "duplicate": sentinel }
            }),
        );
        let serialized = object_projection.to_string();
        assert!(!serialized.contains(sentinel));
        assert_eq!(object_projection["reason"]["kind"], "reason");
        assert_eq!(object_projection["unknownFieldCount"], 1);
    }
}
