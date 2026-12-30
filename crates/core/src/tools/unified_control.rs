//! One model-facing control vocabulary over the existing registered adapters.
//!
//! This module only projects definitions and routes arguments. The registry
//! still owns admission, permissions and execution; no handler is called here.

use std::borrow::Cow;
use std::collections::BTreeSet;

use serde_json::{json, Map, Value};

use crate::llm::{ToolCallRequest, ToolDefinition};

pub const TOOL_NAME: &str = "computer_use";
tokio::task_local! {
    /// Admission context for a single controller-owned read, never a model argument.
    pub(crate) static HOST_BROWSER_READ: Option<(String, String, u64)>;
}
pub const BACKEND_NAMES: &[&str] = &[
    "browser_session",
    "computer_observe",
    "computer_control",
    "phone_control",
];

#[derive(Debug, Clone, PartialEq)]
pub struct RoutedControlCall {
    pub target_kind: String,
    pub tool_name: &'static str,
    pub arguments: Value,
}

pub fn is_backend(name: &str) -> bool {
    name == "nexa_desktop" || BACKEND_NAMES.contains(&name)
}

pub fn model_name(name: &str) -> &str {
    if is_backend(name) {
        TOOL_NAME
    } else {
        name
    }
}

/// Expand only against the adapters already present in the caller's scope.
/// This is an intersection, never a request to register or enable an adapter.
pub fn expand_allowed_names(requested: &[String], available: &[String]) -> Vec<String> {
    let mut expanded = Vec::new();
    for name in requested {
        let name = super::canonical_tool_name(name);
        for candidate in available {
            if (name == candidate || (name == TOOL_NAME && is_backend(candidate)))
                && !expanded.contains(candidate)
            {
                expanded.push(candidate.clone());
            }
        }
    }
    expanded
}

fn public_action(backend: &str, action: &str) -> String {
    match (backend, action) {
        ("computer_observe", "capture_window" | "capture_desktop") => "observe",
        ("computer_control", "move_mouse") => "move",
        ("computer_control", "type_text") => "type",
        ("computer_control", "key") => "press",
        _ => action,
    }
    .to_string()
}

fn snake_name(name: &str) -> String {
    super::camel_to_snake_case(name)
}

fn canonical_public_value(value: &Value) -> Result<Value, String> {
    match value {
        Value::Object(object) => {
            let mut canonical = Map::new();
            for (key, value) in object {
                let key = snake_name(key);
                if canonical
                    .insert(key.clone(), canonical_public_value(value)?)
                    .is_some()
                {
                    return Err(
                        "Conflicting spellings of the same argument are not allowed.".into(),
                    );
                }
            }
            Ok(Value::Object(canonical))
        }
        Value::Array(values) => values
            .iter()
            .map(canonical_public_value)
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        _ => Ok(value.clone()),
    }
}

fn camel_case_arguments(value: Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(
            object
                .into_iter()
                .map(|(key, value)| {
                    // The scheduler field is shared by every backend definition.
                    let key = if key == "wait_for_previous" {
                        key
                    } else {
                        super::snake_to_camel_case(&key)
                    };
                    (key, camel_case_arguments(value))
                })
                .collect(),
        ),
        Value::Array(values) => {
            Value::Array(values.into_iter().map(camel_case_arguments).collect())
        }
        value => value,
    }
}

/// A flattened provider schema exposes window x/y alongside browser point.
/// Normalize an unambiguous pair before both public and adapter validation.
pub(super) fn normalize_browser_coordinates(
    args: &mut Value,
    schema: &Value,
) -> Result<(), String> {
    let Some(body) = args.as_object_mut() else {
        return Ok(());
    };
    for (x, y, point, alternate, reference) in [
        ("x", "y", "point", "point", "target_ref"),
        ("to_x", "to_y", "end_point", "endPoint", "end_ref"),
    ] {
        let properties = &schema["properties"];
        let field = if properties.get(point).is_some() {
            point
        } else {
            alternate
        };
        // The common schema also accepts the pair form used by native
        // vision models. Convert it before the WebView's object validation.
        if let Some(Value::Array(pair)) = body.get(field) {
            if pair.len() != 2
                || pair
                    .iter()
                    .any(|value| value.as_f64().is_none_or(|n| !n.is_finite() || n < 0.))
            {
                return Err(format!("Supply two nonnegative numbers in {field}."));
            }
            if properties.get(field).is_none() {
                return Err("Use the observed target_ref on this browser host.".into());
            }
            body.insert(field.to_owned(), json!({"x": pair[0], "y": pair[1]}));
        }
        if !body.contains_key(x) && !body.contains_key(y) {
            continue;
        }
        if properties.get(field).is_none() {
            return Err("This browser host accepts observed DOM targets. Observe the tab and use its target_ref for input.".into());
        }
        if body.contains_key(field)
            || body.contains_key(reference)
            || body.contains_key(&super::snake_to_camel_case(reference))
        {
            return Err(format!(
                "Specify a single browser target using {field}, {reference}, or the pair {x}/{y}."
            ));
        }
        if !matches!(
            body.get("action").and_then(Value::as_str),
            Some("move" | "hover" | "highlight" | "click" | "double_click" | "drag" | "scroll")
        ) || (x == "to_x" && body["action"] != "drag")
        {
            return Err("Coordinates apply to browser pointer actions. Destination coordinates apply only to drag.".into());
        }
        let coordinate = |key: &str| {
            body.get(key)
                .and_then(Value::as_f64)
                .is_some_and(|value| value.is_finite() && value >= 0.)
        };
        if !coordinate(x) || !coordinate(y) {
            return Err(format!(
                "Supply both {x} and {y} as nonnegative coordinates from the current observation."
            ));
        }
        let coordinates = json!({"x":body.remove(x), "y":body.remove(y)});
        body.insert(field.to_owned(), coordinates);
    }
    Ok(())
}

pub(super) const UNBOUND_CONTROL: &str = "This short control is stale, ambiguous or mixed with other arguments. No input was sent. Observe the same surface again and use one new control, or use the full target and observation_id.";
pub(crate) const BROWSER_ALIAS_PREFIX: &str = "@nexa:";

fn contains_browser_alias(body: &Map<String, Value>) -> bool {
    let alias = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .is_some_and(|value| value.trim().starts_with(BROWSER_ALIAS_PREFIX))
    };
    // Keys have already been canonicalized, including condition.targetRef.
    // A wait cannot consume a one-step alias. Comparing it to native DOM
    // refs would incorrectly satisfy element_absent on a complete page.
    alias(body.get("target_ref"))
        || alias(body.get("end_ref"))
        || body.get("condition").is_some_and(|condition| {
            alias(condition.get("ref")) || alias(condition.get("target_ref"))
        })
}

/// Route a public request without granting authority or retrying another host.
/// Legacy backend calls are deliberately left untouched for replay compatibility.
pub fn route_call(name: &str, args: &Value) -> Result<Option<RoutedControlCall>, String> {
    route_call_impl(name, args, true)
}

/// The phone returns a tapPoint pair, while the shared tool asks for x/y.
/// Accept an exact copy of that pair or the browser-style point object only
/// for an explicit phone target. Keep the original pixel units and never
/// manufacture a device, package, observation, or second input.
pub(super) fn normalize_phone_coordinates(args: &mut Value) -> Result<(), &'static str> {
    if args.pointer("/target/kind").and_then(Value::as_str) != Some("phone") {
        return Ok(());
    }
    let body = args
        .as_object_mut()
        .expect("phone target requires an object");
    for name in ["tapPoint", "tap_point", "point"] {
        let Some(point) = body.remove(name) else {
            continue;
        };
        if body.contains_key("x")
            || body.contains_key("y")
            || body.contains_key("node_id")
            || body.contains_key("nodeId")
        {
            return Err("Choose one phone node or one screenshot point. Do not combine targets.");
        }
        let (x, y) = match point {
            Value::Array(pair) if pair.len() == 2 => (pair[0].clone(), pair[1].clone()),
            Value::Object(pair)
                if pair.len() == 2 && pair.contains_key("x") && pair.contains_key("y") =>
            {
                (pair["x"].clone(), pair["y"].clone())
            }
            _ => {
                return Err(
                    "Use the exact screenshot tapPoint pair or x and y in screenshot pixels.",
                )
            }
        };
        if [&x, &y]
            .iter()
            .any(|n| n.as_f64().is_none_or(|v| !v.is_finite() || v < 0.))
        {
            return Err("Phone screenshot coordinates must be nonnegative numbers.");
        }
        body.insert("x".into(), x);
        body.insert("y".into(), y);
    }
    // Some providers use click for both nodes and screenshot points.
    // Route the latter through the stricter native screenshot recheck.
    if body.get("action").and_then(Value::as_str) == Some("click")
        && body.contains_key("x")
        && body.contains_key("y")
        && !body.contains_key("node_id")
        && !body.contains_key("nodeId")
    {
        body.insert("action".into(), json!("tap"));
    }
    Ok(())
}

/// Strip only inert companion fields from a desktop launch, before either
/// schema validation or approval. Never turn a mixed input into a launch.
pub(crate) fn normalize_desktop_launch(args: &mut Value) -> Result<(), &'static str> {
    let destination = match args["action"].as_str() {
        Some("open_app") => "app",
        Some("open_url") => "url",
        _ => return Ok(()),
    };
    let fields = args.as_object_mut().ok_or("Expected a desktop launch.")?;
    for (key, value) in fields.iter() {
        let allowed = match key.as_str() {
            "action" => true,
            field if field == destination => value.as_str().is_some_and(|v| !v.trim().is_empty()),
            "frame" => value.is_null() || value.as_u64().is_some(),
            "more" => value.is_null() || value.is_boolean(),
            "wait_for_previous" => value.is_boolean(),
            "view" => {
                value.is_null() || matches!(value.as_str(), Some("active" | "desktop" | "detail"))
            }
            "intent" => {
                value.is_null()
                    || matches!(
                        value.as_str(),
                        Some("draft" | "revise" | "append" | "submit")
                    )
            }
            "submit" => value.is_null() || value == false,
            "x" | "y" | "to_x" | "to_y" | "scroll_x" | "scroll_y" | "button" | "click_count"
            | "key_sequence" | "text" | "app" | "url" | "modifiers" | "highlight_style" => {
                value.is_null()
            }
            _ => false,
        };
        if !allowed {
            return Err("Launch accepts only one destination and no additional input.");
        }
    }
    if !fields.contains_key(destination) {
        return Err("Missing launch destination.");
    }
    fields.retain(|k, _| k == "action" || k == destination || k == "wait_for_previous");
    Ok(())
}

fn route_call_impl(
    name: &str,
    args: &Value,
    prepare_observation: bool,
) -> Result<Option<RoutedControlCall>, String> {
    if name != TOOL_NAME {
        return Ok(None);
    }
    let mut canonical = canonical_public_value(args)?;
    normalize_phone_coordinates(&mut canonical)?;
    let mut body = canonical
        .as_object()
        .cloned()
        .ok_or_else(|| "computer_use arguments must be one object.".to_string())?;
    // Only a sealed, current model step can expand a short control. No other
    // route, including replay of a full target with a leftover ID, can use it.
    if body.contains_key("control") || contains_browser_alias(&body) {
        return Err(UNBOUND_CONTROL.into());
    }
    let action = body
        .get("action")
        .and_then(Value::as_str)
        .filter(|action| !action.is_empty())
        .ok_or_else(|| "computer_use requires an action.".to_string())?
        .to_ascii_lowercase();
    // Only the dedicated desktop session registers this adapter. A
    // missing target cannot select a window or bypass its observation.
    if !body.contains_key("target")
        && (body.contains_key("frame")
            || matches!(
                action.as_str(),
                "open_app" | "open_url" | "observe" | "look" | "list_windows"
            ))
    {
        body.insert("action".into(), Value::String(action));
        let mut arguments = Value::Object(body);
        crate::live_analysis::fast_control::normalize_pointer(&mut arguments)?;
        crate::live_analysis::fast_sequence::compile(&mut arguments)?;
        normalize_desktop_launch(&mut arguments)?;
        return Ok(Some(RoutedControlCall {
            target_kind: "desktop".into(),
            tool_name: "nexa_desktop",
            arguments,
        }));
    }
    let mut target = body
        .remove("target")
        .and_then(|target| target.as_object().cloned())
        .ok_or_else(|| "computer_use requires an explicit target.kind.".to_string())?;
    let kind = target
        .remove("kind")
        .and_then(|kind| kind.as_str().map(str::to_ascii_lowercase))
        .ok_or_else(|| "computer_use target.kind must name an available surface.".to_string())?;
    // This hint affects the ephemeral model view only. The adapter still
    // takes the same approved observation and never sees a new input flag.
    if let Some(detail) = body.remove("include_visual_analysis") {
        if !detail.is_boolean()
            || action != "observe"
            || !matches!(kind.as_str(), "browser" | "window")
        {
            return Err(
                "include_visual_analysis is a boolean for browser or window observe only.".into(),
            );
        }
    }
    if [
        "session_id",
        "tab_id",
        "window_id",
        "device_id",
        "package_name",
    ]
    .iter()
    .any(|field| body.contains_key(*field))
    {
        return Err("Put the surface identity only inside target; do not mix target and top-level identities.".into());
    }
    if let Some(token) = body.get("observation_id") {
        if token.as_str().is_none_or(|token| token.trim().is_empty()) {
            return Err("observation_id must be a nonempty observation token.".into());
        }
    }
    let tool_name = match kind.as_str() {
        "browser" => {
            if target
                .keys()
                .any(|key| !matches!(key.as_str(), "session_id" | "tab_id"))
            {
                return Err("A browser target accepts only session_id and tab_id; window targets cannot be mixed into it.".into());
            }
            for (key, value) in target {
                if value.as_str().is_none_or(|value| value.trim().is_empty()) {
                    return Err(format!("target.{key} must be a nonempty identifier."));
                }
                body.insert(key, value);
            }
            if matches!(action.as_str(), "close_session" | "close_tab")
                && !body.contains_key("session_id")
            {
                return Err(
                    "Closing requires target.session_id for the exact browser session.".into(),
                );
            }
            if action == "close_tab" && !body.contains_key("tab_id") {
                return Err(
                    "Closing a tab requires target.tab_id for the exact browser tab.".into(),
                );
            }
            body.insert("action".into(), Value::String(action));
            return Ok(Some(RoutedControlCall {
                target_kind: kind,
                tool_name: "browser_session",
                arguments: camel_case_arguments(Value::Object(body)),
            }));
        }
        "phone" => {
            if let Some(count) = body.remove("click_count") {
                if action != "tap"
                    || body.contains_key("tap_count")
                    || !matches!(count.as_u64(), Some(1 | 2))
                {
                    return Err("Android tap_count is 1 or 2 on a fresh screenshot tap. Do not combine counts.".into());
                }
                body.insert("tap_count".into(), count);
            }
            if target
                .keys()
                .any(|key| !matches!(key.as_str(), "device_id" | "package_name"))
            {
                return Err("A phone target accepts only device_id and package_name.".into());
            }
            let device = target.get("device_id").and_then(Value::as_str);
            let package = target.get("package_name").and_then(Value::as_str);
            if target
                .values()
                .any(|value| value.as_str().is_none_or(|s| s.trim().is_empty()))
            {
                return Err("Phone target identifiers must be nonempty strings.".into());
            }
            if action == "list_devices" {
                if !target.is_empty() {
                    return Err("list_devices takes only target.kind=phone.".into());
                }
            } else if device.is_none() {
                return Err("Select target.device_id from action=list_devices, including local for this phone.".into());
            }
            let observed_input = matches!(
                action.as_str(),
                super::verified_sequence::ACTION
                    | "tap"
                    | "click"
                    | "set_text"
                    | "scroll_forward"
                    | "scroll_backward"
                    | "back"
                    | "highlight"
            );
            if action == "highlight"
                && (device != Some("local")
                    || body
                        .get("node_id")
                        .and_then(Value::as_u64)
                        .is_none_or(|n| n >= 512)
                    || body.keys().any(|k| {
                        !matches!(
                            k.as_str(),
                            "action" | "node_id" | "observation_id" | "highlight_style"
                        )
                    }))
            {
                return Err(
                    "A phone guide requires one visible local node and no input fields.".into(),
                );
            }
            if (observed_input || action == "open_app") && package.is_none() {
                return Err("This phone action requires target.package_name from the observed app or app inventory.".into());
            }
            if prepare_observation && observed_input && !body.contains_key("observation_id") {
                return Err(
                    "Use the current observation_id from this phone and app before input.".into(),
                );
            }
            if package.is_some()
                && matches!(action.as_str(), "status" | "list_apps" | "home" | "recents")
            {
                return Err(
                    "This device-wide phone action does not accept a target package.".into(),
                );
            }
            body.extend(target);
            body.insert("action".into(), Value::String(action));
            let arguments = camel_case_arguments(Value::Object(body));
            // The audit-only identity projection deliberately discards
            // coordinates and node IDs. It cannot be used for dispatch.
            if prepare_observation {
                super::phone_control_tool::validate_phone_gesture(&arguments)
                    .map_err(|e| e.to_string())?;
            }
            return Ok(Some(RoutedControlCall {
                target_kind: kind,
                tool_name: "phone_control",
                arguments,
            }));
        }
        "desktop" => {
            if !matches!(action.as_str(), "observe" | "screenshot") || !target.is_empty() {
                return Err(
                    "A desktop target supports only a read-only screenshot (observe) and takes no identifiers.".into(),
                );
            }
            // Archived receipts can be read on a different host. Only execution
            // needs the Windows capture adapter and user-supplied options.
            if prepare_observation {
                super::computer_use_tool::validate_desktop_observation(&body)?;
            }
            body.insert("action".into(), Value::String("capture_desktop".into()));
            "computer_observe"
        }
        "window" => {
            if target.keys().any(|key| key != "window_id") {
                return Err("A window target accepts only window_id; browser identities cannot be mixed into it.".into());
            }
            // Reject malformed points before approval. A shape error cannot
            // invalidate an observation and must never cause a target refresh.
            if prepare_observation
                && body.get("point").is_some_and(|point| {
                    serde_json::from_value::<super::computer_use_tool::ScreenshotPoint>(
                        point.clone(),
                    )
                    .is_err()
                })
            {
                return Err("Invalid window point. No input was sent. Keep the latest target and observation_id, remove point and pass numeric x and y in captured_image_pixels.".into());
            }
            if let Some(window) = target.remove("window_id") {
                let id = window
                    .as_u64()
                    .or_else(|| window.as_str().and_then(|text| text.parse().ok()))
                    .filter(|id| *id > 0)
                    .ok_or_else(|| {
                        "target.window_id must be a positive window identifier.".to_string()
                    })?;
                body.insert("window_id".into(), Value::from(id));
            }
            let (backend, action) = match action.as_str() {
                "observe" if prepare_observation && !body.contains_key("observation_id") => {
                    if !body.contains_key("window_id") { return Err("Window observation requires target.window_id. Discover the intended app with action=list_windows first.".into()); }
                    ("computer_observe", "capture_window")
                }
                "observe" => ("computer_observe", "capture_window"),
                "list_windows" | "wait_for_window" | "wait_for_change" | "cursor_position" => ("computer_observe", action.as_str()),
                "type" => ("computer_control", "type_text"),
                "press" => ("computer_control", "key"),
                "move" => ("computer_control", "move_mouse"),
                "focus_window" | "highlight" | "click" | "drag" | "scroll" | "invoke" | "expand" | "collapse" | "set_value" => ("computer_control", action.as_str()),
                _ => return Err("Unsupported action for target.kind=window. Choose an advertised window operation.".into()),
            };
            body.insert("action".into(), Value::String(action.to_string()));
            backend
        }
        _ => return Err("Unsupported target.kind. Choose an advertised surface.".into()),
    };
    Ok(Some(RoutedControlCall {
        target_kind: kind,
        tool_name,
        arguments: Value::Object(body),
    }))
}

/// Parse a complete request without relaxing the execution argument contract.
pub fn route_call_str(name: &str, args: Option<&str>) -> Option<RoutedControlCall> {
    if name != TOOL_NAME {
        return None;
    }
    let value = super::parse_tool_arguments_value(args?).ok()?;
    route_call(name, &value).ok().flatten()
}

/// Resolve only receipt identity from a public call's durable, audit-safe args.
/// Input text and tokens may have been replaced by redaction objects. They are
/// neither execution arguments nor authority; host receipts retain consumed
/// tokens and process identities. Keep a surviving string token for old traces.
/// Execution and capability admission must continue to use `route_call`.
pub fn route_receipt_str(name: &str, args: Option<&str>) -> Option<RoutedControlCall> {
    if name != TOOL_NAME {
        return None;
    }
    let value = super::parse_tool_arguments_value(args?).ok()?;
    let canonical = canonical_public_value(&value).ok()?;
    let body = canonical.as_object()?;
    if contains_browser_alias(body) {
        return None;
    }
    let mut identity = Map::new();
    // Retain forbidden top-level identities so malformed mixed targets cannot
    // become valid merely by projecting away the conflicting fields.
    for key in [
        "action",
        "target",
        "control",
        "session_id",
        "tab_id",
        "window_id",
        "device_id",
        "package_name",
    ] {
        if let Some(value) = body.get(key) {
            identity.insert(key.into(), value.clone());
        }
    }
    if body
        .get("key_sequence")
        .is_some_and(crate::tool_argument_projection::window_close_shortcut)
        && body.get("action").and_then(Value::as_str) == Some("press")
        && canonical.pointer("/target/kind").and_then(Value::as_str) == Some("window")
    {
        identity.insert(
            "key_sequence".into(),
            json!({"kind":"keySequence","windowClose":true}),
        );
    }
    if let Some(token) = body
        .get("observation_id")
        .and_then(Value::as_str)
        .filter(|token| !token.trim().is_empty() && *token != "<observation-token-redacted>")
    {
        identity.insert("observation_id".into(), json!(token));
    }
    route_call_impl(name, &Value::Object(identity), false)
        .ok()
        .flatten()
}

/// Preserve the original model call/call ID; provide resolved facts to receipt
/// consumers that already operate on the existing backend vocabulary.
pub fn effective_request(call: &ToolCallRequest) -> Cow<'_, ToolCallRequest> {
    let Some(routed) = route_call_str(&call.name, Some(&call.arguments)) else {
        return Cow::Borrowed(call);
    };
    let mut resolved = call.clone();
    resolved.name = routed.tool_name.to_string();
    resolved.arguments = routed.arguments.to_string();
    Cow::Owned(resolved)
}

fn public_property_schema(value: &Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(
            object
                .iter()
                .map(|(key, value)| {
                    let value = match key.as_str() {
                        "properties" => value
                            .as_object()
                            .map(|properties| {
                                Value::Object(
                                    properties
                                        .iter()
                                        .map(|(name, schema)| {
                                            (snake_name(name), public_property_schema(schema))
                                        })
                                        .collect(),
                                )
                            })
                            .unwrap_or_else(|| value.clone()),
                        "required" => value
                            .as_array()
                            .map(|fields| {
                                Value::Array(
                                    fields
                                        .iter()
                                        .map(|field| {
                                            field
                                                .as_str()
                                                .map(|field| Value::String(snake_name(field)))
                                                .unwrap_or_else(|| field.clone())
                                        })
                                        .collect(),
                                )
                            })
                            .unwrap_or_else(|| value.clone()),
                        "description" => value
                            .as_str()
                            .map(|text| {
                                Value::String(
                                    text.replace("browser_session", TOOL_NAME)
                                        .replace("computer_observe", TOOL_NAME)
                                        .replace("computer_control", TOOL_NAME)
                                        .replace("capture_window", "observe")
                                        .replace("type_text", "type")
                                        .replace("move_mouse", "move")
                                        .replace("targetRef", "target_ref")
                                        .replace("endRef", "end_ref")
                                        .replace("promptText", "prompt_text")
                                        .replace("Required for key.", "Required for press."),
                                )
                            })
                            .unwrap_or_else(|| value.clone()),
                        _ => public_property_schema(value),
                    };
                    (key.clone(), value)
                })
                .collect(),
        ),
        Value::Array(values) => Value::Array(values.iter().map(public_property_schema).collect()),
        _ => value.clone(),
    }
}

fn merge_property(properties: &mut Map<String, Value>, name: String, schema: Value) {
    match properties.get_mut(&name) {
        None => {
            properties.insert(name, schema);
        }
        Some(existing) if *existing == schema => {}
        Some(existing) => {
            if let Some(variants) = existing.get_mut("anyOf").and_then(Value::as_array_mut) {
                if !variants.contains(&schema) {
                    variants.push(schema);
                }
            } else {
                *existing = json!({"anyOf":[existing.clone(),schema]});
            }
        }
    }
}

// Shared fields otherwise inherit several long, backend-specific descriptions.
// Keep their units and evidence requirements in one place. The registered
// adapters retain their full validation rules and detailed tool-help text.
fn public_parameter_help(name: &str) -> Option<&'static str> {
    Some(match name {
        "observation_id" => "Latest token for this exact target.",
        "window_id" => "Exact window ID for observe/input; optional inventory filter.",
        "session_id" => "Observed browser session; required to close it.",
        "tab_id" => "Observed browser tab; required to close it.",
        "device_id" => "Exact list_devices ID; local denotes this phone.",
        "element_id" => "Observed UIA control; prefer it to pixels, including for menu items.",
        "to_element_id" => "Observed destination UIA element for drag.",
        "coordinate_space" => "Browser defaults to viewport_css_pixels, window to captured_image_pixels. For either image use normalized_0_1000 or normalized_0_1. Window crops use detail_pixels, attached desktop.jpg uses desktop_pixels.",
        "point" => "Pointer position in coordinate_space. Choose a point or a ref.",
        "x" => "Horizontal position; supply x/y together.",
        "y" => "Vertical position; supply x/y together.",
        "to_x" => "Drag endpoint; pair with to_y or use a destination ref.",
        "to_y" => "Drag endpoint; pair with to_x.",
        "scroll_x" => "Rightward CSS pixels (browser) or wheel steps (window).",
        "scroll_y" => "Downward CSS pixels (browser) or wheel steps (window).",
        "query" => "Browser control name, role or tag; phone app search.",
        "offset" => "Inventory or observation nextOffset; retain filters when paging.",
        "url" => "Address for create_session, open_tab or navigate.",
        "after_diagnostic_cursor" => "Return newer console/network diagnostics.",
        "click_count" => "Click count, default 1.",
        "button" => "Mouse button, default left.",
        "include_elements" => "Include controls with the capture.",
        "max_elements" => "Maximum observed controls to return.",
        "expected_window_title" => "Expected exact parent window title after click.",
        "drag_duration_ms" => "Duration to hold during drag.",
        "process_id" => "Exact launched PID for list_windows or wait_for_window.",
        "app_name" => "Exact case-insensitive inventory app name; combined with PID if supplied.",
        "text_context" => "Focused editor or document ranges with include_elements. Empty means an empty read; omitted means unavailable.",
        "include_visual_text" => "Also return local OCR text and boxes from the window capture.",
        "detail_region" => "Additional native-pixel window crop. Use the overview or observed IDs for input.",
        "key_sequence" => "One window chord, e.g. ctrl+s. Use key_steps for ordered chords; use type for printable text.",
        "key_steps" => "Window chords pressed and released in order, e.g. [\"alt\",\"h\",\"b\"].",
        "approval_scope" => "For continuous screen guidance use window_screen_session on each window observe/input to include the visible desktop after separate approval. window_session shares the window only. action requests one-time approval.",
        _ => return None,
    })
}

// These are annotations only. Keep every adapter's types, constraints and
// action/target branches intact. An empty hint drops redundant prose while
// None preserves the native hint (e.g. wait conditions vary across hosts).
fn fast_parameter_help(kind: &str, name: &str) -> Option<&'static str> {
    Some(match (kind, name) {
        ("phone","x"|"y")=>"Screenshot pixels, never display bounds.",
        ("phone","tap_count")=>"One gesture. 2 only for a requested double tap.",
        (_, "button" | "click_count" | "drag_duration_ms" | "expected_window_title"
            | "include_elements" | "max_elements" | "max_results" | "poll_interval_ms"
            | "reason" | "timeout_ms" | "to_y" | "x" | "y") => "",
        (_, "wait_for_previous") => "Wait for earlier calls in this turn.",
        (_, "observation_id") => "Required for targeted input. Copy the latest token for this target.",
        (_, "offset") => "Use nextOffset with unchanged filters.",
        (_, "highlight_style") => "Highlight only. Respect dismissed guides.",
        ("browser", "coordinate_space") => "Defaults to CSS pixels. Both points use the same units.",
        ("browser", "target_ref") => "Copy the chosen element's ref for DOM input.",
        ("browser", "point") => "Visible pointer target instead of target_ref.",
        ("browser", "end_point") => "Drag only, visible destination instead of end_ref.",
        ("browser", "end_ref") => "Drag only, destination ref.",
        ("browser", "scroll_x") => "CSS px right.",
        ("browser", "scroll_y") => "CSS px down.",
        ("browser", "delivery") => "Default webview. Windows foreground moves cursor. Background only by explicit request, never for retry.",
        ("browser", "query") => "Observe by name, role or tag.",
        ("browser", "url") => "create_session, open_tab or navigate.",
        ("browser", "session_id") => "Required to close a session or tab.",
        ("browser", "tab_id") => "Required to close a tab.",
        ("browser", "value") => "Select one value.",
        ("browser", "values") => "Select exact values instead of value. [] clears multi-select.",
        ("browser", "checked") => "Required for set_checked. Radios only accept true. Verify before retry.",
        ("browser", "key") => "Non-text key. Use modifiers for shortcuts when available.",
        ("browser", "download_to") => "Windows click/press. New permitted path, one download up to 100 MiB in 120 s.",
        ("browser", "dialog_responses") => "Windows. Exact authorized dialogs in order, once for this URL. prompt_text only for prompt.",
        ("browser", "files") => "Permitted paths for upload_files, 100 MiB total. [] clears. Verify server upload separately.",
        ("phone", "query") => "App search.",
        ("phone", "device_id") => "Exact device or local.",
        ("window", "app_name") => "Exact app filter, case insensitive.",
        ("window", "process_id") => "Launched PID filter.",
        ("window", "include_titles") => "Requires consent and app_name, process_id or window_id.",
        ("window", "approval_scope") => "action once. window_session shares one window. window_screen_session adds all screens each time with separate approval.",
        ("window", "capture_mode") => "som labels controls.",
        ("window", "detail_region") => "Crop in native window pixels.",
        ("window", "text_context") => "Needs include_elements. Omitted ranges mean unavailable.",
        ("window", "coordinate_space") => "Default window image. detail_pixels for crop, desktop_pixels for attached desktop.jpg.",
        ("window", "point") => "Prefer numeric x and y. Never encode a point as text.",
        ("window", "to_x") => "Drag to_x/to_y or to_element_id.",
        ("window", "element_id") => "Exact current UIA control, instead of x and y.",
        ("window", "to_element_id") => "Drag destination.",
        ("window", "scroll_x") => "Wheel steps right.",
        ("window", "scroll_y") => "Wheel steps down.",
        ("window", "delivery") => "Default auto. Background only for explicitly requested semantic clicks, never for retry.",
        ("window", "key_sequence") => "One chord, e.g. ctrl+s.",
        ("window", "key_steps") => "Ordered chords instead of key_sequence.",
        ("window", "text") => "Prefer set_value to replace/clear. type takes 1-8000 characters with up to 32 tabs/newlines. No passwords.",
        _ => return public_parameter_help(name),
    })
}

pub(super) fn press_argument_help(tool: &str, args: &Value) -> Option<&'static str> {
    let kind = match (tool, args["action"].as_str()?) {
        (TOOL_NAME, "press") => args.pointer("/target/kind")?.as_str()?,
        ("computer_control", "key") => "window",
        ("browser_session", "press") => "browser",
        _ => return None,
    };
    match kind {
        "window" => Some(" For a window press use key_sequence for one chord or key_steps for an ordered sequence."),
        "browser" => Some(" For a browser press use key for the requested non-text key."),
        _ => None,
    }
}

fn inventory_action(kind: &str) -> Option<&'static str> {
    match kind {
        "browser" => Some("list_sessions"),
        "window" => Some("list_windows"),
        "phone" => Some("list_devices"),
        _ => None,
    }
}

fn discovery_examples(schema: &Value) -> Vec<String> {
    let Some(kinds) = schema
        .pointer("/properties/target/properties/kind/enum")
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let supports = |action: &str| {
        schema
            .pointer("/properties/action/enum")
            .and_then(Value::as_array)
            .is_some_and(|actions| actions.iter().any(|entry| entry == action))
    };
    let mut examples: Vec<_> = kinds
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|kind| {
            let action = inventory_action(kind)?;
            supports(action).then(|| json!({"action":action,"target":{"kind":kind}}).to_string())
        })
        .collect();
    if examples.is_empty() && supports("observe") && kinds.iter().any(|kind| kind == "desktop") {
        examples.push(json!({"action":"observe","target":{"kind":"desktop"}}).to_string());
    }
    examples
}

// The error already names the bad field. Keep its correction beside the
// action/target envelope instead of listing unrelated adapters' properties.
pub(super) fn repair_input(schema: &Value, code: &str) -> String {
    if schema["properties"].get("frame").is_some() && schema["properties"].get("target").is_none() {
        return "Use observe for the current numbered desktop. Use one action per new frame. Use switch_app when canSwitchExisting is true for the caller's named app. Check foregroundVerified. Only for a new app press Win once, inspect Start, use a visible icon or locate the exact app in Search. Never run a path, command or a blind Enter. Never replay uncertain input.".into();
    }

    if matches!(
        code,
        "missing_required_arguments"
            | "invalid_arguments_shape"
            | "invalid_arguments_json"
            | "invalid_control_target"
    ) {
        let examples = discovery_examples(schema);
        if !examples.is_empty() {
            return format!(
                "Choose one target. Read-only discovery calls include {}.",
                examples.join(" or ")
            );
        }
    }
    let mut hint = String::from("Supply one action and target.kind.");
    if let Some(target) = schema
        .pointer("/properties/target/properties")
        .and_then(Value::as_object)
    {
        let ids = target
            .keys()
            .map(String::as_str)
            .filter(|name| *name != "kind")
            .collect::<Vec<_>>();
        if !ids.is_empty() {
            hint.push_str(&format!(
                " Put applicable identity fields ({}) inside target.",
                ids.join(", ")
            ));
        }
    }
    if schema.pointer("/properties/observation_id").is_some() {
        hint.push_str(" Keep observation_id beside action.");
    }
    hint
}

fn control_description(
    kinds: &BTreeSet<&str>,
    actions: &BTreeSet<String>,
    window_input: bool,
    fast: bool,
) -> String {
    let mut description = if fast {
        // tool_search shows only the first line. List each authorized surface
        // and its first read there, before adapter-specific guidance.
        let choices = kinds
            .iter()
            .map(
                |kind| match inventory_action(kind).filter(|action| actions.contains(*action)) {
                    Some(action) => format!("{kind} ({action})"),
                    None if *kind == "desktop" => "desktop (read-only observe)".to_string(),
                    None => kind.to_string(),
                },
            )
            .collect::<Vec<_>>();
        format!("Fast mode. Set target.kind to {}.\n", choices.join(", "))
    } else {
        String::from("Observe and operate the explicitly selected surface. ")
    };
    if kinds.contains("browser") {
        description.push_str(if fast {
            r#"For browser DOM input use {"action":"<action>","target":{"kind":"browser","session_id":"<sessionId>","tab_id":"<tabId>"},"observation_id":"<observationId>","target_ref":"<ref>"}. Substitute the requested action and exact IDs from the latest observation. Recover tabs with list_tabs. "#
        } else {
            "Browser pages use target.kind=browser with session_id/tab_id and fresh DOM target_ref evidence. When available, use point={x,y} and drag end_point={x,y} in viewport CSS pixels or the chosen coordinate_space. Recover tabs with list_sessions/list_tabs. "
        });
    }
    if kinds.contains("desktop") {
        description.push_str(if fast {
            "Desktop screenshot covers all visible screens with separate approval. "
        } else {
            "Read the visible screen across apps, popups or uncapturable windows with target.kind=desktop action=observe (or screenshot). No focus change; separate approval, read-only. "
        });
    }
    if kinds.contains("phone") {
        if fast && actions.contains("open_app") {
            description.push_str(
                "Use list_apps and open_app only for a named local launcher entry marked canOpen. ",
            );
        }
        description.push_str(if fast {
            "Android: select target.device_id and check status. Use recents to switch, home to find a launcher icon. Inspect the new screen. Use the current observation_id and target.package_name. Click a visible clickNodeId. For taps use screenshot tapPoint pixels (tap_count=2 only for double tap), never display bounds. Scroll via scrollNodeId or screenshot x,y. Verify the new screen before acting. "
        } else {
            "For Android, list_devices with target.kind=phone. Select a connected, control-enabled paired device or local on the phone itself. Use its exact target.device_id and check status. Observe nodes or request a screenshot for pixel taps. Targeted input requires target.package_name and the latest observation_id. Use node_id for click or set_text. A focused editor advertising nativeTextInput accepts set_text without node_id. "
        });
    }
    if kinds.contains("window") {
        description.push_str(if !window_input {
            "Read native windows with target.window_id and inventory observation_id. "
        } else if fast {
            "Native windows need target.window_id. Click visible items with numeric x and y in captured_image_pixels or an exact element_id. For UIA request include_elements=true. "
        } else {
            "Native windows use target.kind=window with window_id and fresh UIA element_id or captured-image coordinates. "
        });
        if window_input && actions.contains("list_windows") {
            description.push_str(if fast {
                "Observe with inventory observation_id before input. "
            } else {
                "Use list_windows for discovery. Observe an exact window_id with capture approval; an inventory observation_id binds its identity. "
            });
        }
    }
    if actions.contains("highlight") {
        description.push_str(
            "For guidance use highlight on a visible observed target to point without clicking. ",
        );
    }
    description.push_str(if !window_input && !kinds.contains("browser") && !kinds.contains("phone") {
        "Read-only. Use the latest observation for this target."
    } else if fast {
        "Use the latest observation_id for input. Act once. Verify from returned state. Wait only if needed. Observe after uncertain input."
    } else {
        "Use the latest observation of the same target. Verify the requested effect. After uncertain input, observe before acting again."
    });
    description
}

/// Build from registered, already-scoped backend definitions. Disabled adapters
/// contribute neither actions nor parameter shapes to the public interface.
pub(crate) fn definition(
    backends: &[ToolDefinition],
    mode: crate::app_settings::ComputerUseMode,
) -> Option<ToolDefinition> {
    if let [session] = backends {
        if session.name == "nexa_desktop" {
            let mut tool = session.clone();
            tool.name = TOOL_NAME.to_owned();
            return Some(tool);
        }
    }
    if backends.is_empty() {
        return None;
    }
    let mut properties = Map::new();
    let mut targets = Map::new();
    let mut kinds = BTreeSet::new();
    let mut actions = BTreeSet::new();
    let mut variants = Vec::new();
    let mut window_input = false;
    // Chat, Live and headless hosts install the same adapters in different
    // orders. Keep one stable schema (including anyOf/oneOf ordering) for a
    // given scope, independent of registration order.
    for backend in BACKEND_NAMES
        .iter()
        .filter_map(|&name| backends.iter().find(|backend| backend.name == name))
    {
        let kind = match backend.name.as_str() {
            "browser_session" => "browser",
            "phone_control" => "phone",
            _ => "window",
        };
        let schema = &backend.parameters;
        let Some(backend_actions) = schema
            .pointer("/properties/action/enum")
            .and_then(Value::as_array)
        else {
            continue;
        };
        let Some(backend_properties) = schema.get("properties").and_then(Value::as_object) else {
            continue;
        };
        if backend.name == "computer_observe"
            && backend_actions
                .iter()
                .any(|action| action == "capture_desktop")
        {
            kinds.insert("desktop");
            actions.insert("observe".to_string());
            actions.insert("screenshot".to_string());
            variants.push(json!({
                "type": "object", "properties": {
                    "action": {"enum":["observe","screenshot"]},
                    "target": {"type":"object", "properties":{"kind":{"const":"desktop"}}, "required":["kind"], "additionalProperties":false},
                    "approval_scope": {"const":"action"},
                    "wait_for_previous": {"type":"boolean"}
                }, "required":["action","target"], "additionalProperties":false
            }));
        }
        // The dedicated local Android host verifies a named launcher entry
        // for this turn. A paired host has no such local launch authority.
        let local_phone =
            kind == "phone" && schema["properties"]["deviceId"]["enum"] == json!(["local"]);
        let backend_actions = backend_actions
            .iter()
            .filter_map(Value::as_str)
            .filter(|action| *action != "capture_desktop")
            .filter(|action| {
                !(mode.is_fast() && kind == "phone" && !local_phone && *action == "open_app")
            })
            .map(|action| public_action(&backend.name, action))
            .collect::<Vec<_>>();
        if backend_actions.is_empty() {
            if backend.name == "computer_observe" && kinds.contains("desktop") {
                properties
                    .entry("approval_scope")
                    .or_insert(json!({"type":"string","enum":["action"]}));
                properties
                    .entry("wait_for_previous")
                    .or_insert(json!({"type":"boolean"}));
            }
            continue;
        }
        kinds.insert(kind);
        window_input |= backend.name == "computer_control";
        actions.extend(backend_actions.iter().cloned());
        let mut target_properties = Map::new();
        target_properties.insert("kind".into(), json!({"type":"string","const":kind}));
        let mut target_required = vec![Value::String("kind".into())];
        let mut required = vec![
            Value::String("action".into()),
            Value::String("target".into()),
        ];
        let backend_required = schema
            .get("required")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for (name, property) in backend_properties {
            if name == "action" {
                continue;
            }
            let public = snake_name(name);
            let mut property = public_property_schema(property);
            let help = if mode.is_fast() {
                fast_parameter_help(kind, &public)
            } else {
                public_parameter_help(&public)
            };
            if let (Some(help), Some(object)) = (help, property.as_object_mut()) {
                if help.is_empty() {
                    object.remove("description");
                } else {
                    object.insert("description".into(), json!(help));
                }
            }
            if matches!(
                public.as_str(),
                "session_id" | "tab_id" | "window_id" | "device_id" | "package_name"
            ) {
                // Only the root needs the description. The condition still
                // enforces this adapter's exact type, bounds and allowed keys.
                let mut condition = property.clone();
                if let Some(object) = condition.as_object_mut() {
                    object.remove("description");
                }
                target_properties.insert(public.clone(), condition);
                merge_property(&mut targets, public.clone(), property);
                if backend_required
                    .iter()
                    .any(|field| field.as_str() == Some(name))
                {
                    target_required.push(Value::String(public));
                }
            } else {
                merge_property(&mut properties, public.clone(), property);
                if backend_required
                    .iter()
                    .any(|field| field.as_str() == Some(name))
                {
                    required.push(Value::String(public));
                }
            }
        }
        variants.push(json!({"type":"object","properties":{
            "action":{"enum":backend_actions},
            "target":{"type":"object","properties":target_properties,"required":target_required,"additionalProperties":false}
        },"required":required}));
    }
    if kinds.is_empty() {
        return None;
    }
    let description = control_description(&kinds, &actions, window_input, mode.is_fast());
    if actions.contains("observe") && (kinds.contains("browser") || kinds.contains("window")) {
        properties.insert("include_visual_analysis".into(), json!({
            "type":"boolean",
            "description":"For browser or window observe, request image analysis when named controls alone cannot answer. Image policy still applies."
        }));
    }
    targets.insert("kind".into(), json!({"type":"string","enum":kinds}));
    let mut action = json!({"type":"string","enum":actions});
    if !mode.is_fast() {
        action["description"] = json!("Choose one operation for the explicit target kind. Browser scrolling uses CSS pixels; window scrolling uses wheel steps. Browser refs and window UIA element IDs belong only to their own fresh observation.");
    }
    properties.insert("action".into(), action);
    properties.insert("target".into(), json!({"type":"object","properties":targets,"required":["kind"],"additionalProperties":false}));
    Some(ToolDefinition {
        name: TOOL_NAME.into(),
        description,
        parameters: json!({"type":"object","properties":properties,"required":["action","target"],"oneOf":variants,"additionalProperties":false}),
    })
}

pub(crate) fn collapse_definitions(
    definitions: Vec<ToolDefinition>,
    mode: crate::app_settings::ComputerUseMode,
) -> Vec<ToolDefinition> {
    let (backends, mut other): (Vec<_>, Vec<_>) = definitions
        .into_iter()
        .partition(|definition| is_backend(&definition.name));
    if let Some(definition) = definition(&backends, mode) {
        other.push(definition);
    }
    other
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_observation_routes_only_explicit_full_screen_reads() {
        let request = json!({"action":"observe", "target":{"kind":"desktop"}});
        if super::super::computer_use_tool::check_desktop_observation_available().is_ok() {
            let routed = route_call(TOOL_NAME, &request).unwrap().unwrap();
            assert_eq!(routed.tool_name, "computer_observe");
            assert_eq!(routed.arguments, json!({"action":"capture_desktop"}));
            let screenshot = json!({"action":"screenshot","target":{"kind":"desktop"}});
            assert_eq!(route_call(TOOL_NAME, &screenshot).unwrap().unwrap(), routed);
            assert_eq!(
                route_receipt_str(TOOL_NAME, Some(&request.to_string())).unwrap(),
                routed
            );
            let audit = crate::tool_argument_projection::audit_safe_arguments(TOOL_NAME, &request);
            assert_eq!(audit, request);
            let prompt = super::super::computer_use_tool::ComputerObserveTool
                .confirmation_message_in_context(&routed.arguments, None)
                .unwrap()
                .unwrap();
            assert!(prompt.contains("configured model provider"));
            assert!(super::super::computer_use_tool::ComputerObserveTool
                .confirmation_message_in_context(
                    &json!({"action":"capture_desktop", "approval_scope":"window_session"}),
                    None
                )
                .is_err());
        } else {
            assert!(route_call(TOOL_NAME, &request).is_err());
        }
        for invalid in [
            json!({"action":"click", "target":{"kind":"desktop"}}),
            json!({"action":"observe", "target":{"kind":"desktop","window_id":3}}),
            json!({"action":"observe", "target":{"kind":"desktop"}, "observation_id":"window-token"}),
            json!({"action":"observe", "target":{"kind":"desktop"}, "approval_scope":"window_session"}),
            json!({"action":"capture_desktop", "target":{"kind":"window"}}),
        ] {
            assert!(route_call(TOOL_NAME, &invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn first_window_observe_preserves_capture_permissions_and_receipt_identity() {
        let call = json!({"action":"observe", "target":{"kind":"window","window_id":42}, "approval_scope":"window_session"});
        let prepared = route_call(TOOL_NAME, &call).unwrap().unwrap();
        assert_eq!(prepared.tool_name, "computer_observe");
        assert_eq!(prepared.arguments["action"], "capture_window");
        assert_eq!(prepared.arguments["window_id"], 42);
        assert_eq!(prepared.arguments["approval_scope"], "window_session");
        let with_token = json!({"action":"observe", "target":{"kind":"window","window_id":42}, "observation_id":"fresh-inventory"});
        assert_eq!(
            route_call(TOOL_NAME, &with_token)
                .unwrap()
                .unwrap()
                .arguments["action"],
            "capture_window"
        );
        let receipt = route_receipt_str(TOOL_NAME, Some(&call.to_string())).unwrap();
        assert_eq!(
            receipt.arguments["action"], "capture_window",
            "redacted historical captures must retain their receipt identity"
        );
    }
    use crate::db::Database;
    use crate::error::CoreError;
    use crate::tools::{Tool, ToolCategory, ToolExecutionContext, ToolRegistry, ToolResult};
    use async_trait::async_trait;
    use std::sync::{Arc, Mutex};

    type RecordedCalls = Arc<Mutex<Vec<(String, Value)>>>;

    struct RecordingBackend {
        name: &'static str,
        calls: RecordedCalls,
    }

    #[async_trait]
    impl crate::tools::phone_control_tool::PhoneControlHost for RecordingBackend {
        fn local_only(&self) -> bool {
            self.name == "local"
        }

        async fn control(
            &self,
            _: &str,
            args: Value,
            _: tokio_util::sync::CancellationToken,
        ) -> Result<Value, CoreError> {
            self.calls
                .lock()
                .unwrap()
                .push((self.name.into(), args.clone()));
            Ok(match args["action"].as_str() {
                Some("list_devices") => {
                    json!({"devices":[{"id":"paired-android","connected":true,"controlEnabled":true}]})
                }
                Some("screenshot") => {
                    json!({"packageName":"org.example.editor","observationId":"frame","image":{"base64":"cGl4ZWxz"},"nodes":[{"text":"fixture content"}]})
                }
                Some("tap") => {
                    json!({"code":"stale_observation","actionPerformed":false,"packageName":"org.example.other","image":{"base64":"cGl4ZWxz"},"nodes":[{"text":"fixture content"}]})
                }
                _ if args["deviceId"] == "other-device" => {
                    json!({"deviceId":"paired-android","nodes":[{"text":"fixture content"}]})
                }
                _ => {
                    json!({"packageName":"org.example.editor","observationId":"fresh","nodes":[{"nodeId":2,"text":"fixture content"}]})
                }
            })
        }
    }

    #[async_trait]
    impl Tool for RecordingBackend {
        fn name(&self) -> &str {
            self.name
        }
        fn description(&self) -> &str {
            "Control adapter fixture"
        }
        fn parameters_schema(&self) -> Value {
            match self.name {
                "computer_observe" => {
                    crate::tools::computer_use_tool::ComputerObserveTool.parameters_schema()
                }
                "computer_control" => {
                    crate::tools::computer_use_tool::ComputerControlTool.parameters_schema()
                }
                _ => crate::tools::browser_session_tool::browser_session_parameters_schema(),
            }
        }
        fn categories(&self) -> &'static [ToolCategory] {
            if self.name == "browser_session" {
                &[ToolCategory::BrowserInteract]
            } else {
                &[ToolCategory::DesktopInteract]
            }
        }
        fn requires_confirmation(&self, args: &Value) -> bool {
            self.name == "computer_control"
                || (self.name == "browser_session"
                    && !matches!(
                        args.get("action").and_then(Value::as_str),
                        Some("list_sessions" | "list_tabs" | "observe")
                    ))
        }
        async fn execute(
            &self,
            context: ToolExecutionContext<'_>,
        ) -> Result<ToolResult, CoreError> {
            let args: Value = serde_json::from_str(context.arguments)?;
            if args["action"] == "wait_for" {
                return Err(CoreError::InvalidInput(
                    "fixture condition requires correction".into(),
                ));
            }
            self.calls
                .lock()
                .unwrap()
                .push((self.name.into(), args.clone()));
            Ok(ToolResult {
                call_id: context.call_id.into(),
                content: args.to_string(),
                is_error: false,
                artifacts: None,
            })
        }
    }

    fn registry() -> (ToolRegistry, RecordedCalls) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut registry = ToolRegistry::new();
        for name in BACKEND_NAMES {
            let backend = RecordingBackend {
                name,
                calls: Arc::clone(&calls),
            };
            if *name == "phone_control" {
                registry.register(Box::new(
                    crate::tools::phone_control_tool::PhoneControlTool(Arc::new(backend)),
                ));
            } else {
                registry.register(Box::new(backend));
            }
        }
        (registry, calls)
    }

    #[test]
    fn repair_receipts_show_only_available_discovery_calls_and_keep_the_full_contract() {
        let (all, calls) = registry();
        for (adapter, action, kind) in [
            ("computer_observe", "list_windows", "window"),
            ("browser_session", "list_sessions", "browser"),
            ("phone_control", "list_devices", "phone"),
        ] {
            let registry = all.filtered(&[adapter.into()]);
            let result = registry
                .argument_error_for_scheduling(TOOL_NAME, "repair", "{}")
                .unwrap();
            let expected = result.artifacts.unwrap();
            assert_eq!(expected["code"], "missing_required_arguments");
            assert_eq!(expected["sideEffect"], "not_started");
            assert_eq!(expected["observationConsumed"], false);
            assert_eq!(
                expected["expectedFormat"]["arguments"],
                registry.definition(TOOL_NAME).unwrap().parameters
            );
            let example = json!({"action":action,"target":{"kind":kind}}).to_string();
            assert!(result.content.contains(&example), "{}", result.content);
            assert!(registry
                .argument_error_for_scheduling(TOOL_NAME, "valid", &example)
                .is_none());
            assert!(result.content.len() < 2000);
            for other in ["list_windows", "list_sessions", "list_devices"] {
                if other != action {
                    assert!(!result.content.contains(other));
                }
            }
        }
        assert!(calls.lock().unwrap().is_empty());
    }

    #[test]
    fn repair_rejects_unfiltered_window_titles_before_approval() {
        let (registry, calls) = registry();
        let mut args =
            json!({"action":"list_windows","target":{"kind":"window"},"include_titles":true});
        let rejected = registry
            .argument_error_for_scheduling(TOOL_NAME, "titles", &args.to_string())
            .unwrap();
        assert_eq!(
            rejected.artifacts.as_ref().unwrap()["code"],
            "invalid_window_title_scope"
        );
        assert_eq!(
            rejected.artifacts.as_ref().unwrap()["sideEffect"],
            "not_started"
        );
        assert!(rejected.content.contains("include_titles"));
        args["app_name"] = json!("Example");
        assert!(registry
            .argument_error_for_scheduling(TOOL_NAME, "filtered", &args.to_string())
            .is_none());
        args["approval_scope"] = json!("window_session");
        assert!(registry
            .argument_error_for_scheduling(TOOL_NAME, "session", &args.to_string())
            .is_some());
        assert!(calls.lock().unwrap().is_empty());
    }

    #[test]
    fn browser_wait_rejects_short_refs_without_changing_native_refs_or_text() {
        for key in ["ref", "target_ref", "targetRef"] {
            let mut wait = json!({"action":"wait_for","target":{"kind":"browser","session_id":"s","tab_id":"t"},
                "condition":{"type":"element_absent"}});
            wait["condition"][key] = json!("@nexa:B12345678-2");
            assert_eq!(route_call(TOOL_NAME, &wait).unwrap_err(), UNBOUND_CONTROL);
            assert!(route_receipt_str(TOOL_NAME, Some(&wait.to_string())).is_none());

            wait["condition"][key] = json!("e_2");
            let native = route_call(TOOL_NAME, &wait).unwrap().unwrap();
            let native_key = if key == "ref" { "ref" } else { "targetRef" };
            assert_eq!(native.arguments["condition"][native_key], "e_2");
            assert!(native.arguments.get("observationId").is_none());
        }
        let text = json!({"action":"wait_for","target":{"kind":"browser"},
            "condition":{"type":"text_present","text":"@nexa: literal"}});
        let native = route_call(TOOL_NAME, &text).unwrap().unwrap();
        assert_eq!(native.arguments["condition"]["text"], "@nexa: literal");
    }

    #[test]
    fn an_unresolved_short_control_cannot_fall_back_to_other_arguments() {
        let (registry, calls) = registry();
        for field in ["target_ref", "targetRef", "end_ref"] {
            let mut args = json!({"action":"click","target":{"kind":"browser","tab_id":"t","session_id":"s"},"observation_id":"fresh"});
            args[field] = json!("@nexa:B00000000-1");
            assert!(route_call(TOOL_NAME, &args).is_err());
            assert!(route_receipt_str(TOOL_NAME, Some(&args.to_string())).is_none());
        }
        for args in [
            json!({"action":"click","control":"old"}),
            json!({"action":"click","control":"old","target":{"kind":"browser","tab_id":"t","session_id":"s"},"observation_id":"fresh","target_ref":"e1"}),
        ] {
            let raw = args.to_string();
            let result = registry
                .argument_error_for_scheduling(TOOL_NAME, "stale", &raw)
                .unwrap();
            assert_eq!(
                result.artifacts.as_ref().unwrap()["code"],
                "unbound_control"
            );
            assert_eq!(
                result.artifacts.as_ref().unwrap()["sideEffect"],
                "not_started"
            );
            assert!(route_call(TOOL_NAME, &args).is_err());
            assert!(route_receipt_str(TOOL_NAME, Some(&raw)).is_none());
        }
        assert!(calls.lock().unwrap().is_empty());
    }

    #[test]
    fn repair_press_fields_follow_the_selected_surface() {
        let (registry, calls) = registry();
        for (args, expected) in [
            (
                json!({"action":"press","target":{"kind":"window","window_id":42},"observation_id":"fixture","key":"escape"}),
                "key_sequence",
            ),
            (
                json!({"action":"press","target":{"kind":"browser","session_id":"s","tab_id":"t"},"observation_id":"fixture","key_sequence":"escape"}),
                "use key",
            ),
        ] {
            let result = registry
                .argument_error_for_scheduling(TOOL_NAME, "press", &args.to_string())
                .unwrap();
            assert_eq!(
                result.artifacts.as_ref().unwrap()["code"],
                "unknown_tool_arguments"
            );
            assert!(result.content.contains(expected), "{}", result.content);
            assert!(result.content.contains("observation_id beside action"));
            assert!(
                !result.content.contains("approval_scope"),
                "{}",
                result.content
            );
            assert!(
                !result.content.contains("computer_control:")
                    && !result.content.contains("browser_session:")
            );
        }
        assert!(calls.lock().unwrap().is_empty());
    }

    #[test]
    fn fast_control_compacts_local_tool_help_and_preserves_validation() {
        // Shared adapter properties with identical constraints may coalesce
        // when their descriptions become identical.
        fn strip_hints(value: &mut Value) {
            match value {
                Value::Array(items) => items.iter_mut().for_each(strip_hints),
                Value::Object(fields) => {
                    fields.remove("description");
                    fields.values_mut().for_each(strip_hints);
                    if fields.len() == 1 {
                        if let Some(Value::Array(choices)) = fields.get_mut("anyOf") {
                            choices.dedup();
                            if choices.len() == 1 {
                                *value = choices.pop().unwrap();
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let (registry, _) = registry();
        let mut ordinary = registry.definition(TOOL_NAME).unwrap();
        let fast = registry.with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
        let mut compact = fast.definition(TOOL_NAME).unwrap();
        let reversed = BACKEND_NAMES
            .iter()
            .rev()
            .map(|name| fast.get(name).unwrap().definition())
            .collect::<Vec<_>>();
        let reordered = definition(&reversed, fast.computer_use_mode()).unwrap();
        assert_eq!(compact.parameters, reordered.parameters);
        assert_eq!(compact.description, reordered.description);
        let summary = compact.description.lines().next().unwrap();
        assert!(summary.len() <= 180);
        for starter in ["list_sessions", "list_windows", "list_devices"] {
            assert!(summary.contains(starter));
        }
        let local_bytes = |tool: &ToolDefinition| {
            crate::llm::tool_schema::object_parameters(&tool.parameters)
                .to_string()
                .len()
                + tool.description.len()
        };
        assert!(local_bytes(&compact) * 5 < local_bytes(&ordinary) * 4);
        strip_hints(&mut ordinary.parameters);
        strip_hints(&mut compact.parameters);
        // A paired Fast host must still use visible icons or Recents.
        fn without_package_launch(schema: &mut Value) -> usize {
            match schema {
                Value::Array(xs) => {
                    let old = xs.len();
                    xs.retain(|x| x != "open_app");
                    old - xs.len() + xs.iter_mut().map(without_package_launch).sum::<usize>()
                }
                Value::Object(fields) => fields.values_mut().map(without_package_launch).sum(),
                _ => 0,
            }
        }
        assert_eq!(without_package_launch(&mut compact.parameters), 0);
        assert!(without_package_launch(&mut ordinary.parameters) > 0);
        assert_eq!(compact.parameters, ordinary.parameters);

        // Exercise the same package boundary as the standalone Android host.
        let db = Database::open_memory().unwrap();
        let mut local =
            ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
        local.register(Box::new(
            crate::tools::phone_control_tool::PhoneControlTool(Arc::new(RecordingBackend {
                name: "local",
                calls: Default::default(),
            })),
        ));
        for enabled in [true, false] {
            db.set_package_host_package_enabled("desktop-automation", enabled)
                .unwrap();
            let assembled = crate::package_host::PackageRuntimeAssembler::database_builtin(&db)
                .unwrap()
                .assemble_tool_registry(local.clone())
                .unwrap();
            assert_eq!(assembled.tools.contains("phone_control"), enabled);
            let definition = assembled.tools.definition(TOOL_NAME);
            assert_eq!(definition.is_some(), enabled);
            if let Some(mut def) = definition {
                assert!(without_package_launch(&mut def.parameters) > 0);
            }
        }
    }

    #[test]
    fn one_model_definition_retains_exact_backend_authority_and_conditional_schema() {
        let (registry, _) = registry();
        assert_eq!(registry.model_tool_names(), [TOOL_NAME]);
        assert_eq!(
            registry
                .definitions()
                .iter()
                .map(|definition| definition.name.as_str())
                .collect::<Vec<_>>(),
            [TOOL_NAME]
        );
        assert_eq!(registry.tool_names().len(), BACKEND_NAMES.len());
        assert!(registry.contains(TOOL_NAME));
        assert!(
            registry.get(TOOL_NAME).is_none(),
            "there is no duplicate execution handler"
        );
        let definition = registry.definition(TOOL_NAME).unwrap();
        assert_eq!(
            definition.parameters["properties"]["target"]["properties"]["kind"]["enum"],
            if cfg!(all(windows, feature = "desktop-control")) {
                json!(["browser", "desktop", "phone", "window"])
            } else {
                json!(["browser", "phone", "window"])
            }
        );
        assert!(definition.parameters["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .any(|variant| {
                variant["properties"]["target"]["properties"]["kind"]["const"] == "window"
                    && variant["required"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("observation_id"))
            }));
        let serialized = definition.parameters.to_string();
        assert!(
            !BACKEND_NAMES.iter().any(|name| serialized.contains(name)),
            "public guidance must not revive old tool names"
        );
        let tokens = crate::conversation::memory::estimate_tokens_for_model(
            "gpt-4o",
            &serde_json::to_string(&definition).unwrap(),
        );
        assert!(
            tokens < 12_000,
            "one control schema must remain within the existing stable tool target: {tokens}"
        );
        println!(
            "unified_control_schema_bytes={} estimated_tokens={tokens}",
            serialized.len()
        );
    }

    #[test]
    fn phone_point_pairs_are_validated_before_approval_and_dispatch() {
        let registry = registry().0.filtered(&["phone_control".into()]);
        let target = json!({"kind":"phone","device_id":"local","package_name":"app.test"});
        let base = json!({"action":"tap","target":target,"observation_id":"current","x":5,"y":10});
        for args in [
            json!({"action":"tap","target":target,"observation_id":"current","tapPoint":[5,10]}),
            json!({"action":"click","target":target,"observation_id":"current","point":{"x":5,"y":10}}),
            json!({"action":"click","target":target,"observation_id":"current","x":5,"y":10}),
        ] {
            let routed = route_call(TOOL_NAME, &args).unwrap().unwrap();
            assert_eq!(routed, route_call(TOOL_NAME, &base).unwrap().unwrap());
            let prepared = registry
                .prepare_execution(TOOL_NAME, "tap", &args.to_string())
                .unwrap();
            assert_eq!(prepared.arguments, routed.arguments);
            assert!(registry.requires_confirmation(TOOL_NAME, &args));
        }
        for extra in [
            json!({"tapPoint":[5,10]}),
            json!({"node_id":1}),
            json!({"point":[5]}),
            json!({"observation_id":""}),
            json!({"target":{"kind":"phone","device_id":"local"}}),
            json!({"tap_count":3}),
        ] {
            let mut invalid = base.clone();
            invalid
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            assert!(registry
                .prepare_execution(TOOL_NAME, "bad", &invalid.to_string())
                .is_err());
        }
        // Audit-safe history resolves the target even though it dropped the
        // actual contact. That projection still cannot dispatch a tap.
        let audit = crate::tool_argument_projection::audit_safe_arguments(TOOL_NAME, &base);
        let receipt = route_receipt_str(TOOL_NAME, Some(&audit.to_string())).unwrap();
        assert_eq!(receipt.arguments["packageName"], "app.test");
        assert!(receipt.arguments.get("x").is_none());
        assert!(
            super::super::phone_control_tool::validate_phone_gesture(&receipt.arguments).is_err()
        );
    }

    #[tokio::test]
    async fn phone_target_uses_registered_host_scope_approvals_and_action_receipts() {
        let (all, calls) = registry();
        let registry = all.filtered(&["phone_control".into()]);
        let schema = registry.definition(TOOL_NAME).unwrap().parameters;
        assert_eq!(
            schema["properties"]["target"]["properties"]["kind"]["enum"],
            json!(["phone"])
        );
        let db = Database::open_memory().unwrap();
        let activities = crate::activity::ActivityRuntime::with_database(db.clone()).unwrap();
        let run = |id: &'static str, args: Value| {
            let registry = &registry;
            let db = &db;
            let activities = &activities;
            async move {
                registry
                    .execute(
                        TOOL_NAME,
                        ToolExecutionContext::new(id, &args.to_string(), db, &[])
                            .with_activity_runtime(activities),
                    )
                    .await
                    .unwrap()
            }
        };
        let list = run(
            "devices",
            json!({"action":"list_devices","target":{"kind":"phone"}}),
        )
        .await;
        assert_eq!(
            list.artifacts.unwrap()["result"]["devices"][0]["id"],
            "paired-android"
        );
        let target = json!({"kind":"phone","device_id":"paired-android","package_name":"org.example.editor"});
        let read = json!({"action":"observe","target":target});
        assert!(!registry.requires_confirmation(TOOL_NAME, &read));
        let observed = run("read", read).await;
        let observed = &observed.artifacts.unwrap()["result"];
        assert_eq!(observed["deviceId"], "paired-android");
        assert_eq!(observed["nodes"][0]["nodeId"], 2);
        let screenshot = json!({"action":"screenshot","target":{
            "kind":"phone","device_id":"paired-android","package_name":"org.example.other"}});
        assert!(registry.requires_confirmation(TOOL_NAME, &screenshot));
        let wrong = run("other-app", screenshot).await;
        assert!(wrong.is_error && !wrong.content.contains("fixture content"));
        assert!(wrong.output_channels().attachments.is_empty());
        assert_eq!(wrong.artifacts.unwrap()["code"], "phone_package_changed");
        let wrong = run(
            "other-device",
            json!({"action":"observe","target":{
            "kind":"phone","device_id":"other-device"}}),
        )
        .await;
        assert!(wrong.is_error && !wrong.content.contains("fixture content"));
        assert_eq!(wrong.artifacts.unwrap()["code"], "phone_target_mismatch");
        let action = json!({"action":"set_text","target":target,"observation_id":observed["observationId"],
            "node_id":2,"text":"private fixture input"});
        assert!(registry.requires_confirmation(TOOL_NAME, &action));
        let audit = crate::tool_argument_projection::audit_safe_arguments(TOOL_NAME, &action);
        assert_eq!(audit["target"], target);
        assert!(!audit.to_string().contains("private fixture input"));
        assert_eq!(
            route_receipt_str(TOOL_NAME, Some(&audit.to_string()))
                .unwrap()
                .tool_name,
            "phone_control"
        );
        let sent = run("write", action.clone()).await;
        assert!(sent.artifacts.unwrap()["result"]["actionReceiptId"].is_string());
        assert!(run("write", action).await.is_error);
        let stale = run(
            "stale",
            json!({"action":"tap","target":target,"observation_id":"fresh","x":12,"y":12}),
        )
        .await;
        assert!(stale.is_error && !stale.content.contains("fixture content"));
        assert!(stale.output_channels().attachments.is_empty());
        let stale = stale.artifacts.unwrap();
        assert_eq!(stale["code"], "phone_package_changed");
        assert_eq!(stale["sideEffect"], "not_started");
        assert_eq!(calls.lock().unwrap().len(), 6);
        for invalid in [
            json!({"action":"observe","target":{"kind":"phone"}}),
            json!({"action":"click","node_id":2,"target":target}),
            json!({"action":"click","node_id":2,"observation_id":" ","target":target}),
            json!({"action":"observe","target":target,"device_id":"other"}),
            json!({"action":"observe","target":{"kind":"browser","device_id":"paired-android"}}),
        ] {
            assert!(run("invalid", invalid).await.is_error);
        }
        assert_eq!(calls.lock().unwrap().len(), 6);
    }

    #[tokio::test]
    async fn readonly_scope_and_plan_mode_cannot_reenable_mutation_through_unified_name() {
        let (registry, calls) = registry();
        let readonly = registry.filtered(&["computer_observe".into()]);
        let advertised = readonly.definition(TOOL_NAME).unwrap();
        let actions = advertised.parameters["properties"]["action"]["enum"]
            .as_array()
            .unwrap();
        assert!(actions.contains(&json!("observe")) && !actions.contains(&json!("click")));
        assert_eq!(
            advertised.parameters["properties"]["target"]["properties"]["kind"]["enum"],
            if cfg!(all(windows, feature = "desktop-control")) {
                json!(["desktop", "window"])
            } else {
                json!(["window"])
            }
        );
        let explicit = readonly.filtered(&[TOOL_NAME.into()]);
        assert_eq!(explicit.tool_names(), ["computer_observe"]);
        assert!(!explicit.contains("computer_control"));
        let planned = registry.plan_mode_filtered();
        assert!(planned.contains("computer_observe"));
        assert!(!planned.contains("computer_control") && !planned.contains("browser_session"));
        let db = Database::open_memory().unwrap();
        let args = json!({"action":"click","target":{"kind":"window","window_id":42},"observation_id":"fresh","x":1,"y":2}).to_string();
        let rejected = explicit
            .execute(
                TOOL_NAME,
                ToolExecutionContext::new("blocked", &args, &db, &[]),
            )
            .await
            .unwrap();
        assert!(rejected.is_error);
        assert_eq!(rejected.artifacts.unwrap()["sideEffect"], "not_started");
        assert!(calls.lock().unwrap().is_empty());
        assert!(!registry
            .without_names(&[TOOL_NAME])
            .contains("computer_observe"));
    }

    #[tokio::test]
    async fn canonical_execution_preserves_observation_target_call_identity_and_legacy_aliases() {
        let (registry, calls) = registry();
        let db = Database::open_memory().unwrap();
        for (public, backend) in [
            ("observe", "capture_window"),
            ("click", "click"),
            ("type", "type_text"),
            ("press", "key"),
            ("move", "move_mouse"),
            ("scroll", "scroll"),
        ] {
            let args = json!({"action":public,"target":{"kind":"window","window_id":42},"observation_id":"fresh"}).to_string();
            let result = registry
                .execute(
                    TOOL_NAME,
                    ToolExecutionContext::new(public, &args, &db, &[]),
                )
                .await
                .unwrap();
            assert!(!result.is_error, "{public}: {}", result.content);
            assert_eq!(result.call_id, public);
            let actual: Value = serde_json::from_str(&result.content).unwrap();
            assert_eq!(actual["action"], backend);
            assert_eq!(actual["window_id"], 42);
            assert_eq!(actual["observation_id"], "fresh");
            assert!(actual.get("target").is_none());
        }
        let browser = json!({"action":"click","target":{"kind":"browser","session_id":"session","tab_id":"tab"},"observation_id":"page-fresh","target_ref":"e_2"}).to_string();
        let result = registry
            .execute(
                TOOL_NAME,
                ToolExecutionContext::new("browser", &browser, &db, &[]),
            )
            .await
            .unwrap();
        assert!(!result.is_error, "{}", result.content);
        let actual: Value = serde_json::from_str(&result.content).unwrap();
        assert_eq!(actual["sessionId"], "session");
        assert_eq!(actual["tabId"], "tab");
        assert_eq!(actual["observationId"], "page-fresh");
        assert_eq!(actual["targetRef"], "e_2");
        let legacy = r#"{"action":"list_windows"}"#;
        let old = registry
            .execute(
                "computer_observe",
                ToolExecutionContext::new("legacy", legacy, &db, &[]),
            )
            .await
            .unwrap();
        assert!(!old.is_error);
        assert_eq!(calls.lock().unwrap().len(), 8);
    }

    #[tokio::test]
    async fn mixed_targets_never_dispatch_or_fall_back_to_another_backend() {
        let (registry, calls) = registry();
        let db = Database::open_memory().unwrap();
        for args in [
            json!({"action":"observe","target":{"kind":"browser","session_id":"session","window_id":42}}),
            json!({"action":"observe","target":{"kind":"window","window_id":42,"tab_id":"tab"}}),
            json!({"action":"observe","target":{"kind":"window","window_id":42},"session_id":"session"}),
            json!({"action":"navigate","target":{"kind":"window","window_id":42},"url":"https://example.test"}),
            json!({"action":"close_tab","target":{"kind":"browser","session_id":"session"}}),
        ] {
            let rejected = registry
                .execute(
                    TOOL_NAME,
                    ToolExecutionContext::new("mixed", &args.to_string(), &db, &[]),
                )
                .await
                .unwrap();
            assert!(rejected.is_error, "{args}");
            let artifacts = rejected.artifacts.unwrap();
            assert_eq!(artifacts["sideEffect"], "not_started");
            assert_eq!(artifacts["observationConsumed"], false);
        }
        assert!(calls.lock().unwrap().is_empty());
        let error = route_call(
            TOOL_NAME,
            &json!({"action":"PRIVATE_ACTION_VALUE","target":{"kind":"window"}}),
        )
        .unwrap_err();
        assert!(!error.contains("PRIVATE_ACTION_VALUE"));
    }

    #[tokio::test]
    async fn public_error_repair_uses_the_public_target_shape_while_legacy_stays_compatible() {
        let (registry, _) = registry();
        let db = Database::open_memory().unwrap();
        for args in [
            json!({"action":"wait_for","target":{"kind":"browser","session_id":"session"},"condition":{"type":"page_loaded"}}),
            json!({"action":"click","target":{"kind":"window","window_id":42},"observation_id":"fresh","unexpected":true}),
        ] {
            let error = registry
                .execute(
                    TOOL_NAME,
                    ToolExecutionContext::new("repair", &args.to_string(), &db, &[]),
                )
                .await
                .unwrap();
            assert!(error.is_error);
            let expected = &error.artifacts.as_ref().unwrap()["expectedFormat"];
            assert_eq!(expected["tool"], TOOL_NAME);
            assert!(expected["arguments"]["properties"].get("target").is_some());
            assert!(expected["arguments"]["properties"]
                .get("window_id")
                .is_none());
        }
        let legacy = registry.execute("browser_session",ToolExecutionContext::new("legacy",r#"{"action":"wait_for","sessionId":"session","condition":{"type":"page_loaded"}}"#,&db,&[])).await.unwrap();
        assert!(legacy.is_error);
        assert_eq!(
            legacy.artifacts.unwrap()["expectedFormat"]["tool"],
            "browser_session"
        );
    }

    #[test]
    fn receipt_projection_does_not_rewrite_original_or_legacy_calls() {
        let original = ToolCallRequest { id:"same-id".into(), name:TOOL_NAME.into(), arguments:json!({"action":"observe","target":{"kind":"window","windowId":"42"},"observationId":"fresh"}).to_string(), thought_signature:Some("provider-proof".into()) };
        let resolved = effective_request(&original);
        assert_eq!(resolved.name, "computer_observe");
        assert_eq!(resolved.id, original.id);
        assert_eq!(resolved.thought_signature, original.thought_signature);
        assert_eq!(original.name, TOOL_NAME);
        assert_eq!(
            serde_json::from_str::<Value>(&resolved.arguments).unwrap()["window_id"],
            42
        );
        let legacy = ToolCallRequest {
            name: "computer_observe".into(),
            ..original.clone()
        };
        assert!(matches!(effective_request(&legacy), Cow::Borrowed(_)));
        assert!(route_call_str(TOOL_NAME, Some("not JSON")).is_none());
    }

    #[test]
    fn durable_receipts_resolve_redacted_inputs_without_relaxing_live_calls() {
        for (args, backend, action) in [
            (
                json!({"action":"type","target":{"kind":"window","window_id":42},"observation_id":"native-before","text":"private text"}),
                "computer_control",
                "type_text",
            ),
            (
                json!({"action":"observe","target":{"kind":"window","window_id":42},"observation_id":"native-before"}),
                "computer_observe",
                "capture_window",
            ),
            (
                json!({"action":"type","target":{"kind":"browser","session_id":"session","tab_id":"tab"},"observation_id":"browser-before","text":"private text"}),
                "browser_session",
                "type",
            ),
        ] {
            let audit = crate::tool_argument_projection::audit_safe_arguments(TOOL_NAME, &args);
            assert!(!audit.to_string().contains("private text"));
            let route = route_receipt_str(TOOL_NAME, Some(&audit.to_string())).unwrap();
            assert_eq!(route.tool_name, backend);
            assert_eq!(route.arguments["action"], action);
            assert!(route.arguments.get("text").is_none());
            assert!(route.arguments.get("observation_id").is_none());
            if backend == "browser_session" {
                assert_eq!(route.arguments["sessionId"], "session");
                assert_eq!(route.arguments["tabId"], "tab");
                assert_eq!(route.arguments["observationId"], "browser-before");
            } else {
                if backend == "computer_observe" {
                    assert!(route_call(TOOL_NAME, &audit).is_err());
                }
                assert!(route.arguments.get("observationId").is_none());
                assert_eq!(route.arguments["window_id"], 42);
            }
            let live = route_call(TOOL_NAME, &args).unwrap().unwrap();
            let token_key = if backend == "browser_session" {
                "observationId"
            } else {
                "observation_id"
            };
            assert!(live.arguments[token_key].is_string());
        }
        for args in [
            json!({"action":"type","target":{"kind":"window","window_id":42},"window_id":99}),
            json!({"action":"type","target":{"kind":"window","window_id":42,"tab_id":"tab"}}),
            json!({"action":"type","target":{"kind":"window","window_id":42,"windowId":99}}),
            json!({"action":"close_tab","target":{"kind":"browser","session_id":"session"}}),
        ] {
            assert!(route_receipt_str(TOOL_NAME, Some(&args.to_string())).is_none());
        }
    }
}
