//! Classify only failures from preparing the current frame. Once any part
//! entered the input adapter, finish_attempt owns the uncertain receipt.
use super::{control_session, invalid, CoreError, ToolResult, ToolSideEffect};
use serde_json::json;

const OCCLUDED: &str =
    "Another window or overlay owns the approved input point; no pointer input was sent.";
const MISSING: &str = "No live window owns the approved input point; refusing pointer input.";

#[derive(Clone, Copy)]
pub(super) enum PointFailure {
    Occluded,
    Missing,
    ReceiverChanged,
}

pub(super) fn no_click(call: &str, reason: PointFailure) -> ToolResult {
    let reason = match reason {
        PointFailure::Occluded => "point_occluded",
        PointFailure::Missing => "point_missing",
        PointFailure::ReceiverChanged => "receiver_changed",
    };
    let mut result = crate::tools::structured_tool_error_result_with_side_effect(
        call,
        "computer_observation_stale",
        control_session::STALE_VIEW,
        json!({"tool":"computer_use","recovery":"Observe a fresh frame and verify the visible receiver. Do not replay the click at the old coordinates."}),
        false,
        ToolSideEffect::NotStarted,
        None,
    );
    if let Some(meta) = result.artifacts.as_mut() {
        meta["data"] = json!({
            "status":"stale_no_input","reason":reason,
            "evidence":control_session::evidence("stale_no_input",false,false)
        });
    }
    result
}

pub(super) fn failed(
    call: &str,
    first_click: bool,
    attempted: bool,
    error: String,
) -> Result<ToolResult, CoreError> {
    if attempted {
        return Err(invalid(
            "Earlier input was delivered. A later step failed its target check. Do not replay.",
        ));
    }
    // Fast Desktop currently exposes CoreError as a display string. Match
    // whole host diagnostics, never a fragment of a permission or OS error.
    if first_click {
        match error.strip_prefix("Invalid input: ").unwrap_or(&error) {
            OCCLUDED => return Ok(no_click(call, PointFailure::Occluded)),
            MISSING => return Ok(no_click(call, PointFailure::Missing)),
            _ => {}
        }
    }
    if matches!(
        error.as_str(),
        "The desktop changed. Wait for a fresh frame before acting."
            | "Expired or unknown visual frame"
    ) {
        return Err(invalid(control_session::STALE_VIEW));
    }
    Err(invalid(error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::nexa_desktop::{finish_attempt, BACKEND};

    #[test]
    fn fast_click_point_refusal_before_dispatch_survives_registry_projection() {
        for (cause, reason) in [(OCCLUDED, "point_occluded"), (MISSING, "point_missing")] {
            let refusal = failed("step", true, false, invalid(cause).to_string());
            let result = crate::tools::normalize_tool_execution_result(
                "step",
                BACKEND,
                || json!({}),
                finish_attempt("step", false, refusal),
            );
            assert!(result.is_error);
            let meta = result.artifacts.unwrap();
            assert_eq!(meta["code"], "computer_observation_stale");
            assert_eq!(meta["sideEffect"], "not_started");
            assert_eq!(meta["retryable"], false);
            assert_eq!(meta["data"]["reason"], reason);
            assert_eq!(meta["data"]["status"], "stale_no_input");
            assert_eq!(meta["data"]["evidence"]["delivery"], "not_sent");
            assert_eq!(meta["data"]["evidence"]["uncertain"], false);
            assert!(meta.get("pointerDispatch").is_none());
            assert!(meta["data"].get("frame").is_none());
        }
    }

    #[test]
    fn fast_click_preflight_never_downgrades_prior_input_or_unrelated_errors() {
        for cause in [OCCLUDED, MISSING] {
            let err = invalid(cause).to_string();
            assert!(failed("step", false, false, err.clone()).is_err());
            let prior = failed("step", true, true, err);
            let result = finish_attempt("step", true, prior).unwrap();
            let meta = result.artifacts.unwrap();
            assert_eq!(meta["code"], "computer_action_uncertain");
            assert_eq!(meta["sideEffect"], "may_have_occurred");
        }
        for cause in [
            format!("prefix {OCCLUDED}"),
            format!("{MISSING} Additional context."),
            "Invalid input: A protected control is visible.".into(),
            "User input changed during preparation.".into(),
            "Invalid desktop point".into(),
            "Desktop preparation interrupted.".into(),
        ] {
            let error = failed("step", true, false, cause);
            assert!(finish_attempt("step", false, error).is_err());
        }
    }
}
