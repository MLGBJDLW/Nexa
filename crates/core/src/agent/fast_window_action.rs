//! Single-sample declaration for an already observed native window.
//! Preserve the host schema for approval and execution.
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PointUnits {
    #[default]
    Pixels,
    Normalized1000,
}

impl PointUnits {
    pub(super) fn for_route(provider: Option<crate::llm::ProviderType>, model: &str) -> Self {
        // Select the convention before sampling, never infer it from the
        // magnitude of a coordinate or retry an input in a different unit.
        if super::deepseek_grounding::uses_grid(provider, model) {
            return Self::Normalized1000;
        }
        match (provider, model) {
            (Some(crate::llm::ProviderType::Google), "gemini-3.5-flash-lite") => {
                Self::Normalized1000
            }
            _ => Self::Pixels,
        }
    }
}

pub(super) fn declaration(
    token: &str,
    parameters: &Value,
    units: PointUnits,
) -> Option<(String, Value)> {
    let actions: Vec<&str> = parameters["oneOf"]
        .as_array()?
        .iter()
        .filter(|v| v["properties"]["target"]["properties"]["kind"]["const"] == "window")
        .filter_map(|v| v["properties"]["action"]["enum"].as_array())
        .flatten()
        .filter_map(Value::as_str)
        .filter(|s| {
            matches!(
                *s,
                "click"
                    | "move"
                    | "highlight"
                    | "type"
                    | "press"
                    | "drag"
                    | "scroll"
                    | "observe"
                    | "list_windows"
            )
        })
        .collect();
    if !actions.contains(&"click") {
        return None;
    }
    let mut fields = json!({
        "control":{"type":"string","enum":[token]},
        "action":{"type":"string","enum":actions},
        "x":{"type":"number"},"y":{"type":"number"},
        "to_x":{"type":"number"},"to_y":{"type":"number"},
        "scroll_y":{"type":"integer","minimum":-20,"maximum":20},"scroll_x":{"type":"integer","minimum":-20,"maximum":20},
        "button":{"type":"string"},"click_count":{"type":"integer"},
        "modifiers":{"type":"array","items":{"type":"string"}},
        "text":{"type":"string"},"key_sequence":{"type":"string"},
        "highlight_style":{"type":"string"},"guide_label":{"type":"string"},
        "include_elements":{"type":"boolean"}
    });
    fields
        .as_object_mut()?
        .retain(|k, _| k == "control" || parameters["properties"].get(k).is_some());
    let coords = match units {
        PointUnits::Pixels=>"Use image pixels x,y and drag destination to_x,to_y.",
        PointUnits::Normalized1000=>"Return x,y and drag destination to_x,to_y normalized from 0 to 1000. Left/top is 0, right/bottom is 1000. Never use absolute pixels.",
    };
    Some((format!("Act once on this window. Copy control={token} exactly. Emit only relevant fields. {coords} Wheel steps from -20 to 20, not pixels. Use scroll_y=3 for a small scroll down. Type into the focused editor or press one key_sequence. Use observe for a fresh view, include_elements for UIA, list_windows to switch."),
        json!({"type":"object","properties":fields,"required":["action","control"],"additionalProperties":false})))
}

// Parse the original stream sample before binding. Unknown or duplicate
// fields, conflicting targets and stale IDs can never become an input.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ImageAction {
    action: String,
    control: String,
    x: Option<f64>,
    y: Option<f64>,
    to_x: Option<f64>,
    to_y: Option<f64>,
    scroll_x: Option<i32>,
    scroll_y: Option<i32>,
    button: Option<String>,
    click_count: Option<u8>,
    modifiers: Option<Vec<String>>,
    text: Option<String>,
    key_sequence: Option<String>,
    highlight_style: Option<String>,
    guide_label: Option<String>,
    include_elements: Option<bool>,
}

pub(crate) fn bind(
    raw: &str,
    token: &str,
    target: &Value,
    observation: &str,
    units: PointUnits,
) -> Option<String> {
    let a: ImageAction = serde_json::from_str(raw).ok()?;
    if a.control != token || target["kind"] != "window" {
        return None;
    }
    let mut args = serde_json::from_str::<Value>(raw).ok()?;
    args.as_object_mut()?.remove("control");
    if a.action == "list_windows" {
        return (args.as_object()?.len() == 1)
            .then(|| json!({"action":"list_windows","target":{"kind":"window"}}).to_string());
    }
    args["target"] = target.clone();
    args["observation_id"] = json!(observation);
    let point = matches!(
        a.action.as_str(),
        "click" | "move" | "highlight" | "scroll" | "drag"
    );
    if !point && !matches!(a.action.as_str(), "type" | "press" | "observe") {
        return None;
    }
    let drag = a.action == "drag";
    let scroll = a.action == "scroll";
    if point != a.x.is_some()
        || point != a.y.is_some()
        || drag != a.to_x.is_some()
        || drag != a.to_y.is_some()
        || [a.x, a.y, a.to_x, a.to_y]
            .into_iter()
            .flatten()
            .any(|n| !n.is_finite() || n < 0. || (units == PointUnits::Normalized1000 && n > 1000.))
        || (a.action != "click" && (a.button.is_some() || a.click_count.is_some()))
        || (!matches!(a.action.as_str(), "click" | "drag") && a.modifiers.is_some())
        || (a.action != "highlight" && (a.highlight_style.is_some() || a.guide_label.is_some()))
        || (a.action == "type") != a.text.is_some()
        || (a.action == "press") != a.key_sequence.is_some()
        || (a.action != "observe" && a.include_elements.is_some())
        || scroll != (a.scroll_x.is_some() || a.scroll_y.is_some())
        || [a.scroll_x, a.scroll_y]
            .into_iter()
            .flatten()
            .any(|n| !(-20..=20).contains(&n))
    {
        return None;
    }
    if point {
        args["coordinate_space"] = json!(match units {
            PointUnits::Pixels => "captured_image_pixels",
            PointUnits::Normalized1000 => "normalized_0_1000",
        });
    }
    Some(args.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_computer_use_binds_model_units_before_sampling() {
        let units = PointUnits::for_route(
            Some(crate::llm::ProviderType::Google),
            "gemini-3.5-flash-lite",
        );
        assert_eq!(units, PointUnits::Normalized1000);
        assert_eq!(
            PointUnits::for_route(Some(crate::llm::ProviderType::DeepSeek), "deepseek-flash"),
            PointUnits::Normalized1000
        );
        assert_eq!(
            PointUnits::for_route(Some(crate::llm::ProviderType::DeepSeek), "deepseek-v4-pro"),
            PointUnits::Pixels
        );
        assert_eq!(
            PointUnits::for_route(Some(crate::llm::ProviderType::Google), "gemini-4-argon"),
            PointUnits::Pixels
        );
        let target = json!({"kind":"window","window_id":92});
        let call = |x| json!({"control":"A","action":"click","x":x,"y":456}).to_string();
        let args: Value =
            serde_json::from_str(&bind(&call(984), "A", &target, "obs", units).unwrap()).unwrap();
        assert_eq!(args["coordinate_space"], "normalized_0_1000");
        assert!(bind(&call(1001), "A", &target, "obs", units).is_none());
        assert!(bind(&call(1001), "A", &target, "obs", PointUnits::Pixels).is_some());
    }
}
