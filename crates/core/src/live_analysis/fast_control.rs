//! Fast control has a transient on-screen answer, no archived conversation,
//! delegation, or autonomous retry. All providers share the same admission rules.
use super::{protocol::NativeEvent, LiveOptions, LiveToolBridge, NativeLiveProtocol};
use crate::llm::ToolDefinition;
mod opening;
mod reply;
pub use opening::SpokenOpening;
pub(super) use opening::OPENING;
pub use reply::pointer_caption;
use serde_json::{json, Value};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SpeechStatus {
    Understanding,
    NoAction,
    OpeningApp,
    CheckingDesktop,
    AppMissing,
    AppAmbiguous,
    AppFailed,
    TargetChanged,
    Unconfirmed,
    InvalidAction,
    NoTranscript,
}

pub fn definition() -> ToolDefinition {
    ToolDefinition {
        name: "computer_use".into(),
        description: "For a spoken command, call immediately. Copy the Frame number in the top left. Give x,y at the center of the target, independently normalized from 0 to 1000 over the whole image. Top left is 0,0. Bottom right is 1000,1000. Drag ends at to_x,to_y. Wheel steps -20 to 20, positive scroll_y is down. Use only relevant fields.".into(),
        parameters: json!({"type":"object","properties":{
            "action":{"type":"string","enum":["click","scroll","press","type","drag","highlight","move"]},
            "frame":{"type":"integer"}, "x":{"type":"integer"},"y":{"type":"integer"},
            "view":{"type":"string","enum":["active","desktop","detail","aim","pointer"],"description":"Only for look. desktop and active: full visible desktop. detail: clean 2x crop. aim: 2x crop with a blue proposed point. pointer: 2x around the actual mouse. No mouse input."},
            "intent":{"type":"string","enum":["draft","append","revise","submit","close"],"description":"Use submit for Send, Pay, Publish or form submission, close for a close button. Omit for ordinary navigation, search and local document saves. Never authorizes input."},
            "to_x":{"type":"integer"},"to_y":{"type":"integer"},
            "scroll_y":{"type":"integer","minimum":-20,"maximum":20,"description":"Wheel steps, not pixels. Positive scrolls down to later content, negative scrolls up. Aim inside the scrolling region."},
            "scroll_x":{"type":"integer","minimum":-20,"maximum":20,"description":"Wheel steps, not pixels. Positive scrolls right, negative scrolls left. Omit for vertical scrolling."},
            "text":{"type":"string"},"key_sequence":{"type":"string","description":"For action press only. One chord. alt+tab returns to the previous window. ctrl+tab switches tabs. Other examples: ctrl+w, ctrl+t, ctrl+l, media_play_pause, alt+left, escape."},
            "button":{"type":"string","enum":["left","right","middle"],"description":"For click only. Default left. Use right for a requested context menu."},
            "click_count":{"type":"integer","minimum":1,"maximum":3,"description":"Click once by default. Double-click means one click action with click_count=2 on one frame. Highlight only points and sends no click."}
        },"required":["action","frame"]})
    }
}

// Qwen Omni sometimes omits both independent coordinate fields even when
// marked required. A single ordered point is its more reliable wire format.
pub(super) fn wire_definition(protocol: NativeLiveProtocol) -> ToolDefinition {
    let mut tool = definition();
    if matches!(
        protocol,
        NativeLiveProtocol::OpenAiRealtime | NativeLiveProtocol::OpenRouterRealtime
    ) {
        tool.description="Use the latest supplied FRAME immediately. For a visible target send action, frame, x, y. For directions use highlight. For selection use click. Use integer x and y between 0 and 1000 normalized over the full image. Never send nulls. Only look for an unreadable or missing target.".into();
    }
    if protocol == NativeLiveProtocol::QwenRealtime {
        tool.description="For a spoken action, copy the number printed after FRAME at the top left. Put the target center in point as [x,y], each from 0 to 1000 across the full image. Top left [0,0], bottom right [1000,1000]. Drag ends at to_x,to_y. Scroll in wheel steps, positive is down. For press and type only, point is [0,0].".into();
        let fields = tool.parameters["properties"].as_object_mut().unwrap();
        fields.remove("x");
        fields.remove("y");
        fields.insert("point".into(),json!({"type":"array","items":{"type":"integer"},"description":"[x,y] normalized to 0-1000"}));
        tool.parameters["required"] = json!(["action", "frame", "point"]);
    }
    tool
}

/// Desktop opening requests always use visible, separately observed input.
/// Older hosts may still advertise a launch grant. It cannot add actions.
pub fn desktop_definition(
    mut tool: ToolDefinition,
    _openings: bool,
    typed: bool,
) -> ToolDefinition {
    let fields = &mut tool.parameters["properties"];
    if let Some(intent) = fields.get_mut("intent") {
        intent["enum"] = json!(["draft", "append", "revise", "submit", "close", "local_save"]);
        intent["description"]=json!("Use local_save for an explicitly local document save or local sync (including a distinct local recovery control), submit for external sends, forms, pay or publish, close for Close. Omit on other navigation. Verify the target and act only as requested.");
    }
    fields["view"]["enum"] = json!(["active", "desktop", "detail", "aim", "pointer", "display"]);
    fields["display_index"] = json!({"type":"integer","minimum":0,"maximum":31,"description":"Only with look, view=display and the published frame. Copy displays[].index, never coordinates. Peeks at that monitor without moving the pointer."});
    fields["wait_ms"] = json!({"type":"integer","minimum":0,"maximum":1200,"description":"Optional bounded wait for UI settling before the next image. Only look, observe, move, click, drag or scroll. Never repeats the input."});
    fields["wait_for"] = json!({"type":"string","enum":["change","stable"],"description":"After a pointer action wait for changed pixels or for the target region to settle. Scroll automatically checks stability. Never replay."});
    fields["hover_ms"] = json!({"type":"integer","minimum":40,"maximum":600,"description":"Only for a plain left click, without text. Move to the point, hover for this time, inspect the same surface, then click once only if unchanged."});
    fields["modifiers"] = json!({"type":"array","items":{"type":"string","enum":["ctrl","shift","alt"]},"minItems":1,"maxItems":3,"uniqueItems":true,"description":"Only for click or drag. Held for this gesture only. Do not combine with text."});
    fields["highlight_style"] = json!({"type":"string","enum":["ring","box","arrow"],"description":"Only for highlight. Prefer arrow for pointing, ring for circling, box for outlining. Never moves the cursor."});
    fields["waypoints"] = json!({"type":"array","minItems":1,"maxItems":6,"items":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":0,"maximum":1000}},"description":"Ordered [x,y] points strictly inside the same drag receiver."});
    fields["hold_ms"] = json!({"type":"integer","minimum":40,"maximum":600,"description":"Only drag. Hold the left button before moving. Release is automatic."});
    let mut actions = vec!["look", "switch_app"];
    if fields.get("point").is_none() {
        actions.push("sequence");
        fields["commands"] = json!({"type":"array","minItems":2,"maxItems":3,"items":{"type":"object","properties":{
            "action":{"type":"string","enum":["click","type","press","move","hold","drag","release"]},
            "key":{"type":"string","enum":["left","ctrl","shift","alt"]},
            "x":{"type":"integer"},"y":{"type":"integer"},"to_x":{"type":"integer"},"to_y":{"type":"integer"},
            "text":{"type":"string"},"intent":{"type":"string"},"key_sequence":{"type":"string"},
            "wait_ms":{"type":"integer"},"duration_ms":{"type":"integer"}
        },"required":["action"]},"description":"One frame on sequence. Only click(x,y) + type(text) [+ press(enter) for requested search], move(x,y) + click at the same point, or hold(key) + drag + release(same key)."});
    }
    if fields.get("point").is_none() {
        fields["points"] = json!({"type":"array","minItems":1,"maxItems":2,"items":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":0,"maximum":1000}},"description":"Highlight only. Up to two additional [x,y] targets in this same visible window, besides x,y. Arrows are numbered. No input is sent. Omit guide_label."});
    }
    if typed {
        fields["guide_label"] = json!({"type":"string","minLength":1,"maxLength":40,"description":"Only for a single highlight and only if a public label is requested. Plain, non-private guidance. No screen text, links, codes, credentials or approval requests."});
        actions.extend(["observe", "list_windows"]);
        fields["window_id"] = json!({"type":"integer","description":"Legacy inventory hint only. Observation always shows the composed desktop. Never use to capture a background window."});
        fields["inventory_id"] = json!({"type":"string","description":"Only on observe, the observation_id from list_windows. Never for input."});
    }
    fields["action"]["enum"]
        .as_array_mut()
        .unwrap()
        .extend(actions.into_iter().map(|a| json!(a)));
    fields["submit"] = json!({"type":"boolean","description":"Only with type or click plus text. Add one Enter for a requested web search or web address in a verified browser search or address bar. Never for Start search, messages or side effects."});
    if typed {
        fields["view"]["description"] = json!("Desktop and active always show the full visible desktop, including menus and taskbar. Detail, aim and pointer are temporary magnifiers.");
        tool.description.push_str(" switch_app takes only frame, only when canSwitchExisting is true for the user-named existing window. It cannot start applications. Never press Win to switch to an existing window.");
    } else {
        tool.description.push_str(" For an explicit request to open a named app, use switch_app with only frame first. Only the caller can name it. The host prefers a verified existing window. If no input was sent, use visible navigation. Never replay an uncertain launch.");
    }
    fields["key_sequence"]["description"] = json!("One chord on press. win opens Start, win+t focuses the taskbar, win+n opens notifications on Windows 11. Inspect the next FRAME. On visible Start, press win+s or click its search field. Use ctrl+l only in a verified browser. Other navigation: alt+tab, ctrl+tab, ctrl+t, ctrl+w, alt+left, escape.");
    fields["frame"]["description"] =
        json!("Required for keyboard or pointer input and detail look. Omit otherwise.");
    let center = if fields.get("point").is_some() {
        "point as [x,y]"
    } else {
        "x,y"
    };
    if !typed {
        // Require the actual image number on the live socket.
        fields["frame"]["description"] =
            json!("Always copy FRAME from the supplied image, including for look.");
        tool.parameters["required"] = json!(["action", "frame"]);
    } else {
        tool.parameters["required"] = json!(["action"]);
    }
    tool.description.push_str(" On multiple screens the numbered frame header has an input-free display overview in displays[] order. Red marks the pointer display. For a large view use look with view=display, frame and display_index. Use the new image for coordinates, never a thumbnail. Return with view=desktop.");
    tool.description.push_str(&format!(" For click you may include text to focus a field and type there. Use look only for missing detail or a changed view. Detail and aim require center {center}."));
    tool.description.push_str(" For a requested click use click. Reserve highlight for showing where. Use an existing window first. Use alt+tab for the previous app. If no switch was sent, inspect visible taskbar icons. Only for a new launch press win once, then inspect the fresh FRAME. Click a matching visible pinned icon or open Start search. Only on verified Search type the app name alone, without submit. Inspect the next FRAME and click the matching app result once. Navigate to explicit web addresses in a visible browser address bar.");
    if !typed {
        tool.description.push_str(" Keep more=true between steps.");
    }
    tool
}

pub(crate) fn absolute_look(args: &Value) -> bool {
    args["action"] == "look"
        && matches!(
            args["view"].as_str(),
            Some("active" | "desktop" | "pointer")
        )
}

/// Track what actually went into one Omni audio buffer. A sampled desktop
/// frame and an image already sent to the provider are different evidence.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SentView {
    #[default]
    Empty,
    One(u64),
    Ambiguous,
}

impl SentView {
    pub fn record(&mut self, number: Option<u64>) {
        *self = match (*self, number) {
            (Self::Empty, Some(n)) => Self::One(n),
            (Self::One(prev), Some(n)) if prev == n => Self::One(n),
            _ => Self::Ambiguous,
        };
    }

    pub fn bind(self, args: &mut Value) {
        if let Self::One(number) = self {
            // Never replace a claimed frame or revive an unnumbered image.
            // The native adapter still checks publication, time, input epoch,
            // coordinates, foreground and permission on the original frame.
            if args.get("frame").is_none()
                && !absolute_look(args)
                && (pointer_alias(args).is_some()
                    || matches!(
                        args["action"].as_str(),
                        Some(
                            "press"
                                | "key_sequence"
                                | "click"
                                | "scroll"
                                | "wheel"
                                | "move"
                                | "highlight"
                                | "drag"
                                | "look"
                                | "type"
                                | "switch_app"
                        )
                    ))
            {
                args["frame"] = json!(number);
            }
        }
    }
}

pub(super) fn canonical_args(protocol: NativeLiveProtocol, mut args: Value) -> Option<Value> {
    if args["action"] == crate::tools::verified_sequence::ACTION {
        return None; // Verified navigation is typed-only.
    }
    if matches!(
        args["action"].as_str(),
        Some("open_app" | "open_url" | "activate_installed")
    ) {
        return None;
    }
    normalize_pointer(&mut args).ok()?;
    if matches!(
        protocol,
        NativeLiveProtocol::OpenAiRealtime | NativeLiveProtocol::OpenRouterRealtime
    ) {
        let fields = args.as_object_mut()?;
        // A numeric ID in canonical decimal text is lossless. Never guess
        // an omitted frame, stretch coordinates or drop a second operand.
        for key in ["frame", "x", "y", "to_x", "to_y"] {
            if let Some(value) = fields.get_mut(key) {
                if let Some(s) = value.as_str() {
                    let n = s.parse::<u64>().ok()?;
                    if n.to_string() != s {
                        return None;
                    }
                    *value = json!(n);
                }
            }
        }
    }
    if args["action"] == "sequence" {
        if protocol == NativeLiveProtocol::QwenRealtime {
            return None;
        }
        super::fast_sequence::compile(&mut args).ok()?;
    }
    if protocol == NativeLiveProtocol::QwenRealtime {
        // Omni sometimes copies the field name into the action enum on a
        // follow-up. Change only that enum. The original key, optional point,
        // frame and every other field must still pass the normal validator.
        if args["action"] == "key_sequence" && args["key_sequence"].is_string() {
            args["action"] = json!("press");
        }
        if absolute_look(&args) && args["frame"].is_u64() {
            args.as_object_mut()?.remove("frame");
        }
        let display = args["action"] == "look" && args["view"] == "display";
        let no_point = absolute_look(&args)
            || display
            || matches!(
                args["action"].as_str(),
                Some("observe" | "press" | "type" | "switch_app")
            );
        let fields = args.as_object_mut()?;
        if no_point {
            fields.retain(|key, value| {
                !matches!(key.as_str(), "x" | "y" | "point") || !value.is_null()
            });
        }
        if fields.contains_key("x") || fields.contains_key("y") {
            return None;
        }
        let point = fields
            .remove("point")
            .or_else(|| no_point.then(|| json!([0, 0])))?;
        let [x, y] = point.as_array()?.as_slice() else {
            return None;
        };
        if x.as_u64()? > 1000 || y.as_u64()? > 1000 {
            return None;
        }
        if (display || fields.get("action").is_some_and(|v| v == "switch_app"))
            && (x.as_u64()? != 0 || y.as_u64()? != 0)
        {
            return None;
        }
        if !no_point {
            fields.insert("x".into(), x.clone());
            fields.insert("y".into(), y.clone());
        }
    }
    normalize_key(&mut args);
    valid_proposal(&args).then_some(args)
}

#[derive(Clone, Copy)]
enum PointerAlias {
    Click(&'static str, u8),
    Scroll(&'static str),
}

fn pointer_alias(args: &Value) -> Option<PointerAlias> {
    use PointerAlias::*;
    match args["action"]
        .as_str()?
        .to_ascii_lowercase()
        .replace('-', "_")
        .as_str()
    {
        "left_click" | "leftclick" | "single_click" | "singleclick" => Some(Click("left", 1)),
        "right_click" | "rightclick" => Some(Click("right", 1)),
        "middle_click" | "middleclick" => Some(Click("middle", 1)),
        "double_click" | "doubleclick" | "dblclick" | "left_double_click" => Some(Click("left", 2)),
        "scroll_up" | "scrollup" | "wheel_up" => Some(Scroll("up")),
        "scroll_down" | "scrolldown" | "wheel_down" => Some(Scroll("down")),
        "scroll_left" | "scrollleft" | "wheel_left" => Some(Scroll("left")),
        "scroll_right" | "scrollright" | "wheel_right" => Some(Scroll("right")),
        _ => None,
    }
}

/// Normalize before both admission and execution, never as a retry. A double
/// click remains one gesture on one numbered image. Wheel amounts are steps,
/// never pixels, raw Windows deltas, or guessed screen coordinates.
pub(crate) fn normalize_pointer(args: &mut Value) -> Result<(), &'static str> {
    const CONFLICT: &str = "Conflicting mouse operands. Use one click with button and click_count, or one scroll with signed wheel steps.";
    let alias = pointer_alias(args);
    let click = matches!(alias, Some(PointerAlias::Click(..))) || args["action"] == "click";
    let scroll = matches!(alias, Some(PointerAlias::Scroll(_)))
        || matches!(args["action"].as_str(), Some("scroll" | "wheel"));
    if !click && !scroll {
        return Ok(());
    }
    let fields = args.as_object_mut().ok_or(CONFLICT)?;
    let rename =
        |fields: &mut serde_json::Map<String, Value>, canonical: &str, aliases: &[&str]| {
            for field in aliases {
                if let Some(value) = fields.remove(*field) {
                    if fields.insert(canonical.to_owned(), value).is_some() {
                        return Err(CONFLICT);
                    }
                }
            }
            Ok(())
        };
    if click {
        rename(fields, "button", &["mouse_button", "mouseButton"])?;
        rename(fields, "click_count", &["clickCount", "clicks", "count"])?;
        let mut implied = match alias {
            Some(PointerAlias::Click(button, count)) => Some((button, count)),
            _ => None,
        };
        for (key, button, count) in [
            ("left_click", "left", 1),
            ("right_click", "right", 1),
            ("middle_click", "middle", 1),
            ("double_click", "left", 2),
        ] {
            if let Some(flag) = fields.remove(key) {
                if flag != true || implied.replace((button, count)).is_some() {
                    return Err(CONFLICT);
                }
            }
        }
        if let Some(button) = fields.get_mut("button") {
            *button = match button
                .as_str()
                .ok_or(CONFLICT)?
                .to_ascii_lowercase()
                .as_str()
            {
                "right" | "right_click" => json!("right"),
                "left" | "left_click" => json!("left"),
                "middle" | "middle_click" => json!("middle"),
                _ => return Err(CONFLICT),
            };
        }
        if let Some((button, count)) = implied {
            if fields.get("button").is_some_and(|v| v != button)
                || fields
                    .get("click_count")
                    .is_some_and(|v| v.as_u64() != Some(u64::from(count)))
                || fields.contains_key("text")
                || fields.get("submit").is_some_and(|s| s != false)
            {
                return Err(CONFLICT);
            }
            fields.insert("button".into(), json!(button));
            fields.insert("click_count".into(), json!(count));
            fields.insert("action".into(), json!("click"));
        }
    } else {
        rename(fields, "scroll_x", &["scrollX"])?;
        rename(fields, "scroll_y", &["scrollY"])?;
        rename(
            fields,
            "direction",
            &["scroll_direction", "scrollDirection"],
        )?;
        rename(
            fields,
            "steps",
            &["amount", "scroll_amount", "scrollAmount", "wheel_steps"],
        )?;
        let explicit = fields.remove("direction");
        let direction = match (alias, explicit.as_ref()) {
            (Some(PointerAlias::Scroll(d)), Some(v)) if v == d => Some(d),
            (Some(PointerAlias::Scroll(_)), Some(_)) => return Err(CONFLICT),
            (Some(PointerAlias::Scroll(d)), None) => Some(d),
            (_, Some(v)) => Some(v.as_str().ok_or(CONFLICT)?),
            (_, None) => None,
        };
        if let Some(direction) = direction {
            if fields.contains_key("scroll_x") || fields.contains_key("scroll_y") {
                return Err(CONFLICT);
            }
            let steps = match fields.remove("steps") {
                Some(v) => v
                    .as_i64()
                    .filter(|n| (1..=20).contains(n))
                    .ok_or(CONFLICT)?,
                None => 1,
            };
            let (axis, value) = match direction {
                "down" => ("scroll_y", steps),
                "up" => ("scroll_y", -steps),
                "right" => ("scroll_x", steps),
                "left" => ("scroll_x", -steps),
                _ => return Err(CONFLICT),
            };
            fields.insert(axis.into(), json!(value));
        } else if fields.contains_key("steps") {
            return Err(CONFLICT);
        }
        fields.insert("action".into(), json!("scroll"));
    }
    Ok(())
}

pub(crate) fn normalize_key(args: &mut Value) {
    if args["action"] == "press" {
        let Some(key) = args["key_sequence"].as_str() else {
            return;
        };
        args["key_sequence"] = Value::String(desktop_chord(key));
    }
}

fn desktop_chord(key: &str) -> String {
    key.to_ascii_lowercase()
        .split('+')
        .map(|part| match part.trim() {
            "windows" | "meta" | "cmd" | "command" => "win",
            other => other,
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// Windows system shortcuts can launch a pinned application or Run without
/// displaying the Start result first. Only the two visible menus are needed.
pub fn desktop_shortcut_allowed(key: &str) -> bool {
    let chord = desktop_chord(key);
    (!chord.split('+').any(|part| part == "win")
        || matches!(chord.as_str(), "win" | "win+s" | "win+t" | "win+n"))
        && crate::tools::computer_use_tool::validate_shortcut_chord(&chord, false).is_ok()
}

/// Provider-side mistakes can be corrected before the utterance is consumed.
/// The windows adapter still checks the actual target, pixels and permissions.
pub(crate) fn valid_proposal(args: &Value) -> bool {
    #[cfg(all(windows, feature = "desktop-control"))]
    if args["action"] == "annotate" {
        return crate::tools::computer_use_tool::fast_live::annotations_enabled()
            && args["frame"].as_u64().is_some_and(|n| n > 0)
            && args
                .get("display_index")
                .is_none_or(|i| i.as_u64().is_some_and(|n| n < 32))
            && args.as_object().is_some_and(|fields| {
                fields
                    .keys()
                    .all(|k| matches!(k.as_str(), "action" | "frame" | "display_index" | "edits"))
            })
            && crate::tools::desktop_annotations::valid(&args["edits"]);
    }
    if args["action"] == crate::tools::verified_sequence::ACTION {
        return crate::tools::verified_sequence::desktop(args).is_some();
    }
    let Some(fields) = args.as_object() else {
        return false;
    };
    let Some(action) = args["action"].as_str() else {
        return false;
    };
    if action == "look" && args["view"] == "display" {
        return args["frame"].as_u64().is_some_and(|n| n > 0)
            && args["display_index"]
                .as_u64()
                .is_some_and(|index| index < 32)
            && fields.keys().all(|key| {
                matches!(
                    key.as_str(),
                    "action" | "frame" | "view" | "display_index" | "more"
                )
            })
            && fields.get("more").is_none_or(Value::is_boolean);
    }
    let point = |field: &str| args[field].as_u64().is_some_and(|n| n <= 1000);
    let pointer = matches!(action, "click" | "drag" | "move" | "scroll" | "highlight")
        || (action == "look" && !absolute_look(args));
    if action == "list_windows" {
        return fields.len() == 1;
    }
    if action == "activate_installed" {
        // The Windows controller binds the actual capability out of band.
        return fields.len() == 2 && args["frame"].as_u64().is_some_and(|n| n > 0);
    }
    if action == "switch_app" {
        return args["frame"].as_u64().is_some_and(|n| n > 0)
            && fields
                .keys()
                .all(|k| matches!(k.as_str(), "action" | "frame" | "more"))
            && fields.get("more").is_none_or(Value::is_boolean);
    }
    if fields.contains_key("inventory_id") != fields.contains_key("window_id") {
        return false;
    }
    if !absolute_look(args) && action != "observe" && args["frame"].as_u64().is_none() {
        return false;
    }
    if pointer && (!point("x") || !point("y")) {
        return false;
    }
    for (k, v) in fields {
        let valid = match k.as_str() {
            "action" => true,
            "frame" => v.is_u64(),
            "more" => v.is_boolean(),
            "wait_for" => {
                (v == "change" || v == "stable")
                    && matches!(action, "move" | "click" | "drag" | "scroll")
                    && !fields.contains_key("text")
                    && !fields.contains_key("submit")
            }
            "wait_ms" => {
                matches!(
                    action,
                    "look" | "observe" | "move" | "click" | "drag" | "scroll"
                ) && v.as_u64().is_some_and(|ms| ms <= 1200)
            }
            "waypoints" => {
                action == "drag"
                    && v.as_array().is_some_and(|points| {
                        (1..=6).contains(&points.len())
                            && points.iter().all(|p| {
                                p.as_array().is_some_and(|a| {
                                    a.len() == 2
                                        && a.iter().all(|n| n.as_u64().is_some_and(|v| v <= 1000))
                                })
                            })
                    })
            }
            "hold_ms" => action == "drag" && v.as_u64().is_some_and(|ms| (40..=600).contains(&ms)),
            "confirm_ms" => {
                matches!(
                    action,
                    "press" | "type" | "click" | "drag" | "move" | "scroll"
                ) && v.as_u64().is_some_and(|ms| (1000..=60000).contains(&ms))
            }
            "hover_ms" => {
                action == "click"
                    && v.as_u64().is_some_and(|ms| (40..=600).contains(&ms))
                    && !fields.contains_key("modifiers")
                    && !fields.contains_key("text")
                    && !fields.contains_key("intent")
                    && fields.get("button").is_none_or(|b| b == "left")
                    && fields.get("click_count").is_none_or(|n| n == 1)
            }
            "view" => {
                action == "look"
                    && matches!(
                        v.as_str(),
                        Some("detail" | "aim" | "pointer" | "active" | "desktop")
                    )
            }
            "inventory_id" => {
                action == "observe" && v.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 120)
            }
            "window_id" => action == "observe" && v.as_u64().is_some_and(|n| n > 0),
            "x" | "y" => pointer && point(k),
            "to_x" | "to_y" => action == "drag" && point(k),
            "scroll_x" | "scroll_y" => {
                action == "scroll" && v.as_i64().is_some_and(|n| (-20..=20).contains(&n))
            }
            "text" => {
                matches!(action, "click" | "type")
                    && v.as_str().is_some_and(|text| {
                        !text.is_empty()
                            && text.len() <= 4096
                            && text.matches(['\r', '\n']).count() <= 32
                            && !text
                                .chars()
                                .any(|c| c.is_control() && !matches!(c, '\n' | '\r'))
                    })
            }
            "intent" => {
                matches!(action, "click" | "type" | "press")
                    && (super::control_session::EditIntent::read(args).is_some()
                        || (action == "click" && v == "close" && !fields.contains_key("text"))
                        || (action == "click"
                            && v == "local_save"
                            && !fields.contains_key("text")
                            && !fields.contains_key("modifiers")
                            && fields.get("button").is_none_or(|b| b == "left")))
                    && (!matches!(v.as_str(), Some("close" | "submit" | "local_save"))
                        || fields.get("click_count").is_none_or(|n| n == 1))
                    && !(v == "submit" && fields.contains_key("text"))
            }
            "submit" => {
                v == false
                    || (v == true
                        && args["text"]
                            .as_str()
                            .is_some_and(|s| !s.contains(['\r', '\n']))
                        && !fields.contains_key("intent"))
            }
            "button" => {
                action == "click" && matches!(v.as_str(), Some("left" | "middle" | "right"))
            }
            "click_count" => action == "click" && matches!(v.as_u64(), Some(1..=3)),
            "modifiers" => {
                matches!(action, "click" | "drag")
                    && !fields.contains_key("text")
                    && valid_modifiers(v)
            }
            "key_sequence" => action == "press" && v.as_str().is_some_and(desktop_shortcut_allowed),
            "points" => {
                action == "highlight"
                    && v.as_array().is_some_and(|extra| {
                        (1..=2).contains(&extra.len())
                            && extra.iter().enumerate().all(|(i, p)| {
                                p.as_array().is_some_and(|pair| {
                                    pair.len() == 2
                                        && pair
                                            .iter()
                                            .all(|n| n.as_u64().is_some_and(|n| n <= 1000))
                                        && (pair[0] != args["x"] || pair[1] != args["y"])
                                        && !extra[..i].contains(p)
                                })
                            })
                    })
            }
            "guide_label" => {
                action == "highlight"
                    && !fields.contains_key("points")
                    && v.as_str().is_some_and(|s| {
                        crate::tools::computer_use_tool::GuideLabel::try_from(s.to_owned()).is_ok()
                    })
            }
            "highlight_style" => {
                action == "highlight" && matches!(v.as_str(), Some("ring" | "arrow" | "box"))
            }
            _ => false,
        };
        if !valid {
            return false;
        }
    }
    match action {
        "type" => fields.contains_key("text"),
        "press" => fields.contains_key("key_sequence"),
        "drag" => point("to_x") && point("to_y"),
        "scroll" => ["scroll_x", "scroll_y"]
            .iter()
            .any(|k| args[*k].as_i64().is_some_and(|n| n != 0)),
        "click" => {
            !fields.contains_key("text")
                || (fields.get("button").is_none_or(|b| b == "left")
                    && fields.get("click_count").is_none_or(|n| n == 1))
        }
        "look" => fields.contains_key("view"),
        "highlight" | "move" | "observe" => true,
        _ => false,
    }
}

/// An admission error is model-facing. Never echo a user value, unsupported
/// key name, target, URL or arbitrary model-supplied action string.
pub(crate) fn proposal_error(args: &Value, browser: bool, wire_point: bool, repair: bool) -> Value {
    let action = args["action"].as_str().unwrap_or_default();
    let point = if wire_point { "point:[x,y]" } else { "x,y" };
    let (reason, expected) = if browser {
        (
            "unsupported_surface_or_fields",
            format!("action: {}, frame, {point}", browser_actions().join(" | ")),
        )
    } else if matches!(action, "open_app" | "open_url") {
        (
            "visible_navigation_required",
            "Use a fresh FRAME. Prefer switch_app for an explicitly named existing app when offered. Only for a new app press win once, inspect Start, click the matching icon or open search with win+s. Only type the app name in verified Search, without Enter, then click the exact result. Use a visible browser address bar for a requested web address.".into(),
        )
    } else if !absolute_look(args) && !matches!(action, "observe" | "") && !args["frame"].is_u64() {
        (
            "missing_frame",
            "copy the integer FRAME from the supplied image".into(),
        )
    } else if action == "look" && args["view"] == "display" {
        ("invalid_display_peek","look with frame, view=display and one integer display_index copied from displays. No target coordinates.".into())
    } else if args.get("hover_ms").is_some() {
        (
            "invalid_hover",
            "single left click only, hover_ms 40..600, no text, intent or modifiers".into(),
        )
    } else if args.get("wait_ms").is_some() {
        (
            "invalid_wait",
            "wait_ms 0..1200 on a view or pointer gesture".into(),
        )
    } else if args["submit"] == true {
        (
            "invalid_submission",
            "requested browser search or web address only, one line of text and no intent".into(),
        )
    } else {
        match action {
            "look" => (
                "invalid_view",
                format!("view: active | desktop | pointer, or detail | aim with frame and {point}"),
            ),
            "click" | "highlight" | "move" => (
                "invalid_pointer",
                format!("action, frame, {point} in 0..1000. Do not include unrelated fields."),
            ),
            "drag" => (
                "invalid_drag",
                format!("frame, {point}, to_x, to_y in 0..1000"),
            ),
            "scroll" => (
                "invalid_scroll",
                format!("Use the latest frame and {point} inside the scroll pane. scroll_y must be nonzero integer wheel steps, e.g. 4 down or -4 up, never pixels. Range -20..20. Use scroll_x for horizontal."),
            ),
            "press" | "key_sequence" => (
                "invalid_chord",
                "action press, frame, one supported key_sequence".into(),
            ),
            "type" => (
                "invalid_text",
                "frame, nonempty text up to 4096 bytes and 32 line breaks, no tabs".into(),
            ),
            _ => (
                "unsupported_action",
                "choose an action declared on this surface".into(),
            ),
        }
    };
    json!({"status":"invalid_action","delivery":"not_sent","surface":if browser{"browser"}else{"desktop"},
        "reason":reason,"expectedFields":expected,"repairAllowed":repair,"message":"No input was sent."})
}

pub(super) fn browser_actions() -> &'static [&'static str] {
    if cfg!(windows) {
        &["click", "move", "highlight", "scroll"]
    } else {
        &["click", "highlight", "scroll"]
    }
}

/// A single visible gesture, projected onto the Browser Workspace's existing
/// element-ref vocabulary. The image point and observation still need host
/// binding. The browser adapter takes CSS pixels, the voice tool wheel steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrowserPointer {
    pub action: &'static str,
    pub button: Option<&'static str>,
    pub scroll_x: i64,
    pub scroll_y: i64,
}

impl BrowserPointer {
    pub fn from_proposal(args: &Value) -> Option<Self> {
        if !valid_proposal(args) {
            return None;
        }
        let action = args["action"].as_str()?;
        let fields = args.as_object()?;
        let single_left = args["click_count"].as_u64().unwrap_or(1) == 1
            && args["button"].as_str().unwrap_or("left") == "left";
        if !browser_actions().contains(&action)
            || !fields.keys().all(|k| match k.as_str() {
                "frame" | "action" | "x" | "y" | "more" => true,
                "button" | "click_count" => action == "click",
                "scroll_x" | "scroll_y" => action == "scroll",
                "intent" => {
                    action == "click"
                        && single_left
                        && matches!(args["intent"].as_str(), Some("submit" | "close"))
                }
                _ => false,
            })
        {
            return None;
        }
        let (action, button) = match action {
            "click" => match (
                args["button"].as_str().unwrap_or("left"),
                args["click_count"].as_u64().unwrap_or(1),
            ) {
                ("left", 1) => ("click", None),
                ("right", 1) => ("click", Some("right")),
                ("left", 2) => ("double_click", None),
                _ => return None,
            },
            "move" => ("move", None),
            "highlight" => ("highlight", None),
            "scroll" => ("scroll", None),
            _ => return None,
        };
        const CSS_PER_STEP: i64 = 100;
        Some(Self {
            action,
            button,
            scroll_x: args["scroll_x"].as_i64().unwrap_or(0) * CSS_PER_STEP,
            scroll_y: args["scroll_y"].as_i64().unwrap_or(0) * CSS_PER_STEP,
        })
    }
}

pub(crate) fn valid_modifiers(value: &Value) -> bool {
    value.as_array().is_some_and(|keys| {
        (1..=3).contains(&keys.len())
            && keys.iter().enumerate().all(|(i, k)| {
                matches!(k.as_str(), Some("shift" | "ctrl" | "alt")) && !keys[..i].contains(k)
            })
    })
}

pub(super) fn conflicts_with_input_method(text: &str, args: &Value) -> bool {
    if args["action"] == "switch_app" && crate::nexa_mode::hybrid::screen_only(text) {
        return true;
    }
    if matches!(
        args["action"].as_str(),
        Some("look" | "highlight" | "move" | "click" | "scroll" | "drag")
    ) && args.get("text").is_none()
        && args.get("modifiers").is_none()
        && args["submit"] != true
    {
        return false;
    }
    let compact: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    [
        "只用鼠标",
        "只用滑鼠",
        "仅用鼠标",
        "僅用滑鼠",
        "mouseonly",
        "onlyusethemouse",
        "usethemouseonly",
    ]
    .iter()
    .any(|cue| compact.contains(cue))
}

pub(super) fn available_on_surface(args: &Value, browser: bool) -> bool {
    if browser {
        return BrowserPointer::from_proposal(args).is_some();
    }
    !matches!(
        args["action"].as_str(),
        Some("open_app" | "open_url" | "activate_installed" | "observe" | "list_windows") | None
    )
}

pub fn options(bridge: Arc<dyn LiveToolBridge>) -> LiveOptions {
    LiveOptions {
        voice_conversation: true,
        chat_tools: true,
        tool_bridge: Some(bridge),
        interval: Duration::from_secs(1),
        ..LiveOptions::default()
    }
}

pub(super) fn configure(protocol: NativeLiveProtocol, setup: &mut Value) {
    match protocol {
        NativeLiveProtocol::OpenAiRealtime | NativeLiveProtocol::OpenRouterRealtime => {
            setup["session"]["audio"]["input"]["turn_detection"] = Value::Null;
            setup["session"]["output_modalities"] = json!(["text"]);
        }
        NativeLiveProtocol::QwenRealtime => {
            setup["session"]["turn_detection"] = Value::Null;
            setup["session"]["modalities"] = json!(["text"]);
        }
        NativeLiveProtocol::GeminiLive => {
            setup["setup"]["realtimeInputConfig"] = json!({
                "automaticActivityDetection":{"disabled":true},
                "activityHandling":"NO_INTERRUPTION"
            });
        }
        NativeLiveProtocol::GrokVoice
        | NativeLiveProtocol::StepRealtime
        | NativeLiveProtocol::QwenAudioLive => {
            unreachable!("audio only")
        }
    }
}

// The acoustic detector may revoke authority. It can never supply a prompt.
// Keep listening during inference. A brief clause boundary can start a response
// without waiting for the speaker to finish the rest of a long sentence.
#[derive(Default)]
pub(super) struct Floor {
    quiet: u32,
    detector: super::speech_gate::Detector,
    open: bool,
    phrase_ms: u32,
    prefix: Vec<u8>,
    gemini_wait: Option<Instant>,
    gemini_deferred: Vec<Value>,
    gemini_interim: bool,
    gemini_unfinished: Option<String>,
    pub input_id: Option<String>,
    transcript_complete: bool,
    awaiting_asr_id: bool,
    early_asr: Vec<NativeEvent>,
    pub superseded: bool,
    recognized: bool,

    clarifying: bool,
    last_effect: Option<Instant>,
    selecting: bool,
    repairs: u8,
    finished: bool,
    pub local_epoch: bool,
    typed: bool,
    reply: String,
    reply_id: String,
    last_shown: String,
    last_caption: String,

    commit: bool,
    started: Option<Instant>,
    turn_started: Option<Instant>,
    consumed: bool,
    pub sequence: super::control_session::Sequence,
    pub pending: Option<(Instant, NativeEvent)>,
}

#[derive(Default)]
pub(super) struct AudioEdge {
    pub interrupt: bool,
    pub begin: bool,
    end: bool,
}

impl Floor {
    pub fn audio(
        &mut self,
        pcm: &[u8],
        rate: u32,
        executing: bool,
        manual_commit: bool,
    ) -> AudioEdge {
        let mut edge = AudioEdge::default();
        for bytes in pcm.as_chunks::<2>().0 {
            let Some(speech) = self
                .detector
                .push(i16::from_le_bytes(*bytes), rate, self.open)
            else {
                continue;
            };
            let ms = 10;
            if self.open {
                self.phrase_ms = self.phrase_ms.saturating_add(ms);
            }
            if speech {
                if !self.open {
                    edge.begin = true;
                    edge.interrupt = self.started.is_some()
                        && (executing || self.quiet >= 520 || self.finished || self.consumed);
                    if self.started.is_none() || edge.interrupt {
                        self.start();
                    }
                    self.phrase_ms = 40;
                    self.open = true;
                }
                self.quiet = 0;
                self.commit = false;
            } else {
                self.quiet = self.quiet.saturating_add(ms);
                // A manual commit seals an entire model request. Previously a
                // 200–520 ms comma could commit the first clause while treating
                // the next clause as a continuation of the already spent turn.
                let silence = if self.phrase_ms.saturating_sub(self.quiet) < 430 {
                    540
                } else if manual_commit {
                    520
                } else {
                    200
                };
                if self.open && self.quiet >= silence {
                    self.open = false;
                    edge.end = true;
                    self.commit = true;
                }
            }
        }
        edge
    }

    pub fn clear_audio(&mut self) {
        self.prefix.clear();
        self.detector = Default::default();
    }

    /// Hold a bounded lead-in locally. Forward it once, at the confirmed
    /// onset, preserving initial consonants and short stop words.
    pub fn speech_pcm(&mut self, pcm: Vec<u8>, rate: u32, edge: &AudioEdge) -> Option<Vec<u8>> {
        if !self.open && !edge.end {
            self.prefix.extend_from_slice(&pcm);
            // English "stop" can start with more than 200 ms of /s/ before
            // the first vowel. Keep that consonant without opening on hiss.
            let excess = self
                .prefix
                .len()
                .saturating_sub(rate as usize * 2 * 320 / 1000);
            self.prefix.drain(..excess);
            return None;
        }
        if edge.begin && !self.prefix.is_empty() {
            let mut prefix = std::mem::take(&mut self.prefix);
            prefix.extend_from_slice(&pcm);
            return Some(prefix);
        }
        Some(pcm)
    }

    // Some BidiGenerateContent models merge two consecutive activities until the
    // last activity ends. Coalesce the next clause only while the first result
    // is in flight. Barge-in is always processed locally before this queue.
    pub fn gemini_audio(&mut self, pcm: Option<&[u8]>, edge: &AudioEdge, out: &mut Vec<Value>) {
        if edge.interrupt
            || self.gemini_deferred.len() >= 40
            || self
                .gemini_wait
                .is_some_and(|t| t.elapsed() >= Duration::from_millis(1400))
        {
            self.gemini_ready(out);
        }
        let end = self.take_commit();
        let packets = if self.gemini_wait.is_some() {
            &mut self.gemini_deferred
        } else {
            out
        };
        if edge.begin {
            packets.push(json!({"realtimeInput":{"activityStart":{}}}));
        }
        if let Some(pcm) = pcm {
            packets.push(super::protocol::audio(NativeLiveProtocol::GeminiLive, pcm));
        }
        if end {
            packets.push(json!({"realtimeInput":{"activityEnd":{}}}));
            self.gemini_wait.get_or_insert_with(Instant::now);
        }
    }

    pub fn gemini_ready(&mut self, out: &mut Vec<Value>) {
        self.gemini_wait = None;
        out.append(&mut self.gemini_deferred);
    }

    // An interim transcript is a preview only. It may arrive on its own,
    // before the decoder emits any event or a previous request is replaced.
    pub fn gemini_input(&mut self, packet: &Value) {
        if !self.typed
            && (packet
                .pointer("/serverContent/interimInputTranscription")
                .is_some()
                || packet
                    .pointer("/serverContent/inputTranscription/finished")
                    .and_then(Value::as_bool)
                    == Some(false))
        {
            self.gemini_interim = true;
            self.transcript_complete = false;
        }
    }

    fn gemini_preview(&self) -> bool {
        self.gemini_interim || self.gemini_unfinished.is_some()
    }

    // A provider call can arrive just before its user transcript. Hold at
    // most one and release only on the matching item, never after barge-in.
    pub fn event(
        &mut self,
        event: NativeEvent,
        packet: &Value,
        manual: bool,
        heard: bool,
        events: &mut std::collections::VecDeque<NativeEvent>,
        out: &mut Vec<Value>,
    ) -> Option<NativeEvent> {
        match &event {
            NativeEvent::Entry {
                role: "assistant",
                id,
                text,
                append,
                ..
            } => {
                if !self.superseded && !self.consumed && self.started.is_some() {
                    if !append || self.reply_id != *id {
                        self.reply.clear();
                        self.reply_id.clone_from(id);
                    }
                    self.reply.extend(
                        text.chars().take(
                            reply::MAX_SOURCE_CHARS.saturating_sub(self.reply.chars().count()),
                        ),
                    );
                }
                return None;
            }
            NativeEvent::OutputAudio { .. } => return None,
            NativeEvent::AudioCommitted => {
                let id = packet["item_id"]
                    .as_str()
                    .filter(|id| !id.is_empty() && id.len() <= 256)
                    .map(|item| format!("input:{item}"));
                if manual && self.awaiting_asr_id && id.is_some() {
                    self.awaiting_asr_id = false;
                    self.input_id = id;
                    // Some transports deliver transcription first. Reprocess
                    // only the acknowledged item, preserving delta order.
                    for entry in std::mem::take(&mut self.early_asr).into_iter().rev() {
                        if matches!(&entry,NativeEvent::Entry{id,..} if Some(id)==self.input_id.as_ref())
                        {
                            events.push_front(entry);
                        }
                    }
                }
            }
            NativeEvent::Entry {
                role: "user",
                id,
                text,
                complete,
                ..
            } => {
                if manual && self.awaiting_asr_id && !self.superseded && !self.consumed {
                    if self.early_asr.len() < 32 && text.len() <= 4096 && id.len() <= 262 {
                        self.early_asr.push(event);
                    }
                    return None;
                }
                if self.superseded || (manual && self.input_id.as_deref() != Some(id)) {
                    return None;
                }
                if !manual && !self.typed {
                    if let Some(input) = packet.pointer("/serverContent/inputTranscription") {
                        // The public Bidi endpoint can omit finished. Once
                        // explicitly partial, only that input's own final
                        // can release a write. turnComplete closes model
                        // output and is not a substitute for that final.
                        let matching = self.gemini_unfinished.as_ref() == Some(id);
                        match input.get("finished").and_then(Value::as_bool) {
                            Some(false) => {
                                self.transcript_complete = false;
                                self.gemini_unfinished.get_or_insert_with(|| id.clone());
                            }
                            Some(true) if matching => {
                                self.gemini_unfinished = None;
                            }
                            _ => {}
                        }
                        if !text.trim().is_empty() || (matching && input["finished"] == true) {
                            self.gemini_interim = false;
                        }
                    }
                }
                // Gemini appends an empty user entry when the previous
                // server turn closes. A new local speech edge can precede
                // that packet. It must not seal an unheard replacement or
                // cause its first proposal to skip the transcript wait.
                let final_words = !self.gemini_preview()
                    && *complete
                    && (manual || heard || !text.trim().is_empty());
                self.transcript_complete |= final_words;
                let require_final = manual || self.gemini_preview();
                // Don't requeue a pending edit on each delta. That used to
                // restart the timeout and could keep an old edit alive.
                if self.pending.as_ref().is_some_and(|(_, call)| {
                    final_words
                        || (!text.trim().is_empty() && !(require_final && needs_final_words(call)))
                }) {
                    if let Some((_, call)) = self.pending.take() {
                        events.push_back(call);
                    }
                }
                if manual && *complete && text.trim().is_empty() && heard {
                    // A terminal marker with no replacement text closes the
                    // existing matching item. Never borrow another item's words.
                    return Some(NativeEvent::Entry {
                        id: id.clone(),
                        role: "user",
                        text: String::new(),
                        append: true,
                        complete: true,
                    });
                }
            }
            NativeEvent::TurnComplete if !manual => {
                self.gemini_ready(out);
                self.superseded = false;
            }
            NativeEvent::CancelDelegation(id) if matches!(self.pending.as_ref(),Some((_,NativeEvent::ToolCall{id:pending,..})) if pending==id) =>
            {
                self.pending = None;
                return None;
            }
            NativeEvent::ToolCall { .. }
                if ((!heard && !self.transcript_complete)
                    || ((manual || self.gemini_preview())
                        && !self.typed
                        && !self.transcript_complete
                        && needs_final_words(&event)))
                    && self.awaiting_call() =>
            {
                self.pending = Some((Instant::now(), event));
                return None;
            }
            NativeEvent::ToolCall { .. }
                if (manual || self.gemini_preview())
                    && heard
                    && !self.typed
                    && !self.transcript_complete
                    && needs_final_words(&event) =>
            {
                return None
            }
            NativeEvent::ToolCall { .. } => self.gemini_ready(out),
            _ => {}
        }
        Some(event)
    }

    fn awaiting_call(&self) -> bool {
        !self.consumed && self.started.is_some() && self.pending.is_none() && !self.superseded
    }

    pub fn commit(&mut self) -> Value {
        self.transcript_complete = false;
        self.early_asr.clear();
        self.awaiting_asr_id = true;
        self.input_id = None;
        self.superseded = false;
        json!({"type":"input_audio_buffer.commit"})
    }

    pub fn expired_call(&mut self) -> Option<(String, String)> {
        if self.pending.as_ref().is_some_and(|(at, event)| {
            at.elapsed() > Duration::from_millis(if needs_final_words(event) { 1500 } else { 900 })
        }) {
            if let Some((_, NativeEvent::ToolCall { id, name, .. })) = self.pending.take() {
                return Some((id, name));
            }
        }
        None
    }

    /// No reply until the matching caller's words are present. Some sockets
    /// deliver text before transcription and then repeat the final snapshot.
    pub fn answer(&mut self, request: Option<&str>) -> Option<&str> {
        let words = request?;
        let raw = self.reply.trim();
        if raw.is_empty()
            || self.consumed
            || self.superseded
            || self.last_shown == raw.strip_prefix("[REPLY]").unwrap_or(raw).trim()
            || self
                .started
                .is_none_or(|t| t.elapsed() > Duration::from_secs(24))
        {
            return None;
        }
        let (text, marked) = reply::visible_text(raw);
        if text.is_empty() || text == self.last_shown {
            return None;
        }
        // Only an actual answer, a clarification or a terminal blocker
        // belongs in the overlay. Do not classify action verbs or retries.
        if !super::fast_speech::question(words)
            && !crate::nexa_mode::answer_only(words)
            && !(self.can_act(words) && (marked || text.ends_with(['?', '？'])))
        {
            return None;
        }
        self.last_shown = text;
        Some(&self.last_shown)
    }

    pub(super) fn emit_answer(&mut self, host: &dyn LiveToolBridge, id: &str, words: &str) {
        let Some(answer) = self.answer(Some(words)) else {
            return;
        };
        // Retain the useful answer within the existing dialogue limits.
        // Extra tokens beyond the visible caption must not reset its timer.
        host.remember_panel_answer(id, words, answer);
        let caption = reply::compact(answer);
        if !caption.is_empty() && self.last_caption != caption {
            host.fast_answer(&caption);
            self.last_caption = caption;
        }
    }

    pub(super) fn accepts_local_preview(&self) -> bool {
        self.open && !self.consumed && !self.superseded && !self.typed
    }

    pub fn can_act(&self, words: &str) -> bool {
        self.typed
            || super::fast_speech::actionable(words)
            || (super::fast_speech::selector(words)
                && (self.clarifying
                    || (self.selecting && !super::fast_speech::confirmation(words))))
    }

    /// Allow real answers to stream. For an action, wait until the whole
    /// message is known so that "已" or "I" cannot flash before suppression.
    pub fn can_display(&self, words: &str, responding: bool, executing: bool) -> bool {
        if executing || self.pending.is_some() || self.sequence.request_response {
            return false;
        }
        !responding || super::fast_speech::question(words)
    }

    pub fn completed_action(&mut self) {
        self.last_effect = Some(Instant::now());
    }
    /// A provider may correct a malformed proposal before any dispatch.
    /// It cannot renew the current speech lease or bypass the step limit.
    pub fn repair_proposal(&mut self, words: Option<&str>) -> bool {
        if self.repairs >= 2
            || self.consumed
            || self.superseded
            || self
                .started
                .is_none_or(|at| at.elapsed() >= Duration::from_secs(15))
            || !words.is_some_and(|words| self.can_act(words))
        {
            return false;
        }
        self.repairs += 1;
        self.sequence.request_response = true;
        true
    }

    pub fn recognized(&mut self, words: &str) -> bool {
        if self.recognized
            || self.consumed
            || self.superseded
            || self.started.is_none()
            || !(self.can_act(words) || super::fast_speech::question(words))
        {
            return false;
        }
        self.recognized = true;
        true
    }

    pub fn finished(&mut self, words: Option<&str>) -> Option<SpeechStatus> {
        if self.finished
            || self.sequence.active
            || self.sequence.request_response
            || self.consumed
            || self.superseded
            || self.pending.is_some()
            || self.started.is_none()
            || !self.last_shown.is_empty()
            || !self.reply.trim().is_empty()
        {
            return None;
        }
        self.finished = true;
        match words {
            Some(text) if super::fast_speech::actionable(text) => Some(SpeechStatus::NoAction),
            _ => None,
        }
    }

    pub fn typed(&mut self) {
        self.clear_audio();
        self.start();
        self.typed = true;
        self.local_epoch = false;
        self.open = false;
        self.quiet = 600;
        self.commit = false;
        self.input_id = None;
        self.superseded = false;
    }

    pub fn start(&mut self) {
        self.sequence.reset();
        self.gemini_interim = false;
        self.gemini_unfinished = None;
        self.repairs = 0;
        self.selecting = self
            .last_effect
            .take()
            .is_some_and(|t| t.elapsed() < Duration::from_secs(45));
        // A plain confirmation still needs a preceding clarification.
        self.clarifying = !self.consumed
            && self.last_shown.ends_with(['?', '？'])
            && self
                .started
                .is_some_and(|t| t.elapsed() < Duration::from_secs(45));
        self.transcript_complete = false;
        self.early_asr.clear();
        self.awaiting_asr_id = false;
        self.input_id = None;
        self.reply.clear();
        self.last_caption.clear();
        self.last_shown.clear();
        self.reply_id.clear();
        self.typed = false;
        self.recognized = false;

        self.finished = false;
        self.local_epoch = true;
        self.started = Some(Instant::now());
        self.turn_started = self.started;
        self.consumed = false;
        self.pending = None;
    }

    pub fn turn_age(&self) -> Option<Duration> {
        self.turn_started.map(|t| t.elapsed())
    }

    pub fn take_commit(&mut self) -> bool {
        std::mem::take(&mut self.commit)
    }

    pub fn revoke(&mut self) {
        self.sequence.reset();
        self.last_effect = None;
        self.selecting = false;
        self.clarifying = false;
        self.early_asr.clear();
        self.awaiting_asr_id = false;
        self.pending = None;
        self.reply.clear();
        self.consumed = true;
    }

    pub fn resume_after(
        &mut self,
        step: &super::control_session::Step,
        outcome: &Result<String, String>,
        view: &super::control_session::View,
    ) -> bool {
        if !self.consumed || self.superseded || !self.sequence.advance(step, outcome, view) {
            return false;
        }
        self.consumed = false;
        self.finished = false;
        self.reply.clear();
        self.last_caption.clear();
        self.last_shown.clear();
        self.started = Some(Instant::now());
        true
    }

    pub fn authorize_action(&mut self, request: Option<&(String, String)>, args: &Value) -> bool {
        if !self.typed
            && self.gemini_preview()
            && !matches!(
                args["action"].as_str(),
                Some("highlight" | "look" | "observe")
            )
        {
            return false;
        }
        if let Some((_, text)) = request {
            if conflicts_with_input_method(text, args) {
                return false;
            }
            if crate::nexa_mode::guidance_only(text) || crate::nexa_mode::observation_only(text) {
                if !matches!(args["action"].as_str(), Some("highlight" | "look"))
                    || self.consumed
                    || self.superseded
                    || self
                        .started
                        .is_none_or(|t| t.elapsed() >= Duration::from_secs(15))
                    || crate::nexa_mode::answer_only(text)
                {
                    return false;
                }
                if !self.typed
                    && (!matches!(
                        super::fast_speech::classify(text),
                        super::fast_speech::Intent::Other
                    ) || !(self.can_act(text) || super::fast_speech::question(text)))
                {
                    return false;
                }
                self.consumed = true;
                return true;
            }
        }
        self.authorize(request)
    }

    pub fn authorize(&mut self, request: Option<&(String, String)>) -> bool {
        if self.consumed
            || !self
                .started
                .is_some_and(|at| at.elapsed() < Duration::from_secs(15))
        {
            return false;
        }
        let Some((_, text)) = request else {
            return false;
        };
        if crate::nexa_mode::answer_only(text) {
            return false;
        }
        if self.typed {
            self.consumed = !text.trim().is_empty();
            return self.consumed;
        }
        if matches!(
            super::fast_speech::classify(text),
            super::fast_speech::Intent::Stop
        ) {
            self.revoke();
            return false;
        }
        if !self.can_act(text) {
            return false;
        }
        self.consumed = true;
        tracing::info!(
            voice_to_tool_ms = self.started.unwrap().elapsed().as_millis() as u64,
            "Nexa Mode voice action admitted"
        );
        true
    }
}

// On manually committed audio, wait for the final wording before a click,
// key, edit or launch. A partial can still point and inspect. In particular
// a click on a tab's close icon is just as final as pressing Ctrl+W.
fn needs_final_words(event: &NativeEvent) -> bool {
    let NativeEvent::ToolCall { args, .. } = event else {
        return false;
    };
    pointer_alias(args).is_some()
        || matches!(
            args["action"].as_str(),
            Some(
                "press"
                    | "key_sequence"
                    | "click"
                    | "move"
                    | "type"
                    | "drag"
                    | "scroll"
                    | "wheel"
                    | "sequence"
                    | "open_app"
                    | "open_url"
                    | "switch_app"
            )
        )
        || args["text"].is_string()
        || args["submit"] == true
        || args["intent"] == "submit"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_peek_requires_a_frame_and_cannot_carry_input_or_other_actions() {
        let peek = json!({"action":"look","frame":127,"view":"display","display_index":0});
        assert!(valid_proposal(&peek));
        for protocol in [
            NativeLiveProtocol::GeminiLive,
            NativeLiveProtocol::OpenAiRealtime,
            NativeLiveProtocol::QwenRealtime,
        ] {
            assert_eq!(canonical_args(protocol, peek.clone()), Some(peek.clone()));
        }
        for key in ["frame", "display_index"] {
            let mut bad = peek.clone();
            bad.as_object_mut().unwrap().remove(key);
            assert!(!valid_proposal(&bad));
        }
        for (key, value) in [
            ("x", json!(1)),
            ("display_index", json!(32)),
            ("text", json!("hidden")),
            ("action", json!("click")),
            ("view", json!("desktop")),
        ] {
            let mut bad = peek.clone();
            bad[key] = value;
            assert!(!valid_proposal(&bad));
        }
    }

    #[test]
    fn gemini_preview_never_releases_writes_until_the_matching_input_finishes() {
        use crate::live_analysis::protocol::Decoder;
        let mut floor = Floor::default();
        let mut decoder = Decoder::new(false);
        let mut events = std::collections::VecDeque::new();
        let mut out = Vec::new();
        let request = ("user:0".to_owned(), "点击日历".to_owned());
        let click = json!({"action":"click","frame":321,"x":300,"y":400});
        let call = || NativeEvent::ToolCall {
            id: "click".into(),
            name: "computer_use".into(),
            args: click.clone(),
        };
        floor.start();
        let interim = json!({"serverContent":{"interimInputTranscription":{"text":"点击日历"}}});
        floor.gemini_input(&interim);
        assert!(decoder
            .parse(NativeLiveProtocol::GeminiLive, &interim)
            .is_empty());
        assert!(!floor.authorize_action(Some(&request), &click));
        assert!(floor
            .event(call(), &Value::Null, false, true, &mut events, &mut out)
            .is_none());
        for input in [
            json!({"text":"点击","finished":false}),
            json!({"text":"日历"}),
        ] {
            let packet = json!({"serverContent":{"inputTranscription":input}});
            for event in decoder.parse(NativeLiveProtocol::GeminiLive, &packet) {
                floor.event(event, &packet, false, true, &mut events, &mut out);
            }
            assert!(events.is_empty() && floor.pending.is_some());
            assert!(!floor.authorize_action(Some(&request), &click));
        }
        let seal = json!({"serverContent":{"inputTranscription":{"finished":true}}});
        for event in decoder.parse(NativeLiveProtocol::GeminiLive, &seal) {
            floor.event(event, &seal, false, true, &mut events, &mut out);
        }
        assert_eq!(events.len(), 1);
        assert!(floor.pending.is_none());
        assert!(floor.authorize_action(Some(&request), &click));
        assert!(!floor.authorize_action(Some(&request), &click));
    }

    #[test]
    fn gemini_preview_cannot_use_model_end_or_another_input_to_seal_a_call() {
        use crate::live_analysis::protocol::Decoder;
        let mut floor = Floor::default();
        let mut decoder = Decoder::new(false);
        let mut events = std::collections::VecDeque::new();
        let mut out = Vec::new();
        floor.start();
        for packet in [
            json!({"serverContent":{"inputTranscription":{"text":"输入","finished":false}}}),
            json!({"toolCall":{"functionCalls":[{"name":"computer_use","id":"a","args":{"action":"type","text":"A"}}]}}),
            json!({"serverContent":{"turnComplete":true}}),
            json!({"serverContent":{"inputTranscription":{"text":"不用了","finished":true}}}),
        ] {
            floor.gemini_input(&packet);
            for event in decoder.parse(NativeLiveProtocol::GeminiLive, &packet) {
                let passed = floor.event(event, &packet, false, true, &mut events, &mut out);
                assert!(!matches!(passed, Some(NativeEvent::ToolCall { .. })));
            }
            assert!(events.is_empty());
        }
        floor.pending.as_mut().unwrap().0 = Instant::now() - Duration::from_secs(2);
        assert_eq!(floor.expired_call().unwrap().0, "a");
        floor.start();
        assert!(!floor.gemini_preview());
        // Public Bidi versions without a finished flag still work.
        let legacy = json!({"serverContent":{"inputTranscription":{"text":"点击日历"}}});
        for event in decoder.parse(NativeLiveProtocol::GeminiLive, &legacy) {
            floor.event(event, &legacy, false, true, &mut events, &mut out);
        }
        assert!(floor.authorize_action(
            Some(&("user:1".to_owned(), "点击日历".to_owned())),
            &json!({"action":"click"})
        ));
    }

    #[test]
    fn mouse_aliases_bind_to_one_identical_native_or_typed_gesture() {
        for (raw, expected) in [
            (
                json!({"action":"double_click"}),
                json!({"action":"click","button":"left","click_count":2}),
            ),
            (
                json!({"action":"click","double_click":true}),
                json!({"action":"click","button":"left","click_count":2}),
            ),
            (
                json!({"action":"rightClick"}),
                json!({"action":"click","button":"right","click_count":1}),
            ),
            (
                json!({"action":"left-click"}),
                json!({"action":"click","button":"left","click_count":1}),
            ),
            (
                json!({"action":"click","button":"RIGHT","clickCount":1}),
                json!({"action":"click","button":"right","click_count":1}),
            ),
            (
                json!({"action":"scroll_down","steps":4}),
                json!({"action":"scroll","scroll_y":4}),
            ),
            (
                json!({"action":"wheel_up"}),
                json!({"action":"scroll","scroll_y":-1}),
            ),
            (
                json!({"action":"scroll","scroll_direction":"left","scroll_amount":2}),
                json!({"action":"scroll","scroll_x":-2}),
            ),
        ] {
            let mut expected = expected;
            let mut typed = raw.clone();
            for item in [&mut expected, &mut typed] {
                item["x"] = json!(312);
                item["y"] = json!(657);
                item["frame"] = json!(104);
            }
            let route = crate::tools::unified_control::route_call("computer_use", &typed)
                .unwrap()
                .unwrap();
            assert_eq!(route.tool_name, "nexa_desktop");
            assert_eq!(route.arguments, expected);
            for protocol in [
                NativeLiveProtocol::GeminiLive,
                NativeLiveProtocol::OpenAiRealtime,
            ] {
                assert_eq!(canonical_args(protocol, typed.clone()).unwrap(), expected);
            }
            let mut omni = raw;
            omni["point"] = json!([312, 657]);
            SentView::One(104).bind(&mut omni);
            assert_eq!(
                canonical_args(NativeLiveProtocol::QwenRealtime, omni).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn conflicting_mouse_aliases_and_pixel_deltas_are_never_repaired_into_input() {
        for mut bad in [
            json!({"action":"double_click","button":"right"}),
            json!({"action":"double_click","click_count":1}),
            json!({"action":"right_click","text":"other"}),
            json!({"action":"click","click_count":2,"clicks":1}),
            json!({"action":"click","right_click":true,"left_click":true}),
            json!({"action":"click","mouse_button":"right","button":"left"}),
            json!({"action":"scroll_down","scroll_y":-1}),
            json!({"action":"scroll_up","direction":"down"}),
            json!({"action":"scroll","direction":"left","amount":100}),
            json!({"action":"wheel","steps":2}),
        ] {
            bad["x"] = json!(33);
            bad["y"] = json!(88);
            bad["frame"] = json!(150);
            assert!(
                crate::tools::unified_control::route_call("computer_use", &bad).is_err(),
                "{bad}"
            );
            assert!(
                canonical_args(NativeLiveProtocol::OpenAiRealtime, bad.clone()).is_none(),
                "{bad}"
            );
        }
        for gesture in ["highlight", "move", "look"] {
            let mut args = json!({"frame":150,"action":gesture,"x":123,"y":321});
            let original = args.clone();
            normalize_pointer(&mut args).unwrap();
            assert_eq!(args, original);
        }
    }

    #[test]
    fn visible_windows_navigation_never_reintroduces_legacy_launch_commands() {
        for protocol in [
            NativeLiveProtocol::OpenAiRealtime,
            NativeLiveProtocol::GeminiLive,
            NativeLiveProtocol::QwenRealtime,
        ] {
            for typed in [true, false] {
                let schema = desktop_definition(wire_definition(protocol), true, typed);
                let fields = &schema.parameters["properties"];
                assert!(!fields["action"]["enum"].to_string().contains("open_"));
                assert!(fields["action"]["enum"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v == "switch_app"));
                assert!(fields.get("app").is_none() && fields.get("url").is_none());
                assert!(fields["key_sequence"]["description"]
                    .as_str()
                    .unwrap()
                    .contains("win+s"));
            }
            let switch = json!({"action":"switch_app","frame":42,"more":true});
            assert_eq!(
                canonical_args(protocol, switch.clone()),
                Some(switch.clone())
            );
            assert!(available_on_surface(&switch, false));
            assert!(!available_on_surface(&switch, true));
            for field in ["app", "window_id", "target", "path", "text"] {
                let mut untrusted = switch.clone();
                untrusted[field] = json!("injected");
                assert!(canonical_args(protocol, untrusted).is_none());
            }
            for args in [
                json!({"action":"open_app","app":"Private Name","frame":42}),
                json!({"action":"open_url","url":"https://private.invalid"}),
            ] {
                assert!(!available_on_surface(&args, false));
                assert!(!valid_proposal(&args));
                assert!(canonical_args(protocol, args.clone()).is_none());
                let error = proposal_error(&args, false, false, true);
                assert_eq!(error["reason"], "visible_navigation_required");
                assert!(!error.to_string().to_lowercase().contains("private"));
            }
            for key in [
                "Win+R",
                "windows+E",
                "meta+1",
                "CMD + r",
                "command+d",
                "ctrl+win+s",
            ] {
                let proposal = json!({"action":"press","frame":40,"key_sequence":key});
                assert!(!valid_proposal(&proposal), "{key}");
                assert!(canonical_args(protocol, proposal).is_none(), "{key}");
            }
            for key in [
                "win",
                "Windows + S",
                "Win+T",
                "win+n",
                "ctrl+l",
                "ctrl+t",
                "ctrl+tab",
                "alt+tab",
            ] {
                let proposal = json!({"action":"press","frame":40,"key_sequence":key});
                assert!(canonical_args(protocol, proposal).is_some(), "{key}");
            }
        }
    }

    #[test]
    fn start_search_needs_a_fresh_image_between_each_step() {
        let mut sequence = super::super::control_session::Sequence::for_request("打开微信");
        for (index, mut args) in [
            json!({"action":"press","key_sequence":"win"}),
            json!({"action":"press","key_sequence":"win+s"}),
            json!({"action":"type","text":"微信"}),
            json!({"action":"click","x":345,"y":210}),
        ]
        .into_iter()
        .enumerate()
        {
            let number = 100 + index as u64;
            args["frame"] = json!(number - 1);
            if index > 0 {
                assert!(!sequence.accepts("computer_use", &args));
            }
            args["frame"] = json!(number);
            assert!(sequence.accepts("computer_use", &args), "{args}");
            let step = sequence.begin("computer_use", &mut args, &mut None);
            assert!(sequence.finish_desktop(
                &step,
                &json!({
                    "status":"input_delivered", "frame":number+1, "screenChanged":true
                }),
                false
            ));
        }
    }

    #[test]
    fn typed_and_voice_wheel_units_survive_projection_and_match_validation() {
        for tool in [
            desktop_definition(definition(), true, true),
            desktop_definition(
                wire_definition(NativeLiveProtocol::QwenRealtime),
                false,
                false,
            ),
        ] {
            for (axis, direction) in [("scroll_x", "right"), ("scroll_y", "down")] {
                let field = &tool.parameters["properties"][axis];
                assert_eq!(field["minimum"], -20);
                assert_eq!(field["maximum"], 20);
                assert!(field["description"].as_str().unwrap().contains(direction));
                let mut a = json!({"action":"scroll","frame":3,"x":400,"y":600});
                for n in [-500, -21, -20, -1, 0, 1, 20, 21, 500] {
                    a[axis] = json!(n);
                    assert_eq!(valid_proposal(&a), (-20..=20).contains(&n) && n != 0);
                }
            }
        }
    }

    #[test]
    fn browser_click_and_scroll_admission_keeps_one_observed_gesture() {
        let project = |mut args: Value| {
            args["frame"] = json!(75);
            args["x"] = json!(234);
            args["y"] = json!(567);
            normalize_pointer(&mut args).unwrap();
            BrowserPointer::from_proposal(&args)
        };
        let double = project(json!({"action":"double_click"})).unwrap();
        assert_eq!(double.action, "double_click");
        assert_eq!(double.button, None);
        let right = project(json!({"action":"right_click"})).unwrap();
        assert_eq!(right.action, "click");
        assert_eq!(right.button, Some("right"));
        for (args, expected) in [
            (json!({"action":"scroll","scroll_y":-3}), (0, -300)),
            (json!({"action":"wheel_down","amount":4}), (0, 400)),
            (json!({"action":"scroll_left","steps":2}), (-200, 0)),
        ] {
            let scroll = project(args).unwrap();
            assert_eq!(scroll.action, "scroll");
            assert_eq!((scroll.scroll_x, scroll.scroll_y), expected);
        }
        for invalid in [
            json!({"action":"click","button":"middle"}),
            json!({"action":"click","click_count":3}),
            json!({"action":"click","click_count":2,"button":"right"}),
            json!({"action":"click","click_count":2,"intent":"submit"}),
            json!({"action":"click","button":"right","intent":"close"}),
            json!({"action":"click","text":"secret"}),
            json!({"action":"scroll","scroll_y":0}),
            json!({"action":"scroll","scroll_y":-21}),
            json!({"action":"scroll","scroll_y":1,"target_ref":"other"}),
            json!({"action":"highlight","button":"left"}),
        ] {
            assert!(project(invalid.clone()).is_none(), "{invalid}");
        }
    }

    #[test]
    fn bounded_wait_and_browser_contract_do_not_expose_or_accept_host_fields() {
        let mut view = json!({"action":"look","view":"active","wait_ms":1200});
        assert!(valid_proposal(&view));
        assert!(!available_on_surface(&view, true));
        view["wait_ms"] = json!(1201);
        assert!(!valid_proposal(&view));
        for intent in ["close", "submit", "draft"] {
            let click = json!({"action":"click","frame":2,"x":5,"y":10,"intent":intent});
            assert_eq!(available_on_surface(&click, true), intent != "draft");
            assert!(!available_on_surface(
                &json!({"action":"highlight","frame":2,"x":5,"y":10,"intent":intent}),
                true
            ));
        }
        let bad = json!({"action":"click","frame":2,"x":1,"text":"private","target":"https://private.invalid"});
        let report = proposal_error(&bad, false, false, true);
        assert_eq!(report["reason"], "invalid_pointer");
        assert!(!report.to_string().contains("private"));
        for op in [
            "click",
            "highlight",
            "move",
            "scroll",
            "press",
            "type",
            "drag",
        ] {
            let mut args = json!({"action":op,"frame":2,"x":20,"y":40});
            if op == "scroll" {
                args["scroll_y"] = json!(1);
            }
            assert_eq!(
                available_on_surface(&args, true),
                browser_actions().contains(&op)
            );
        }
    }
    #[test]
    fn short_confirmations_only_answer_the_previous_clarification() {
        for word in ["好", "对", "是", "行", "嗯。"] {
            let mut f = Floor::default();
            f.start();
            assert!(!f.can_act(word));
            f.reply = "切到已经打开的窗口吗？".into();
            assert!(f.answer(Some("打开日历")).is_some());
            f.start();
            assert!(f.authorize(Some(&("confirmation".into(), word.into()))));
            f.start();
            assert!(!f.can_act(word));
        }
    }

    #[test]
    fn fast_openai_decimal_ids_are_lossless_and_never_invent_a_frame() {
        let normalize = |a| canonical_args(NativeLiveProtocol::OpenAiRealtime, a);
        assert_eq!(
            normalize(json!({"action":"click","x":"25","y":380,"frame":"412"})),
            Some(json!({"action":"click","x":25,"y":380,"frame":412}))
        );
        for v in [
            json!("04"),
            json!("4.3"),
            json!("FRAME 4"),
            json!("-1"),
            Value::Null,
        ] {
            assert!(normalize(json!({"action":"click","x":25,"y":380,"frame":v})).is_none());
        }
        assert!(normalize(json!({"action":"click","x":25,"y":380})).is_none());
        assert!(normalize(json!({"action":"click","x":"1001","y":380,"frame":"4"})).is_none());
        let live = desktop_definition(
            wire_definition(NativeLiveProtocol::OpenAiRealtime),
            false,
            false,
        );
        assert_eq!(live.parameters["required"], json!(["action", "frame"]));
    }

    #[test]
    fn fast_direct_guidance_can_point_but_not_click_or_edit() {
        let request = ("spoken".to_owned(), "请用箭头指向这个按钮".to_owned());
        let mut floor = Floor::default();
        floor.start();
        for action in [
            "click",
            "press",
            "type",
            "move",
            "scroll",
            "drag",
            "open_app",
            "switch_app",
        ] {
            assert!(
                !floor.authorize_action(Some(&request), &json!({"action": action})),
                "{action}"
            );
        }
        assert!(floor.authorize_action(Some(&request), &json!({"action":"highlight"})));
        assert!(!floor.authorize_action(Some(&request), &json!({"action":"highlight"})));
        floor.start();
        floor.typed = true;
        assert!(!floor.authorize_action(Some(&request), &json!({"action":"click"})));
        assert!(floor.authorize_action(Some(&request), &json!({"action":"look"})));
    }

    #[test]
    fn partial_deltas_do_not_extend_the_edit_deadline_or_authorize_unfinished_input() {
        let mut f = Floor::default();
        f.start();
        f.input_id = Some("item".into());
        let mut events = std::collections::VecDeque::new();
        let mut out = vec![];
        let edit = NativeEvent::ToolCall {
            id: "edit".into(),
            name: "computer_use".into(),
            args: json!({"action":"type","text":"周四"}),
        };
        f.event(edit, &Value::Null, true, false, &mut events, &mut out);
        let at = Instant::now() - Duration::from_millis(1600);
        f.pending.as_mut().unwrap().0 = at;
        let entry = |id: &str, text: &str, complete| NativeEvent::Entry {
            id: id.into(),
            role: "user",
            text: text.into(),
            append: false,
            complete,
        };
        f.event(
            entry("item", "改成周", false),
            &Value::Null,
            true,
            true,
            &mut events,
            &mut out,
        );
        f.event(
            entry("old", "改成周四", true),
            &Value::Null,
            true,
            true,
            &mut events,
            &mut out,
        );
        assert!(events.is_empty());
        assert_eq!(
            f.expired_call(),
            Some(("edit".into(), "computer_use".into()))
        );
        assert!(matches!(
            f.event(
                entry("item", "", true),
                &Value::Null,
                true,
                true,
                &mut events,
                &mut out
            ),
            Some(NativeEvent::Entry {
                append: true,
                complete: true,
                ..
            })
        ));
        assert!(events.is_empty());
    }

    #[test]
    fn omni_follow_up_field_name_is_only_an_alias_for_a_valid_single_press() {
        let protocol = NativeLiveProtocol::QwenRealtime;
        for key in ["ctrl+w", "ctrl+shift+t", "ctrl+tab", "ctrl+shift+tab"] {
            let mut raw = json!({"action":"key_sequence","key_sequence":key});
            assert!(canonical_args(protocol, raw.clone()).is_none());
            SentView::One(334).bind(&mut raw);
            assert_eq!(
                canonical_args(protocol, raw.clone()),
                Some(json!({"action":"press","key_sequence":key,"frame":334}))
            );
            assert!(canonical_args(NativeLiveProtocol::OpenAiRealtime, raw.clone()).is_none());
            for (field, value) in [
                ("text", json!("extra")),
                ("submit", json!(true)),
                ("key_sequence", json!("ctrl+w,ctrl+w")),
                ("target", json!({"kind":"window"})),
            ] {
                let mut mixed = raw.clone();
                mixed[field] = value;
                assert!(canonical_args(protocol, mixed).is_none());
            }
        }
    }

    #[test]
    fn omni_missing_frame_only_binds_the_single_image_in_the_committed_request() {
        let mut sent = SentView::default();
        let mut args = json!({"action":"press","key_sequence":"ctrl+shift+t"});
        sent.bind(&mut args);
        assert!(args.get("frame").is_none());
        sent.record(Some(91));
        sent.record(Some(91));
        sent.bind(&mut args);
        assert_eq!(args["frame"], 91);
        let mut click = json!({"action":"click","point":[583,69]});
        sent.bind(&mut click);
        assert_eq!(
            canonical_args(NativeLiveProtocol::QwenRealtime, click),
            Some(json!({"action":"click","x":583,"y":69,"frame":91}))
        );
        args["frame"] = json!(90);
        sent.bind(&mut args);
        assert_eq!(args["frame"], 90);
        sent.record(Some(92));
        args.as_object_mut().unwrap().remove("frame");
        sent.bind(&mut args);
        assert!(args.get("frame").is_none());
        let mut unnumbered = SentView::default();
        unnumbered.record(None);
        unnumbered.record(Some(93));
        unnumbered.bind(&mut args);
        assert!(args.get("frame").is_none());
    }

    #[test]
    fn qwen_accepts_absolute_views_but_rejects_legacy_launch_arguments() {
        let qwen = NativeLiveProtocol::QwenRealtime;
        let tool = desktop_definition(wire_definition(qwen), false, false);
        assert_eq!(tool.parameters["required"], json!(["action", "frame"]));
        assert!(tool.description.contains("center point as [x,y]"));
        assert!(!tool.parameters.to_string().contains("open_app"));
        for provider in [
            qwen,
            NativeLiveProtocol::OpenAiRealtime,
            NativeLiveProtocol::GeminiLive,
        ] {
            assert_eq!(
                canonical_args(
                    provider,
                    json!({"action":"press","key_sequence":"Alt + Tab","frame":19})
                ),
                Some(json!({"action":"press","key_sequence":"alt+tab","frame":19}))
            );
        }
        for surface in ["desktop", "active", "pointer"] {
            let view = json!({"action":"look","view":surface});
            assert_eq!(canonical_args(qwen, view.clone()), Some(view));
        }
        assert!(canonical_args(
            qwen,
            json!({"action":"look","view":"aim","point":[100,100]})
        )
        .is_none());
        assert_eq!(
            canonical_args(
                qwen,
                json!({"action":"look","view":"aim","frame":74,"point":[100,100]})
            ),
            Some(json!({"action":"look","view":"aim","frame":74,"x":100,"y":100}))
        );
        assert!(canonical_args(qwen, json!({"action":"look","view":"detail"})).is_none());
        assert_eq!(
            canonical_args(
                qwen,
                json!({"action":"open_app","app":"微信","point":[0,0],"frame":304,"more":true,"submit":false,"intent":null})
            ),
            None
        );
    }

    #[test]
    fn an_unfinished_draft_can_wait_then_ask_without_a_failure_banner() {
        let mut f = Floor::default();
        f.start();
        for fragment in ["[", "[WA", "[WAIT]"] {
            f.reply = fragment.into();
            assert!(f.answer(Some("我们之后…")).is_none());
        }
        assert_eq!(f.finished(Some("我们之后…")), None);
        f.start();
        f.reply = "之后想补充什么？".into();
        assert_eq!(f.finished(Some("改成收到，之后…")), None);
        assert_eq!(f.answer(Some("改成收到，之后…")), Some("之后想补充什么？"));
        f.start();
        assert!(f.authorize(Some(&("next".into(), "我们也希望尽快推进".into()))));
        assert!(!f.authorize(Some(&("same".into(), "再来".into()))));
    }

    #[test]
    fn draft_calls_wait_for_final_words_and_interruption_forgets_the_queued_edit() {
        let mut f = Floor::default();
        let mut events = std::collections::VecDeque::new();
        let mut outbound = vec![];
        let edit = || NativeEvent::ToolCall {
            id: "draft".into(),
            name: "computer_use".into(),
            args: json!({"action":"type","text":"周四","intent":"revise","frame":11}),
        };
        let complete = || NativeEvent::Entry {
            id: "current".into(),
            role: "user",
            text: "改成周四".into(),
            append: false,
            complete: true,
        };
        f.start();
        f.input_id = Some("current".into());
        assert!(f
            .event(edit(), &Value::Null, true, true, &mut events, &mut outbound)
            .is_none());
        assert!(f.pending.is_some());
        f.revoke();
        assert!(f.pending.is_none());
        f.start();
        f.input_id = Some("current".into());
        assert!(f
            .event(edit(), &Value::Null, true, true, &mut events, &mut outbound)
            .is_none());
        f.event(
            complete(),
            &Value::Null,
            true,
            true,
            &mut events,
            &mut outbound,
        );
        let call = events.pop_front().unwrap();
        assert!(matches!(
            f.event(call, &Value::Null, true, true, &mut events, &mut outbound),
            Some(NativeEvent::ToolCall { .. })
        ));
        assert!(events.is_empty());
    }
    #[test]
    fn only_the_model_selects_an_action_for_the_current_utterance() {
        let mut f = Floor::default();
        f.start();
        assert!(!f.authorize(None));
        assert!(!f.authorize(Some(&("a".into(), "小王你帮我打开日历".into()))));
        assert!(f.authorize(Some(&("b".into(), "关掉它".into()))));
        assert!(!f.authorize(Some(&("b".into(), "关掉它".into()))));
    }

    #[test]
    fn command_feedback_distinguishes_unhandled_speech_and_side_conversation() {
        let mut f = Floor::default();
        f.start();
        assert!(!f.recognized("小李，点一下设置"));
        assert_eq!(f.finished(Some("小李，点一下设置")), None);
        f.start();
        assert!(f.recognized("你帮我打开设置"));
        assert!(!f.recognized("你帮我打开设置。"));
        assert_eq!(
            f.finished(Some("你帮我打开设置。")),
            Some(SpeechStatus::NoAction)
        );
        assert_eq!(f.finished(Some("你帮我打开设置。")), None);
        f.start();
        f.reply = "你指的是哪个设置？".into();
        assert_eq!(f.answer(Some("你帮我打开设置")), Some("你指的是哪个设置？"));
        assert_eq!(f.finished(Some("你帮我打开设置")), None);
        f.start();
        assert!(!f.can_act("小王你选第二个"));
        assert!(f.authorize(Some(&("choice".into(), "第二个".into()))));
        f.start();
        assert!(!f.can_act("第二个"));
    }

    #[test]
    fn quiet_actions_never_flash_partial_receipts_but_keep_questions_and_blockers() {
        for typed in [false, true] {
            let mut f = Floor::default();
            if typed {
                f.typed()
            } else {
                f.start()
            }
            assert!(!f.can_display("打开浏览器", true, false));
            assert!(!f.can_display("打开浏览器", false, true));
            for text in [
                "已打开浏览器。",
                "好的。",
                "我再试一次",
                "I opened the browser.",
                "Failed, retrying",
            ] {
                f.reply = text.into();
                assert!(f.answer(Some("打开浏览器")).is_none(), "{text}");
                assert!(f.finished(Some("打开浏览器")).is_none());
            }
            f.reply = "[REPLY] 需要你先登录。".into();
            assert_eq!(f.answer(Some("打开浏览器")), Some("需要你先登录。"));
            assert!(f.answer(Some("打开浏览器")).is_none());
            assert!(f.can_display("现在是什么页面？", true, false));
        }
    }

    #[test]
    fn explains_and_summarizes_without_inventing_action_receipts() {
        let mut f = Floor::default();
        for (words, text) in [
            ("帮我总结一下当前页面", "页面列出了三个选项。"),
            ("翻译这段报错", "缺少文件。"),
            ("读一下这封邮件重点", "周四前提交。"),
            ("算一下这几行总价", "总计 45 元。"),
            ("点击提交", "当前页面没有提交按钮。"),
            ("打开设置", "请先解锁屏幕。"),
        ] {
            f.start();
            f.reply = format!("[REPLY] {text}");
            assert_eq!(f.finished(Some(words)), None);
            assert_eq!(f.answer(Some(words)), Some(text));
            assert!(f.answer(Some(words)).is_none());
        }
        f.start();
        f.reply = "已点击发送".into();
        assert!(f.answer(Some("点一下发送")).is_none());
        assert!(f.answer(Some("小王，你帮我点击发送")).is_none());
    }

    #[test]
    fn selectors_need_a_recent_effect_or_clarification_and_stop_clears_both() {
        let mut f = Floor::default();
        f.start();
        assert!(!f.can_act("右上角"));
        f.completed_action();
        f.start();
        for followup in ["第一个", "第二个", "左边那个", "右上角"] {
            assert!(f.can_act(followup));
        }
        assert!(!f.can_act("好"));
        f.start();
        assert!(!f.can_act("第一个"));
        f.completed_action();
        f.revoke();
        f.start();
        assert!(!f.can_act("第一个"));
        f.last_effect = Some(Instant::now() - Duration::from_secs(46));
        f.start();
        assert!(!f.can_act("左边那个"));
    }

    #[test]
    fn malformed_proposals_are_bounded_and_do_not_consume_authority() {
        let mut f = Floor::default();
        f.start();
        assert!(!f.sequence.accepts("computer_use", &Value::Null));
        for bad in [
            json!({}),
            json!({"action":"click","frame":1,"x":20}),
            json!({"action":"press","frame":1,"key_sequence":"not-a-key"}),
            json!({"action":"click","x":8,"y":250,"frame":20,"modifiers":["ctrl","ctrl"]}),
        ] {
            assert!(canonical_args(NativeLiveProtocol::OpenAiRealtime, bad).is_none());
        }
        assert!(f.repair_proposal(Some("点击设置")));
        assert!(f.repair_proposal(Some("点击设置")));
        assert!(!f.repair_proposal(Some("点击设置")));
        assert!(f.authorize(Some(&("a".into(), "点击设置".into()))));
        assert!(!f.repair_proposal(Some("点击设置")));
    }

    #[test]
    fn omni_uses_one_point_and_rejects_conflicting_or_partial_coordinates() {
        let protocol = NativeLiveProtocol::QwenRealtime;
        let schema = wire_definition(protocol);
        for mut args in [
            json!({"action":"press","frame":321,"key_sequence":"tab"}),
            json!({"action":"type","frame":321,"text":"搜索"}),
        ] {
            let expected = args.clone();
            args["point"] = json!([420, 860]);
            assert_eq!(canonical_args(protocol, args), Some(expected));
        }
        assert_eq!(
            schema.parameters["required"],
            json!(["action", "frame", "point"])
        );
        assert_eq!(
            canonical_args(
                protocol,
                json!({"frame":412,"action":"click","point":[0,1000]})
            ),
            Some(json!({"frame":412,"action":"click","x":0,"y":1000}))
        );
        for args in [
            json!({"point":[3,4],"x":3}),
            json!({"point":[5]}),
            json!({"point":[6,1001]}),
            json!({"point":[3,4],"action":"type"}),
        ] {
            assert!(canonical_args(protocol, args).is_none());
        }
    }

    #[test]
    fn fast_caption_waits_for_plan_end_and_keeps_longer_history_separate() {
        #[derive(Default)]
        struct Replies {
            saved: std::sync::Mutex<String>,
            shown: std::sync::Mutex<Vec<String>>,
        }
        #[async_trait::async_trait]
        impl LiveToolBridge for Replies {
            fn definitions(&self) -> Vec<ToolDefinition> {
                vec![]
            }
            async fn execute(&self, _: &str, _: &str, _: Value) -> Result<String, String> {
                unreachable!()
            }
            fn remember_panel_answer(&self, _: &str, _: &str, answer: &str) {
                *self.saved.lock().unwrap() = answer.to_owned();
            }
            fn fast_answer(&self, text: &str) {
                self.shown.lock().unwrap().push(text.to_owned());
            }
        }
        let host = Replies::default();
        let mut f = Floor::default();
        f.typed();
        let mut send = |text: &str| {
            f.event(
                NativeEvent::Entry {
                    id: "output".into(),
                    role: "assistant",
                    text: text.into(),
                    append: true,
                    complete: false,
                },
                &Value::Null,
                true,
                true,
                &mut Default::default(),
                &mut vec![],
            );
            f.emit_answer(&host, "current", "请简要说明结果");
        };
        send("[REPLY] <propo");
        send(&format!("sed_plan>{}", "步骤".repeat(270)));
        assert!(host.shown.lock().unwrap().is_empty());
        send("</proposed_plan>文件已打开。尚未发送。");
        send("第三句保留在对话里。");
        assert_eq!(
            host.shown.lock().unwrap().as_slice(),
            &["文件已打开。尚未发送。"]
        );
        assert_eq!(
            *host.saved.lock().unwrap(),
            "文件已打开。尚未发送。第三句保留在对话里。"
        );
    }

    #[test]
    fn only_the_current_question_can_render_a_reply() {
        let mut f = Floor::default();
        f.start();
        let mut events = Default::default();
        let mut send = |floor: &mut Floor, text: &str, append: bool| {
            assert!(floor
                .event(
                    NativeEvent::Entry {
                        id: "out".into(),
                        role: "assistant",
                        text: text.into(),
                        append,
                        complete: !append
                    },
                    &Value::Null,
                    true,
                    true,
                    &mut events,
                    &mut vec![]
                )
                .is_none());
        };
        send(&mut f, "右上", true);
        assert!(f.answer(None).is_none());
        assert!(f.answer(Some("小王你知道在哪吗")).is_none());
        assert_eq!(f.answer(Some("设置在哪儿")), Some("右上"));
        send(&mut f, "角", true);
        assert_eq!(f.answer(Some("设置在哪儿")), Some("右上角"));
        send(&mut f, "右上角", false);
        assert!(f.answer(Some("设置在哪儿")).is_none());
        f.start();
        assert!(f.answer(Some("这是什么")).is_none());
        f.revoke();
        send(&mut f, "迟到的文本", true);
        assert!(f.answer(Some("这是什么")).is_none());
        f.typed();
        send(&mut f, "Preferences", false);
        assert_eq!(f.answer(Some("Where are settings?")), Some("Preferences"));
    }

    fn push(f: &mut Floor, ms: usize, voice: bool, executing: bool) -> AudioEdge {
        let pcm = if voice {
            super::super::speech_gate::voice(16000, ms)
        } else {
            vec![0; ms * 32]
        };
        f.audio(&pcm, 16000, executing, false)
    }

    #[test]
    fn fast_voice_continuous_motor_after_a_word_still_seals_once_and_allows_next_stop() {
        for rate in [16000, 24000] {
            let mut floor = Floor::default();
            let voiced = super::super::speech_gate::voice(rate, 120);
            let hum = super::super::speech_gate::motor(rate, 1100, 180.);
            assert!(floor.audio(&voiced, rate, false, true).begin);
            let mut ends = 0;
            for chunk in hum.chunks((rate / 50) as usize * 2) {
                let edge = floor.audio(chunk, rate, true, true);
                assert!(!edge.begin && !edge.interrupt);
                ends += usize::from(edge.end);
            }
            assert_eq!(ends, 1);
            assert!(!floor.open);
            let next = floor.audio(&voiced, rate, true, true);
            assert!(next.begin && next.interrupt);
        }
    }
    #[test]
    fn manual_speech_keeps_a_comma_and_commits_once_then_allows_the_next_command() {
        let mut floor = Floor::default();
        let push = |f: &mut Floor, ms: usize, level: u8| {
            let pcm = if level == 0 {
                vec![0; ms * 32]
            } else {
                super::super::speech_gate::voice(16000, ms)
            };
            f.audio(&pcm, 16000, false, true)
        };
        assert!(push(&mut floor, 1600, 8).begin);
        push(&mut floor, 450, 0);
        assert!(!floor.take_commit());
        assert!(!push(&mut floor, 1200, 8).interrupt);
        push(&mut floor, 530, 0);
        assert!(floor.take_commit());
        assert!(!floor.take_commit());
        assert!(push(&mut floor, 60, 8).interrupt);
    }
    #[test]
    fn only_live_speech_can_authorize_once_and_barge_in_revokes() {
        let mut f = Floor::default();
        let user = ("1".into(), "Click Calendar".into());
        assert!(!f.authorize(Some(&user)));
        assert!(push(&mut f, 640, true, false).begin);
        assert!(!f.authorize(None));
        push(&mut f, 220, false, false);
        assert!(f.take_commit());
        assert!(!f.take_commit());
        assert!(f.authorize(Some(&user)));
        assert!(!f.authorize(Some(&user)));
        assert!(push(&mut f, 50, true, true).interrupt);
        assert!(!f.authorize(Some(&("2".into(), "停止。".into()))));
        assert!(!f.authorize(Some(&user)));
    }
    #[test]
    fn no_split_in_a_word_or_action_from_a_continuation() {
        let mut f = Floor::default();
        push(&mut f, 3000, true, false);
        push(&mut f, 100, false, false);
        assert!(!f.take_commit());
        push(&mut f, 130, false, false);
        assert!(f.take_commit());
        assert!(!push(&mut f, 80, true, false).interrupt);
        push(&mut f, 600, false, false);
        assert!(push(&mut f, 80, true, false).interrupt);
    }
}
