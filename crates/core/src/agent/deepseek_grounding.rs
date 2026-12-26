//! The wire contract must be fixed before sampling. On non-square images a
//! plausible grid value can also be a plausible pixel. Never guess or retry.
use crate::llm::{ProviderType, ToolCallRequest, ToolDefinition};
use crate::tools::unified_control::TOOL_NAME;
use serde_json::{json, Value};

pub(super) fn uses_grid(provider: Option<ProviderType>, model: &str) -> bool {
    let id = model.trim().to_ascii_lowercase();
    let version = id
        .strip_prefix("deepseek-ai/")
        .or_else(|| id.strip_prefix("deepseek/"))
        .unwrap_or(&id);
    // Only the first-party endpoint attests that the historical aliases
    // resolve to the current vision model. A proxy needs a versioned id.
    version == "deepseek-v4.1-flash-1214"
        || (provider == Some(ProviderType::DeepSeek)
            && matches!(
                id.as_str(),
                "deepseek-flash" | "deepseek-v4-flash" | "deepseek-v4-flash-vision-exp"
            ))
}

const GRID: &str = "For native window and browser screenshots use normalized_0_1000 for both endpoints. Measure x left to right and y top to bottom over the entire main image independently. Center (500,500), bottom right (1000,1000). Do not add window origin, scroll, zoom or DPI. Prefer visible control references when available.";
const NUMBERED: &str = "Use the entire numbered image including its header. Each axis ranges from 0 to 1000. Aim at the center of the visible control. Never subtract the header. For a tiny target look with view aim, then reselect in the new frame.";

pub(super) fn describe(tools: &mut [ToolDefinition]) {
    let Some(tool) = tools.iter_mut().find(|t| t.name == TOOL_NAME) else {
        return;
    };
    let fields = &mut tool.parameters["properties"];
    if fields.get("frame").is_some() && fields.get("target").is_none() {
        tool.description.push(' ');
        tool.description.push_str(NUMBERED);
        for name in ["x", "y", "to_x", "to_y"] {
            if let Some(field) = fields.get_mut(name) {
                field["minimum"] = json!(0);
                field["maximum"] = json!(1000);
            }
        }
    } else if let Some(space) = fields.get_mut("coordinate_space") {
        // Keep distinct crop/desktop units and explicit pixels available.
        space["description"]=json!("For screenshot points use normalized_0_1000 (default). Only use detail_pixels for the detail crop or desktop_pixels for the attached desktop overview. Both endpoints share the same units.");
        tool.description = tool
            .description
            .replace(
                "in viewport CSS pixels or the chosen coordinate_space",
                "in normalized_0_1000",
            )
            .replace(
                "in captured_image_pixels or an exact element_id",
                "in normalized_0_1000 or an exact element_id",
            );
        tool.description.push(' ');
        tool.description.push_str(GRID);
    }
}

pub(super) fn bind(call: &ToolCallRequest) -> Option<String> {
    if call.name != TOOL_NAME {
        return None;
    }
    let mut args: Value = serde_json::from_str(&call.arguments).ok()?;
    if !matches!(
        args.pointer("/target/kind")?.as_str()?,
        "window" | "browser"
    ) || !matches!(
        args["action"].as_str()?,
        "click" | "move" | "hover" | "scroll" | "drag" | "highlight"
    ) || [
        "coordinate_space",
        "coordinateSpace",
        "control",
        "element_id",
        "elementId",
        "target_ref",
        "targetRef",
        "end_ref",
        "endRef",
    ]
    .iter()
    .any(|k| args.get(*k).is_some())
        || !(args.get("point").is_some() || (args.get("x").is_some() && args.get("y").is_some()))
    {
        return None;
    }
    // Shape, ranges, observation identity and both drag endpoints remain
    // subject to the ordinary shared tool validator, before any input.
    args["coordinate_space"] = json!("normalized_0_1000");
    Some(args.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::tool_protocol::VerifiedToolCallBatch;
    fn call(args: Value) -> ToolCallRequest {
        ToolCallRequest {
            id: "grid".into(),
            name: TOOL_NAME.into(),
            arguments: args.to_string(),
            thought_signature: None,
        }
    }
    #[test]
    #[cfg(all(windows, feature = "desktop-control"))]
    fn deepseek_grounding_projects_only_the_model_copy_of_the_standard_schema() {
        let registry = crate::tools::default_tool_registry();
        let mut tool = registry.definition(TOOL_NAME).unwrap();
        let original = tool.clone();
        describe(std::slice::from_mut(&mut tool));
        assert!(tool.description.contains(GRID));
        assert!(
            tool.parameters["properties"]["coordinate_space"]["description"]
                .as_str()
                .unwrap()
                .contains("normalized_0_1000")
        );
        assert_eq!(tool.parameters["oneOf"], original.parameters["oneOf"]);
        assert_eq!(
            registry.definition(TOOL_NAME).unwrap().parameters,
            original.parameters
        );
    }

    #[test]
    fn deepseek_grounding_limits_model_detection_to_known_visual_routes() {
        for model in [
            "deepseek-flash",
            "deepseek-v4-flash",
            "deepseek-v4-flash-vision-exp",
        ] {
            assert!(uses_grid(Some(ProviderType::DeepSeek), model));
            assert!(!uses_grid(Some(ProviderType::OpenRouter), model));
        }
        assert!(uses_grid(
            Some(ProviderType::OpenRouter),
            "deepseek-ai/DeepSeek-V4.1-Flash-1214"
        ));
        for model in [
            "deepseek-v4-pro",
            "deepseek-r1",
            "deepseek-v4.1-flash-1017",
            "joe-deepseek",
            "not-deepseek-flash",
        ] {
            assert!(!uses_grid(Some(ProviderType::DeepSeek), model));
        }
    }
    #[test]
    fn deepseek_grounding_binds_drag_before_approval_and_preserves_raw_replay() {
        for kind in ["window", "browser"] {
            let target = if kind == "window" {
                json!({"kind":kind,"window_id":9})
            } else {
                json!({"kind":kind,"session_id":"s","tab_id":"t"})
            };
            let args = json!({"action":"drag","target":target,"observation_id":"o","x":352,"y":334,"to_x":897,"to_y":914});
            let mut batch =
                VerifiedToolCallBatch::seal(vec![call(args.clone())], false, true).unwrap();
            assert!(batch.bind_screen_grid());
            assert_eq!(batch.sampled()[0].arguments, args.to_string());
            let bound: Value = serde_json::from_str(&batch.as_slice()[0].arguments).unwrap();
            assert_eq!(bound["coordinate_space"], "normalized_0_1000");
            assert_eq!(bound["to_y"], 914);
            assert!(!batch.bind_screen_grid());
            let routed = crate::tools::unified_control::route_call(TOOL_NAME, &bound)
                .unwrap()
                .unwrap();
            assert_eq!(
                routed.arguments[if kind == "window" {
                    "coordinate_space"
                } else {
                    "coordinateSpace"
                }],
                "normalized_0_1000"
            );
        }
    }
    #[test]
    fn deepseek_grounding_never_rebinds_explicit_units_refs_phone_or_numbered_frames() {
        for args in [
            json!({"action":"click","frame":123,"x":530,"y":236}),
            json!({"action":"click","target":{"kind":"browser"},"target_ref":"x"}),
            json!({"action":"tap","target":{"kind":"phone"},"x":400,"y":30}),
            json!({"action":"drag","target":{"kind":"window"},"coordinateSpace":"detail_pixels","x":200,"y":75}),
            json!({"action":"click","target":{"kind":"browser"},"point":[1,2],"coordinate_space":"viewport_css_pixels"}),
            json!({"action":"click","target":{"kind":"window"},"x":420,"y":250,"coordinate_space":"captured_image_pixels"}),
        ] {
            assert!(bind(&call(args)).is_none());
        }
        let mut fast = crate::live_analysis::fast_control::desktop_definition(
            crate::live_analysis::fast_control::definition(),
            true,
            true,
        );
        describe(std::slice::from_mut(&mut fast));
        assert!(fast.description.contains(NUMBERED));
        assert_eq!(fast.parameters["properties"]["to_y"]["maximum"], 1000);
        assert!(fast.parameters["properties"]
            .get("coordinate_space")
            .is_none());
    }
}
