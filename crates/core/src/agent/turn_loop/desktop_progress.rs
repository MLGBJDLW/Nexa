//! A typed bar's working state lasts for one user turn. Only bounded host
//! facts go into controller text. Never elevate page text or echo a draft.
use super::{prompt_ir, tool_dispatch::ToolDispatchSummary, Message, ToolCallRequest};
use crate::agent::loop_guard::{LoopGuardAction, LoopGuardIntervention};
use crate::live_analysis::control_session::{operation, signature, Sequence, NOT_FOUND};
use serde_json::{json, Value};
use std::collections::VecDeque;

// Compare the evidence an input was based on, not the frame returned by
// the input. A cycle can change pixels on every step and still revisit the
// exact same decision. These hashes never leave the current turn.
type Decision = (blake3::Hash, blake3::Hash);

fn gesture(arguments: &str) -> Option<Value> {
    let mut args: Value = serde_json::from_str(arguments).ok()?;
    if args["wait_for_previous"].is_boolean() {
        args.as_object_mut()?.remove("wait_for_previous");
    }
    crate::live_analysis::fast_control::normalize_key(&mut args);
    Some(args)
}

#[derive(Default)]
pub(super) struct DesktopProgress {
    sequence: Option<Box<Sequence>>,
    stopped: bool,
    directive: Option<u64>,
    recent: VecDeque<(&'static str, &'static str)>,
    observe_after: Option<u64>,
    pending: Option<(String, Decision)>,
    delivered: VecDeque<Decision>,
    blocked: Option<Decision>,
}

impl DesktopProgress {
    pub(super) fn for_request(enabled: bool, request: &str) -> Self {
        Self {
            sequence: enabled.then(|| Box::new(Sequence::for_request(request))),
            ..Self::default()
        }
    }

    // A correction retires stale guidance. An uncertain desktop effect
    // still needs a new observation, even if the user changed the task.
    pub(super) fn user_steered(&mut self, messages: &mut Vec<Message>) {
        self.remove_directive(messages);
        if let Some(sequence) = &mut self.sequence {
            sequence.reset();
        }
        self.stopped = false;
        self.pending = None;
        self.delivered.clear();
        self.blocked = None;
    }

    fn remove_directive(&mut self, messages: &mut Vec<Message>) {
        if let Some(previous) = self.directive.take() {
            messages.retain(|m| m.revision() != previous);
        }
    }

    pub(super) fn needs_observation(&self) -> bool {
        self.observe_after.is_some()
    }

    pub(super) fn before_dispatch(
        &mut self,
        calls: &[ToolCallRequest],
        evidence: impl FnOnce(Option<u64>) -> Option<blake3::Hash>,
    ) -> Option<LoopGuardIntervention> {
        self.pending = None;
        if calls.len() > 1
            && calls
                .iter()
                .any(|c| crate::tools::unified_control::effective_request(c).name == "nexa_desktop")
        {
            return Some(LoopGuardIntervention{
                reason:"No input sent. Propose one desktop gesture per fresh observation. Use one bounded compound gesture when supported.".into(),
                action:LoopGuardAction::BlockToolCalls,
                prompt:String::new(),
            });
        }
        let [call] = calls else { return None };
        let call = crate::tools::unified_control::effective_request(call);
        if call.name != "nexa_desktop" {
            return None;
        }
        let args = gesture(&call.arguments)?;
        if let Some(sequence) = &self.sequence {
            // Typed and microphone handoffs have one owner per turn. Allow
            // read-only reconciliation after an uncertain effect, never a replay.
            let inspect = matches!(args["action"].as_str(), Some("look" | "observe"));
            if (!inspect && self.stopped) || !sequence.accepts("computer_use", &args) {
                return Some(LoopGuardIntervention {
                    action: if self.stopped || sequence.remaining() == 0 {
                        LoopGuardAction::StopLoop
                    } else {
                        LoopGuardAction::BlockToolCalls
                    },
                    reason: "No input sent. The desktop sequence refused a stale, repeated or unsupported action. Inspect the latest frame without replaying earlier input. Wait for a new request if stopped.".into(),
                    prompt: String::new(),
                });
            }
        }
        if self.needs_observation() {
            return None;
        }
        // Repeated shortcuts and typing identical characters can be deliberate.
        // Count wheel inputs only when readback explicitly found no change.
        if !matches!(
            args["action"].as_str(),
            Some("click" | "drag" | "look" | "observe" | "scroll")
        ) {
            return None;
        }
        let pixels = evidence(args["frame"].as_u64())?;
        let mut shape = args;
        if shape["action"] == "scroll" {
            // Increasing the amount at the same boundary is the same attempt.
            // The opposite direction and a different pane remain available.
            for axis in ["scroll_x", "scroll_y"] {
                shape[axis] = json!(shape[axis].as_i64().unwrap_or_default().signum());
            }
        }
        let decision = (pixels, signature(&shape));
        if self.delivered.iter().filter(|d| **d == decision).count() < 2 {
            self.pending = Some((call.id.clone(), decision));
            return None;
        }
        let repeated = self.blocked.replace(decision) == Some(decision);
        Some(LoopGuardIntervention {
            action: if repeated { LoopGuardAction::StopLoop } else { LoopGuardAction::BlockToolCalls },
            reason: "This same desktop action already ran twice from the same visible state. Check whether the goal is already met. Do not undo completed work or repeat an unconfirmed input.".into(),
            prompt: String::new(),
        })
    }

    pub(super) fn update(
        &mut self,
        calls: &[ToolCallRequest],
        summaries: &[ToolDispatchSummary],
        messages: &mut Vec<Message>,
    ) {
        let mut latest = None;
        for call in calls {
            let call = crate::tools::unified_control::effective_request(call);
            if call.name != "nexa_desktop" {
                continue;
            }
            let Some(receipt) = summaries.iter().find(|s| s.call_id == call.id) else {
                continue;
            };
            let Some(args) = gesture(&call.arguments) else {
                continue;
            };
            let kind = operation(&args);
            let artifacts = receipt.artifacts.as_ref();
            let data = artifacts.and_then(|a| a.get("data"));
            let frame = data
                .and_then(|d| d["frame"].as_u64())
                .filter(|&n| !receipt.is_error && args["frame"].as_u64().is_none_or(|f| n > f));
            let changed = data.and_then(|d| d["screenChanged"].as_bool());
            if let Some((_, decision)) = self.pending.take().filter(|(id, _)| {
                id == &call.id && frame.is_some() && (kind != "scroll" || changed == Some(false))
            }) {
                if self.delivered.len() == 12 {
                    self.delivered.pop_front();
                }
                self.delivered.push_back(decision);
            }
            let status = if artifacts.is_some_and(|a| a["code"] == "loop_guard_blocked") {
                "repeat withheld"
            } else if matches!(kind, "observe" | "look") {
                if frame
                    .zip(self.observe_after)
                    .is_some_and(|(n, floor)| n > floor)
                {
                    self.observe_after = None;
                }
                if frame.is_some() {
                    "observed"
                } else {
                    "unavailable"
                }
            } else if super::tool_dispatch::tool_result_requires_action_reconciliation(
                "nexa_desktop",
                receipt.is_error,
                artifacts,
            ) {
                self.observe_after = Some(args["frame"].as_u64().unwrap_or_default());
                "effect uncertain"
            } else if receipt.is_error {
                "blocked"
            } else if data.is_some_and(|d| d["status"] == "hover_withheld") {
                "click withheld"
            } else if receipt.content.starts_with(NOT_FOUND) {
                "not found"
            } else if data.is_some_and(|d| d["evidence"]["effectVerified"] == true) {
                "foreground verified"
            } else if matches!(kind, "open_app" | "open_url") {
                "requested"
            } else {
                "delivered"
            };
            if let Some(sequence) = &mut self.sequence {
                if status == "effect uncertain" {
                    self.stopped = true;
                } else if !receipt.is_error && kind != "highlight" {
                    self.stopped |= !data.is_some_and(|d| sequence.record_desktop(args, d));
                }
            }
            if self.recent.len() >= 4 {
                self.recent.pop_front();
            }
            self.recent.push_back((kind, status));
            let timing = data.and_then(|d| d["elapsedMs"].as_u64());
            latest = Some((frame, changed, status, timing));
        }
        let Some((frame, changed, status, timing)) = latest else {
            return;
        };
        let next = if self.needs_observation() {
            "Input may have occurred. Only observe the current desktop. Reconcile the effect before any further input."
        } else if status == "click withheld" {
            "Only the pointer moved. The click was withheld. Inspect the latest image without replaying the click."
        } else if status == "blocked" {
            "Follow the refusal or correction. Never work around a denial."
        } else if status == "repeat withheld" {
            "No input was sent. Stop if complete. If uncertain, do not assert success or replay the cycle."
        } else if status == "delivered"
            && changed == Some(false)
            && self
                .recent
                .back()
                .is_some_and(|(kind, _)| *kind == "scroll")
        {
            "The wheel did not visibly change the view. Check the scroll region and whether you reached an edge. Positive scroll_y goes down, negative goes up. Use wheel steps, not pixels. Do not repeat the same direction at an edge."
        } else if frame.is_none() || changed == Some(false) && status == "delivered" {
            "If still loading or unclear, observe once more. Do not replay the input to test it."
        } else {
            "Check the actual target and effect in the latest view. Pixel changes alone prove nothing."
        };
        let progress = json!({"recent":self.recent,"latestFrame":frame,"pixelsChanged":changed,"lastActionMs":timing,
            "stepsRemaining":self.sequence.as_deref().map(|s| if self.stopped {0} else {s.remaining()}),
            "inputStopped":self.stopped});
        let text = format!(
            "Desktop progress {progress}\n{next} Check the requested end state before any more input. If already satisfied, stop. Preserve completed steps, including after a view change. Report only verified effects."
        );
        self.remove_directive(messages);
        if let Some(message) = prompt_ir::controller_state_message(text) {
            self.directive = Some(message.revision());
            messages.push(message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{PromptLifetime, Role};

    fn request(args: &Value) -> ToolCallRequest {
        ToolCallRequest {
            id: "call".into(),
            name: "computer_use".into(),
            arguments: args.to_string(),
            thought_signature: None,
        }
    }

    fn result(
        state: &mut DesktopProgress,
        messages: &mut Vec<Message>,
        args: Value,
        error: bool,
        metadata: Value,
    ) {
        let call = request(&args);
        let summary = ToolDispatchSummary {
            call_id: call.id.clone(),
            is_error: error,
            content: "private page text".into(),
            artifacts: Some(metadata),
        };
        state.update(&[call], &[summary], messages);
    }

    #[test]
    fn relayed_speech_obeys_the_same_frame_and_submission_fences_as_live_input() {
        let mut state = DesktopProgress::for_request(true, "search for a title");
        let mut messages = Vec::new();
        let edit = json!({"action":"type","frame":1,"text":"private query","submit":true,"wait_for_previous":true});
        assert!(state.before_dispatch(&[request(&edit)], |_| None).is_none());
        result(
            &mut state,
            &mut messages,
            edit.clone(),
            false,
            json!({"data":{"frame":2,"status":"submitted","screenChanged":true}}),
        );
        for action in [
            json!({"frame":1,"action":"press","key_sequence":"tab"}),
            json!({"frame":2,"action":"press","key_sequence":"enter"}),
            json!({"frame":2,"action":"press","key_sequence":" RETURN "}),
            json!({"frame":2,"action":"type","text":"private query"}),
        ] {
            assert!(state
                .before_dispatch(&[request(&action)], |_| None)
                .is_some());
        }
        assert!(!messages
            .last()
            .unwrap()
            .text_content()
            .contains("private query"));
        state.user_steered(&mut messages);
        assert!(state.before_dispatch(&[request(&edit)], |_| None).is_none());
    }

    #[test]
    fn fast_computer_use_never_commits_two_independent_calls_against_one_picture() {
        let mut progress = DesktopProgress::default();
        let a = request(&json!({"action":"click","frame":5,"x":100,"y":700}));
        let b = request(&json!({"action":"type","frame":5,"text":"private"}));
        let e = progress
            .before_dispatch(&[a, b], |_| panic!("no desktop lookup needed"))
            .unwrap();
        assert_eq!(e.action, LoopGuardAction::BlockToolCalls);
        assert!(!e.reason.contains("private"));
    }

    #[test]
    fn fast_computer_use_cycle_checks_decision_pixels_across_interleaved_views() {
        let mut state = DesktopProgress::default();
        let mut messages = Vec::new();
        let original = blake3::hash(b"full");
        let detail = blake3::hash(b"crop");
        let drag =
            |frame| json!({"frame":frame,"action":"drag","x":50,"y":75,"to_x":100,"to_y":140});
        let look = |frame| json!({"frame":frame,"action":"look","view":"detail","x":50,"y":75});
        for (n, args, source) in [
            (1, drag(1), original),
            (2, look(2), original),
            (3, drag(3), detail),
            (4, drag(4), original),
        ] {
            assert!(state
                .before_dispatch(&[request(&args)], |frame| {
                    assert_eq!(frame, Some(n));
                    Some(source)
                })
                .is_none());
            result(
                &mut state,
                &mut messages,
                args,
                false,
                json!({"data":{"frame":n+1,"screenChanged":true}}),
            );
        }
        let proposal = request(&drag(5));
        assert!(state
            .before_dispatch(std::slice::from_ref(&proposal), |_| Some(detail))
            .is_none());
        let block = state
            .before_dispatch(std::slice::from_ref(&proposal), |_| Some(original))
            .unwrap();
        assert_eq!(block.action, LoopGuardAction::BlockToolCalls);
        result(
            &mut state,
            &mut messages,
            drag(5),
            true,
            json!({"code":"loop_guard_blocked"}),
        );
        assert!(messages
            .last()
            .unwrap()
            .text_content()
            .contains("repeat withheld"));
        assert_eq!(
            state
                .before_dispatch(std::slice::from_ref(&proposal), |_| Some(original))
                .unwrap()
                .action,
            LoopGuardAction::StopLoop
        );
        state.user_steered(&mut messages);
        assert!(state
            .before_dispatch(&[proposal], |_| Some(original))
            .is_none());
    }

    #[test]
    fn fast_computer_use_stalled_scroll_distinguishes_direction_and_moving_content() {
        let mut state = DesktopProgress::default();
        let mut messages = Vec::new();
        let pixels = blake3::hash(b"unchanged");
        let wheel =
            |frame, x, y| json!({"action":"scroll","frame":frame,"x":x,"y":600,"scroll_y":y});
        for n in 1..=5 {
            let a = wheel(n, 287, -n);
            assert!(state
                .before_dispatch(&[request(&a)], |_| Some(pixels))
                .is_none());
            result(
                &mut state,
                &mut messages,
                a,
                false,
                json!({"data":{"frame":n+1,"screenChanged":n<=3}}),
            );
        }
        assert!(messages
            .last()
            .unwrap()
            .text_content()
            .contains("Positive scroll_y"));
        let mut stalled = wheel(6, 287, -10);
        stalled["scroll_x"] = json!(0);
        assert_eq!(
            state
                .before_dispatch(&[request(&stalled)], |_| Some(pixels))
                .unwrap()
                .action,
            LoopGuardAction::BlockToolCalls
        );
        for a in [wheel(6, 287, 5), wheel(6, 700, -5)] {
            assert!(state
                .before_dispatch(&[request(&a)], |_| Some(pixels))
                .is_none());
        }
        assert!(state
            .before_dispatch(&[request(&stalled)], |_| Some(blake3::hash(b"new view")))
            .is_none());
    }

    #[test]
    fn fast_computer_use_only_counts_confirmed_dispatches_and_keeps_shortcuts() {
        let mut state = DesktopProgress::default();
        let mut messages = Vec::new();
        let pixels = blake3::hash(b"screen");
        for n in 1..=6 {
            for action in [
                json!({"action":"press","frame":n,"key_sequence":"ctrl+tab"}),
                json!({"action":"scroll","frame":n,"x":82,"y":210,"scroll_y":3}),
            ] {
                assert!(state
                    .before_dispatch(&[request(&action)], |_| Some(pixels))
                    .is_none());
                result(
                    &mut state,
                    &mut messages,
                    action,
                    false,
                    json!({"data":{"frame":n+1}}),
                );
            }
            let args = json!({"action":"click","frame":n,"x":100,"y":200});
            assert!(state
                .before_dispatch(&[request(&args)], |_| Some(pixels))
                .is_none());
            result(
                &mut state,
                &mut messages,
                args,
                n % 2 == 0,
                json!({"data":{"frame":n}}),
            );
        }
        assert!(state.delivered.is_empty());
    }

    #[test]
    fn fast_computer_use_progress_contains_only_observed_operations_and_outcomes() {
        let mut progress = DesktopProgress::default();
        let mut messages = vec![Message::text(
            Role::User,
            "打开窗口，查找文字，先不要发送。",
        )];
        result(
            &mut progress,
            &mut messages,
            json!({"action":"click","frame":9,"x":321,"y":512}),
            false,
            json!({"data":{"frame":10,"screenChanged":false}}),
        );
        assert!(messages
            .last()
            .unwrap()
            .text_content()
            .contains("observe once more"));
        result(
            &mut progress,
            &mut messages,
            json!({"action":"type","frame":10,"text":"private draft"}),
            false,
            json!({"data":{"frame":11,"screenChanged":true}}),
        );
        assert_eq!(messages.len(), 2);
        let current = messages.last().unwrap();
        assert_eq!(current.prompt_lifetime(), PromptLifetime::Step);
        let update = current.text_content();
        assert!(update.contains("click") && update.contains("type"));
        assert!(update.contains(r#""latestFrame":11"#));
        assert!(
            !update.contains("private") && !update.contains("321") && !update.contains("打开窗口")
        );
    }

    #[test]
    fn fast_computer_use_uncertain_input_requires_new_evidence_even_after_steering() {
        let mut progress = DesktopProgress::default();
        let mut messages = Vec::new();
        result(
            &mut progress,
            &mut messages,
            json!({"action":"press","frame":9,"key_sequence":"enter"}),
            true,
            json!({"sideEffect":"may_have_occurred","code":"computer_action_uncertain"}),
        );
        assert!(progress.needs_observation());
        progress.user_steered(&mut messages);
        assert!(messages.is_empty());
        assert!(progress.needs_observation());
        for (error, metadata) in [
            (true, json!({"data":{"frame":11}})),
            (false, json!({"data":{"frame":9}})),
            (false, json!({})),
        ] {
            result(
                &mut progress,
                &mut messages,
                json!({"action":"observe"}),
                error,
                metadata,
            );
            assert!(progress.needs_observation());
        }
        result(
            &mut progress,
            &mut messages,
            json!({"action":"look","view":"active"}),
            false,
            json!({"data":{"frame":12}}),
        );
        assert!(!progress.needs_observation());
        assert_eq!(progress.recent.len(), 4);
    }
}
