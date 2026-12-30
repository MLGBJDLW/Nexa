//! Publish only what the browser search actually delivered. A click can
//! succeed while the value/focus check refuses all keyboard input.
use super::*;
use crate::tools::computer_input::{physical_epoch, InputEpoch};
mod busy;

pub(super) fn record(result: &mut ToolResult, status: &str, typed: bool, submitted: bool) {
    let Some(root) = result.artifacts.as_mut() else {
        return;
    };
    for path in ["/data", "/toolOutput/data"] {
        if let Some(row) = root.pointer_mut(path).filter(|v| v.is_object()) {
            row["searchInput"] = json!(status);
            row["textSent"] = json!(typed);
            row["submitSent"] = json!(submitted);
        }
    }
    if let Some(value) = root.pointer_mut("/toolOutput/llmContent") {
        if let Some(text) = value.as_str() {
            *value = json!(format!(
                "{text}\nPage search: {status}. Typed: {typed}. Submitted: {submitted}."
            ));
        }
    }
}

/// Probe during the existing search settle, before the first screenshot.
/// A verified enabled -> disabled transition can survive a visible repaint
/// (e.g. suggestions replaced by a loading skeleton). Only the original
/// field can extend the wait. Never deliver another input from here.
pub(super) async fn settle_submission(
    ctx: &ToolExecutionContext<'_>,
    camera: &Desktop,
    field: computer_use_tool::FormField,
    epoch: InputEpoch,
    floor: u64,
) -> Result<(), CoreError> {
    let start = Instant::now();
    let first = start + Duration::from_millis(floor);
    let end = start + Duration::from_millis(1000);
    let stop = computer_use_tool::desktop_session_stop_token(ctx.conversation_id, ctx.turn_id);
    let interrupted = || invalid("Search interrupted after Enter. Do not submit again.");
    let mut initial = true;
    settle(ctx, floor.saturating_sub(90)).await?;
    loop {
        if stopped(ctx) || physical_epoch() != epoch {
            return Err(interrupted());
        }
        let deadline = if initial {
            first
        } else {
            end.min(Instant::now() + Duration::from_millis(90))
        };
        let busy = tokio::select! {
            biased;
            _ = stop.cancelled() => return Err(interrupted()),
            _ = ctx.cancel_token.unwrap_or(&stop).cancelled() => return Err(interrupted()),
            state = camera.submitted_search_busy(field, epoch, ctx.db, deadline) => state,
        };
        if initial {
            initial = false;
            settle(
                ctx,
                first
                    .saturating_duration_since(Instant::now())
                    .as_nanos()
                    .div_ceil(1_000_000) as u64,
            )
            .await?;
        }
        if stopped(ctx) || physical_epoch() != epoch {
            return Err(interrupted());
        }
        let Some(ms) = busy::next_poll(busy, end.saturating_duration_since(Instant::now())) else {
            return Ok(());
        };
        settle(ctx, ms).await?;
    }
}

pub(super) fn known_click(source: u64, target: u64, pointer: &Value, meta: &Value) -> bool {
    source > 0
        && target > source
        && meta["frame"] == target
        && meta["baselineFrame"] == source
        && meta["sameReceiver"] == true
        && meta["inputEpochMatched"] == true
        && meta["foregroundChanged"] == false
        && pointer["action"] == "click"
        && pointer["requestedDelivered"] == true
        && pointer["incompleteBatch"] == false
        && pointer["buttonDown"] == 1
        && pointer["buttonUp"] == 1
}

impl SessionTool {
    pub(super) async fn search_focus_only(
        &self,
        camera: &Arc<Desktop>,
        ctx: &ToolExecutionContext<'_>,
        args: &Value,
        view: control_session::View,
        pointer: Option<&Value>,
        epoch: InputEpoch,
    ) -> Result<ToolResult, CoreError> {
        let refused = || invalid("The click could not be verified. No text or Enter was sent.");
        let source = args["frame"].as_u64().ok_or_else(refused)?;
        let meta = camera.frame_metadata(view.number).ok_or_else(refused)?;
        if stopped(ctx)
            || !epoch.is_monitored()
            || epoch != physical_epoch()
            || !known_click(source, view.number, pointer.ok_or_else(refused)?, &meta)
        {
            return Err(refused());
        }
        let click = json!({"action":"click","frame":source,"x":args["x"],"y":args["y"]});
        let mut result = self.result_for_turn(camera,ctx,
            "Only the click was delivered. No text or Enter was sent. Inspect this new view. Never repeat the click or overwrite a different query.",
            &click,None,Some(view)).await?;
        let data = &result.artifacts.as_ref().ok_or_else(refused)?["data"];
        if stopped(ctx)
            || physical_epoch() != epoch
            || data["evidence"]["delivery"] != "delivered"
            || data["evidence"]["uncertain"] != false
            || data["evidence"]["effectObserved"] != true
        {
            return Err(refused());
        }
        record(&mut result, "focus_only", false, false);
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_search_partial_click_requires_bound_native_and_screen_evidence() {
        let pointer = json!({"action":"click","requestedDelivered":true,"incompleteBatch":false,"buttonDown":1,"buttonUp":1});
        let meta = json!({"frame":7,"baselineFrame":6,"sameReceiver":true,"inputEpochMatched":true,"foregroundChanged":false});
        assert!(known_click(6, 7, &pointer, &meta));
        assert!(!known_click(7, 7, &pointer, &meta));
        assert!(!known_click(5, 7, &pointer, &meta));
        for key in pointer.as_object().unwrap().keys() {
            let mut missing = pointer.clone();
            missing.as_object_mut().unwrap().remove(key);
            assert!(!known_click(6, 7, &missing, &meta), "{key}");
        }
        for key in meta.as_object().unwrap().keys() {
            let mut missing = meta.clone();
            missing.as_object_mut().unwrap().remove(key);
            assert!(!known_click(6, 7, &pointer, &missing), "{key}");
        }
    }

    #[test]
    fn page_search_receipts_distinguish_reuse_typing_and_focus_without_text() {
        for (status, typed, submitted) in [
            ("reused", false, true),
            ("typed", true, true),
            ("focus_only", false, false),
        ] {
            let mut output = ToolOutput::text("fixture");
            output.data = Some(json!({"frame":8}));
            let mut result = ToolResult::from_output("fixture", false, output);
            record(&mut result, status, typed, submitted);
            let root = result.artifacts.unwrap();
            for path in ["/data", "/toolOutput/data"] {
                let data = root.pointer(path).unwrap();
                assert_eq!(data["searchInput"], status);
                assert_eq!(data["textSent"], typed);
                assert_eq!(data["submitSent"], submitted);
                assert_eq!(data["frame"], 8);
            }
        }
    }
}
