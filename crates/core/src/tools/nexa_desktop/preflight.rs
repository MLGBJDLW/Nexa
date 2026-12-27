//! Classify only failures from preparing the current frame. Once any part
//! entered the input adapter, finish_attempt owns the uncertain receipt.
use super::{control_session, invalid, CoreError, ToolResult, ToolSideEffect};
use serde_json::json;

const OCCLUDED: &str =
    "Another window or overlay owns the approved input point; no pointer input was sent.";
const MISSING: &str = "No live window owns the approved input point; refusing pointer input.";
const ELEVATED: &str = "An elevated window blocks input. Select a normal window.";
const UNVERIFIED: &str = "Cannot verify Windows input integrity. No input was sent.";
const INACCESSIBLE: &str = "Cannot verify the target process for input.";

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
    let reason = error.trim_start_matches("Invalid input: ");
    let refusal = match reason {
        ELEVATED => Some(("desktop_target_elevated", "Windows protects this higher-privilege window. No input was sent. Take over or reopen the target with ordinary permissions.")),
        UNVERIFIED | INACCESSIBLE => Some(("desktop_integrity_unavailable", "Windows could not verify the target's permissions. No input was sent. Take over and check the target.")),
        "The target is protected. No input was sent." => Some(("desktop_target_protected", "The target is protected. No input was sent. Take over to continue.")),
        "User input took over after the frame was sampled." | "User input changed during preparation." => Some(("computer_user_takeover", "Physical input changed. No input was sent. Control returned to the user.")),
        _ => None,
    };
    if let Some((code, message)) = refusal {
        let mut result = crate::tools::structured_tool_error_result_with_side_effect(
            call,
            code,
            message,
            json!({"tool":"computer_use","recovery":"Stop. Wait for a new user request."}),
            false,
            ToolSideEffect::NotStarted,
            None,
        );
        if let Some(meta) = &mut result.artifacts {
            meta["data"] = json!({"status":"input_withheld","inputFailure":code,
                "evidence":control_session::evidence(control_session::DESKTOP_BLOCKED,false,false)});
        }
        return Ok(result);
    }
    if first_click {
        match reason {
            OCCLUDED => return Ok(no_click(call, PointFailure::Occluded)),
            MISSING => return Ok(no_click(call, PointFailure::Missing)),
            _ => {}
        }
    }
    if matches!(
        reason,
        control_session::STALE_VIEW
            | "Keyboard focus left the observed desktop window."
            | "Another window owns the active menu. Observe again."
            | "Mouse capture is active. Wait for release and observe again."
    ) {
        return Err(invalid(control_session::STALE_VIEW));
    }
    Err(invalid(reason))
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
            "Invalid desktop point".into(),
            "Desktop preparation interrupted.".into(),
        ] {
            let error = failed("step", true, false, cause);
            assert!(finish_attempt("step", false, error).is_err());
        }
    }

    #[test]
    fn fast_desktop_preflight_separates_stale_evidence_from_integrity_and_takeover() {
        for (cause, code) in [
            (control_session::STALE_VIEW, "computer_observation_stale"),
            (ELEVATED, "desktop_target_elevated"),
            (UNVERIFIED, "desktop_integrity_unavailable"),
            (INACCESSIBLE, "desktop_integrity_unavailable"),
            (
                "The target is protected. No input was sent.",
                "desktop_target_protected",
            ),
            (
                "User input changed during preparation.",
                "computer_user_takeover",
            ),
        ] {
            let error = format!("Invalid input: Invalid input: {cause}");
            for attempted in [false, true] {
                let outcome = failed("step", true, attempted, error.clone());
                let meta = finish_attempt("step", attempted, outcome)
                    .unwrap()
                    .artifacts
                    .unwrap();
                assert_eq!(
                    control_session::desktop_refusal(&meta),
                    !attempted && code.starts_with("desktop_")
                );
                if attempted {
                    assert_eq!(meta["code"], "computer_action_uncertain");
                    assert_eq!(meta["sideEffect"], "may_have_occurred");
                } else {
                    assert_eq!(meta["code"], code);
                    assert_eq!(meta["sideEffect"], "not_started");
                    assert_eq!(meta["retryable"], cause == control_session::STALE_VIEW);
                    assert!(!meta["message"].as_str().unwrap().contains("Invalid input:"));
                }
            }
        }
    }
}
